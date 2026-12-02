//! `devboard land`: one fast-forward landing, its lock retry, and its proof.
//!
//! Every fixture is a real bare origin with a real integration clone beside it,
//! under `.devboard/.test-tmp`, so the command is proven against git itself.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use devboard::git::GitResult;
use devboard::land::{land, land_in, retry_head_lock, MAX_LOCK_ATTEMPTS};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(".test-tmp")
            .join(format!("land-{label}-{}-{serial}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a fixture root");
        Self {
            root: std::fs::canonicalize(&root).expect("a canonical fixture root"),
        }
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn git(directory: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(["-c", "user.name=Land Test"])
        .args(["-c", "user.email=land@example.test"])
        .args(["-c", "commit.gpgsign=false"])
        .args(["-c", "init.defaultBranch=main"])
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("git {}: {error}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A bare origin and the integration clone that lands into it.
struct Fixture {
    scratch: Scratch,
    origin: PathBuf,
    checkout: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let scratch = Scratch::new(label);
        let origin = scratch.path().join("origin.git");
        let origin_text = origin.to_str().expect("a fixture path").to_string();
        git(
            scratch.path(),
            &[
                "init",
                "--quiet",
                "--bare",
                "--initial-branch=main",
                &origin_text,
            ],
        );
        let checkout = scratch.path().join("checkout");
        git(
            scratch.path(),
            &["clone", "--quiet", &origin_text, "checkout"],
        );
        std::fs::write(checkout.join("README.md"), "seed\n").expect("a seed file");
        git(&checkout, &["add", "README.md"]);
        std::fs::write(checkout.join("notes.md"), "notes\n").expect("a notes file");
        git(&checkout, &["add", "notes.md"]);
        git(&checkout, &["commit", "--quiet", "-m", "chore: seed"]);
        git(&checkout, &["push", "--quiet", "-u", "origin", "main"]);
        Self {
            scratch,
            origin,
            checkout,
        }
    }

    fn head(&self) -> String {
        git(&self.checkout, &["rev-parse", "HEAD"])
    }

    fn remote_main(&self) -> String {
        git(&self.checkout, &["ls-remote", "origin", "refs/heads/main"])
            .split_whitespace()
            .next()
            .expect("a remote tip")
            .to_string()
    }

    /// A worktree branch cut from `main`, carrying one commit of its own.
    fn task_branch(&self, name: &str) -> PathBuf {
        let worktree = self.scratch.path().join(format!("{name}-wt"));
        git(
            &self.checkout,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                name,
                worktree.to_str().expect("a fixture path"),
                "main",
            ],
        );
        std::fs::write(worktree.join(format!("{name}.md")), format!("{name}\n"))
            .expect("a branch file");
        let file = format!("{name}.md");
        git(&worktree, &["add", &file]);
        let subject = format!("feat: {name}");
        git(&worktree, &["commit", "--quiet", "-m", &subject]);
        worktree
    }

    /// Publishes one commit on `main` from another clone.
    fn publish_elsewhere(&self, label: &str) -> String {
        let other = self.scratch.path().join("other");
        let origin_text = self.origin.to_str().expect("a fixture path").to_string();
        git(
            self.scratch.path(),
            &["clone", "--quiet", &origin_text, "other"],
        );
        std::fs::write(other.join(format!("{label}.md")), format!("{label}\n"))
            .expect("an upstream file");
        let file = format!("{label}.md");
        git(&other, &["add", &file]);
        let subject = format!("feat: {label}");
        git(&other, &["commit", "--quiet", "-m", &subject]);
        let sha = git(&other, &["rev-parse", "HEAD"]);
        git(&other, &["push", "--quiet", "origin", "main"]);
        sha
    }
}

#[tokio::test]
async fn one_call_lands_the_branch_and_proves_the_remote_tip() {
    let fixture = Fixture::new("happy");
    fixture.task_branch("issue-1");
    // The harness writes its own scratch files; untracked paths never block a
    // landing.
    std::fs::write(fixture.checkout.join("scratch.txt"), "noise\n").expect("a scratch file");

    let landing = land(Some(&fixture.checkout), "issue-1")
        .await
        .expect("the landing");

    let landed = git(&fixture.checkout, &["rev-parse", "issue-1"]);
    assert_eq!(landing.merged, landed);
    assert_eq!(fixture.head(), landing.merged);
    assert_eq!(fixture.remote_main(), landing.merged);
    assert_eq!(landing.remote_tip, landing.merged);
    assert_eq!(landing.upstream, "origin/main");
    assert_eq!(landing.integration, "main");
    assert!(!landing.rebased);
    assert!(!landing.recovered);
    assert_eq!(landing.lock_retries, 0);
    assert_eq!((landing.ahead, landing.behind), (0, 0));

    let lines = landing.lines();
    assert!(lines.contains(&format!("merged {}", landing.merged)));
    assert!(lines.contains(&format!("remote origin/main {} verified", landing.merged)));
    assert!(lines.contains(&"ahead 0 behind 0".to_string()));
}

#[tokio::test]
async fn a_branch_whose_base_advanced_is_rebased_before_it_lands() {
    let fixture = Fixture::new("rebased");
    fixture.task_branch("issue-2");
    std::fs::write(fixture.checkout.join("later.md"), "later\n").expect("a later file");
    git(&fixture.checkout, &["add", "later.md"]);
    git(
        &fixture.checkout,
        &["commit", "--quiet", "-m", "feat: later"],
    );
    git(&fixture.checkout, &["push", "--quiet", "origin", "main"]);
    let integration_tip = fixture.head();

    let landing = land(Some(&fixture.checkout), "issue-2")
        .await
        .expect("the landing");

    assert!(landing.rebased);
    assert_ne!(landing.merged, integration_tip);
    assert_eq!(fixture.head(), landing.merged);
    assert_eq!(fixture.remote_main(), landing.merged);
    assert_eq!(
        git(&fixture.checkout, &["rev-parse", "HEAD^"]),
        integration_tip
    );
    assert!(landing
        .lines()
        .contains(&"rebased issue-2 onto main".to_string()));
}

#[tokio::test]
async fn an_integration_branch_behind_its_upstream_catches_up_first() {
    let fixture = Fixture::new("behind");
    fixture.task_branch("issue-3");
    let published = fixture.publish_elsewhere("elsewhere");

    let landing = land(Some(&fixture.checkout), "issue-3")
        .await
        .expect("the landing");

    assert!(!landing.recovered);
    assert_eq!(fixture.head(), landing.merged);
    assert_eq!(fixture.remote_main(), landing.merged);
    let landed = Command::new("git")
        .arg("-C")
        .arg(&fixture.checkout)
        .args(["merge-base", "--is-ancestor", &published, "HEAD"])
        .status()
        .expect("git merge-base");
    assert!(landed.success(), "the published commit is contained");
}

#[tokio::test]
async fn uncommitted_work_the_landing_would_overwrite_is_preserved_and_the_tip_recorded() {
    let fixture = Fixture::new("dirty");
    let worktree = fixture.task_branch("issue-4");
    std::fs::write(worktree.join("README.md"), "branch edit\n").expect("a branch edit");
    git(&worktree, &["add", "README.md"]);
    git(&worktree, &["commit", "--quiet", "-m", "feat: branch edit"]);
    let branch_tip = git(&fixture.checkout, &["rev-parse", "issue-4"]);
    let before = fixture.head();
    std::fs::write(fixture.checkout.join("README.md"), "edited\n").expect("a tracked edit");
    let status_before = git(&fixture.checkout, &["status", "--porcelain"]);
    let state = fixture.scratch.path().join("state");

    let landing = land_in(Some(&fixture.checkout), "issue-4", Some(&state))
        .await
        .expect("an overlapping checkout edit never blocks a landing");

    assert_eq!(landing.merged, branch_tip, "the branch's own commit landed");
    assert_eq!(landing.remote_tip, branch_tip);
    assert_eq!(fixture.remote_main(), branch_tip);
    assert_eq!(
        fixture.head(),
        before,
        "the dirty checkout keeps its own commit"
    );
    assert_eq!(
        git(&fixture.checkout, &["rev-parse", "refs/heads/main"]),
        before,
        "the integration ref did not move"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.checkout.join("README.md")).expect("the edit"),
        "edited\n"
    );
    assert_eq!(
        git(&fixture.checkout, &["status", "--porcelain"]),
        status_before,
        "the checkout is byte-identical"
    );
    let record = devboard::integrated_tip::read(&state, &fixture.checkout)
        .expect("the landed commit is recorded");
    assert_eq!(record.commit, branch_tip);
    assert!(landing.lines().contains(&format!("merged {branch_tip}")));
    assert!(landing
        .lines()
        .contains(&format!("remote origin/main {branch_tip} verified")));
    assert_eq!((landing.ahead, landing.behind), (0, 0));
}

#[tokio::test]
async fn successive_landings_from_a_dirty_checkout_converge_on_the_newest_tip() {
    let fixture = Fixture::new("converge");
    let state = fixture.scratch.path().join("state");
    let before = fixture.head();
    std::fs::write(fixture.checkout.join("README.md"), "integration edit\n")
        .expect("a tracked edit");
    let status_before = git(&fixture.checkout, &["status", "--porcelain"]);

    let mut tips: Vec<String> = Vec::new();
    for name in ["issue-a", "issue-b", "issue-c"] {
        // Each branch starts at the integration tip the previous landing
        // published, exactly as a lane cut after that landing would.
        git(&fixture.checkout, &["fetch", "--quiet", "origin"]);
        let worktree = fixture.scratch.path().join(format!("{name}-wt"));
        git(
            &fixture.checkout,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                name,
                worktree.to_str().expect("a fixture path"),
                "origin/main",
            ],
        );
        std::fs::write(worktree.join("README.md"), format!("{name}\n")).expect("a branch edit");
        git(&worktree, &["add", "README.md"]);
        git(
            &worktree,
            &["commit", "--quiet", "-m", &format!("feat: {name}")],
        );
        let landing = land_in(Some(&fixture.checkout), name, Some(&state))
            .await
            .unwrap_or_else(|error| panic!("{name}: {error:#}"));
        assert_eq!(landing.remote_tip, landing.merged);
        tips.push(landing.merged);
    }

    assert_eq!(fixture.remote_main(), *tips.last().expect("the newest tip"),);
    assert_eq!(
        fixture.head(),
        before,
        "no landing moved the dirty checkout"
    );
    assert_eq!(
        git(&fixture.checkout, &["status", "--porcelain"]),
        status_before,
        "every landing left the uncommitted work byte-identical"
    );
    let record = devboard::integrated_tip::read(&state, &fixture.checkout)
        .expect("the newest landed commit is recorded");
    assert_eq!(record.commit, *tips.last().expect("the newest tip"));
}

#[tokio::test]
async fn a_later_branch_lands_over_a_dirty_path_only_the_upstream_changed() {
    let fixture = Fixture::new("dirty-upstream");
    let state = fixture.scratch.path().join("state");
    let before = fixture.head();
    std::fs::write(fixture.checkout.join("README.md"), "integration edit\n")
        .expect("a tracked edit");
    let status_before = git(&fixture.checkout, &["status", "--porcelain"]);

    // The first landing touches the dirty path.
    let first = fixture.task_branch("issue-first");
    std::fs::write(first.join("README.md"), "first landing\n").expect("a branch edit");
    git(&first, &["add", "README.md"]);
    git(&first, &["commit", "--quiet", "-m", "feat: first"]);
    let landed_first = land_in(Some(&fixture.checkout), "issue-first", Some(&state))
        .await
        .expect("the first landing");

    // The second branch does not touch that path, but landing it must still
    // not fast-forward the checkout over the unchanged uncommitted edit.
    fixture.task_branch("issue-second");
    let landed_second = land_in(Some(&fixture.checkout), "issue-second", Some(&state))
        .await
        .expect("a later branch lands past the dirty path the upstream changed");

    assert!(landed_second.rebased, "the later branch was rebased");
    assert_eq!(fixture.remote_main(), landed_second.merged);
    assert_eq!(fixture.head(), before, "the dirty checkout did not move");
    assert_eq!(
        std::fs::read_to_string(fixture.checkout.join("README.md")).expect("the edit"),
        "integration edit\n"
    );
    assert_eq!(
        git(&fixture.checkout, &["status", "--porcelain"]),
        status_before
    );
    let contained = Command::new("git")
        .arg("-C")
        .arg(&fixture.checkout)
        .args([
            "merge-base",
            "--is-ancestor",
            &landed_first.merged,
            &landed_second.merged,
        ])
        .status()
        .expect("git merge-base");
    assert!(contained.success(), "the first landing is contained");
    assert_eq!(
        devboard::integrated_tip::read(&state, &fixture.checkout)
            .expect("the recorded tip")
            .commit,
        landed_second.merged
    );
}

#[tokio::test]
async fn a_diverged_branch_lands_from_a_dirty_checkout_without_touching_it() {
    let fixture = Fixture::new("dirty-diverged");
    let worktree = fixture.task_branch("issue-7");
    std::fs::write(worktree.join("README.md"), "branch edit\n").expect("a branch edit");
    git(&worktree, &["add", "README.md"]);
    git(&worktree, &["commit", "--quiet", "-m", "feat: branch edit"]);
    let published = fixture.publish_elsewhere("elsewhere");
    let before = fixture.head();
    std::fs::write(fixture.checkout.join("README.md"), "edited\n").expect("a tracked edit");
    let status_before = git(&fixture.checkout, &["status", "--porcelain"]);
    let state = fixture.scratch.path().join("state");

    let landing = land_in(Some(&fixture.checkout), "issue-7", Some(&state))
        .await
        .expect("a diverged branch lands onto the fetched upstream");

    assert!(landing.rebased, "the branch was rebased onto the upstream");
    assert_eq!(fixture.remote_main(), landing.merged);
    assert_eq!(fixture.head(), before, "the dirty checkout did not move");
    assert_eq!(
        git(&fixture.checkout, &["status", "--porcelain"]),
        status_before
    );
    let contained = Command::new("git")
        .arg("-C")
        .arg(&fixture.checkout)
        .args(["merge-base", "--is-ancestor", &published, &landing.merged])
        .status()
        .expect("git merge-base");
    assert!(contained.success(), "the published commit is contained");
}

#[tokio::test]
async fn uncommitted_work_the_landing_does_not_touch_is_preserved() {
    let fixture = Fixture::new("unrelated");
    fixture.task_branch("issue-6");
    std::fs::write(fixture.checkout.join("notes.md"), "another worker's edit\n")
        .expect("an unrelated edit");

    let landing = land(Some(&fixture.checkout), "issue-6")
        .await
        .expect("an unrelated edit never blocks a landing");

    assert_eq!(fixture.head(), landing.merged);
    assert_eq!(fixture.remote_main(), landing.merged);
    assert_eq!(
        std::fs::read_to_string(fixture.checkout.join("notes.md")).expect("the unrelated edit"),
        "another worker's edit\n"
    );
}

#[tokio::test]
async fn a_conflicting_rebase_names_the_path_and_leaves_nothing_half_applied() {
    let fixture = Fixture::new("conflict");
    let worktree = fixture.task_branch("issue-5");
    std::fs::write(fixture.checkout.join("README.md"), "integration edit\n").expect("an edit");
    git(&fixture.checkout, &["add", "README.md"]);
    git(
        &fixture.checkout,
        &["commit", "--quiet", "-m", "feat: integration edit"],
    );
    git(&fixture.checkout, &["push", "--quiet", "origin", "main"]);
    let before = fixture.head();
    let remote_before = fixture.remote_main();
    std::fs::write(worktree.join("README.md"), "branch edit\n").expect("a branch edit");
    git(&worktree, &["add", "README.md"]);
    let subject = String::from("feat: branch edit");
    git(&worktree, &["commit", "--quiet", "-m", &subject]);
    let branch_before = git(&fixture.checkout, &["rev-parse", "issue-5"]);

    let error = land(Some(&fixture.checkout), "issue-5")
        .await
        .expect_err("a conflicting rebase is refused");
    let text = format!("{error:#}");

    assert!(text.contains("does not rebase cleanly"), "{text}");
    assert!(text.contains("README.md"), "{text}");
    assert_eq!(fixture.head(), before);
    assert_eq!(fixture.remote_main(), remote_before);
    assert_eq!(
        git(&fixture.checkout, &["rev-parse", "issue-5"]),
        branch_before
    );
    let status = git(&worktree, &["status", "--porcelain"]);
    assert!(
        status.is_empty(),
        "the worktree is not mid-rebase: {status}"
    );
}

#[tokio::test]
async fn landing_the_integration_branch_itself_is_refused() {
    let fixture = Fixture::new("self");

    let error = land(Some(&fixture.checkout), "main")
        .await
        .expect_err("landing main into main is refused");
    assert!(
        format!("{error:#}").contains("is the integration branch"),
        "{error:#}"
    );
}

#[tokio::test]
async fn a_refused_head_lock_is_retried_until_the_merge_wins() {
    let mut attempts = 0;
    let (result, retries) = retry_head_lock(|| {
        attempts += 1;
        let refused = attempts <= 2;
        std::future::ready(if refused {
            GitResult {
                code: 128,
                stdout: String::from("Updating d5d360cb..085052b0\nFast-forward\n"),
                stderr: String::from(
                    "fatal: update_ref failed for ref 'HEAD': cannot lock ref 'HEAD': is at \
                     e022446b72ae but expected d5d360cb7a70",
                ),
            }
        } else {
            GitResult {
                code: 0,
                stdout: String::from("Fast-forward"),
                stderr: String::new(),
            }
        })
    })
    .await;

    assert_eq!(result.code, 0);
    assert_eq!(retries, 2);
    assert_eq!(attempts, 3);
}

#[tokio::test]
async fn a_lock_that_never_clears_stops_at_the_bound() {
    let mut attempts = 0;
    let (result, retries) = retry_head_lock(|| {
        attempts += 1;
        std::future::ready(GitResult {
            code: 128,
            stdout: String::new(),
            stderr: String::from("fatal: cannot lock ref 'HEAD': is at abc but expected def"),
        })
    })
    .await;

    assert_eq!(result.code, 128);
    assert_eq!(retries, MAX_LOCK_ATTEMPTS);
    assert_eq!(attempts, MAX_LOCK_ATTEMPTS + 1);
}

#[tokio::test]
async fn a_failure_that_is_not_a_lock_is_never_retried() {
    let mut attempts = 0;
    let (result, retries) = retry_head_lock(|| {
        attempts += 1;
        std::future::ready(GitResult {
            code: 1,
            stdout: String::new(),
            stderr: String::from("fatal: Not possible to fast-forward, aborting."),
        })
    })
    .await;

    assert_eq!(result.code, 1);
    assert_eq!(retries, 0);
    assert_eq!(attempts, 1);
}

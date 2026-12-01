//! The eight `/discover-*` turns, their staged documents, and their skills.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use super::super::discover_document::{
    discover_evidence_paths, discover_one_sentence, discover_significance_sidecar,
    glossary_concept_lines, leaf, unknown, EvidencePaths, GlossaryConcept, GlossaryLabel,
};
use super::super::support::normalize_path;
use super::super::{Stub, DISCOVER_SECRET};

impl Stub {
    /// The wrapper and prompt a `/discover-*` turn must find in its own checkout:
    /// the command provider discovers commands from `<cwd>/.omp/commands`, and the
    /// wrapper reads its prompt from `.devboard/prompts` under that same root.
    pub(crate) fn require_discover_wrappers(
        &self,
        command: &str,
    ) -> std::result::Result<(), String> {
        let prompt = match command {
            "discover-pr-style" => "pr-style.md",
            "discover-pr-knowledge" => "devboard-collect-pr-knowledge.md",
            other => {
                return self.require_discover_files(&format!("{other}.md"), &format!("{other}.md"))
            }
        };
        self.require_discover_files(&format!("{command}.md"), prompt)
    }

    fn require_discover_files(
        &self,
        command_file: &str,
        prompt_file: &str,
    ) -> std::result::Result<(), String> {
        for (relative, file) in [
            (".omp/commands", command_file),
            (".devboard/prompts", prompt_file),
        ] {
            let path = self.cwd.join(relative).join(file);
            if !path.is_file() {
                return Err(format!("stub: no {} for the Discover turn", path.display()));
            }
        }
        self.log(&format!(
            "harness {} wrapper,prompt",
            command_file.strip_suffix(".md").unwrap_or(command_file)
        ));
        Ok(())
    }

    /// One Discover agent's slice: the skill, the sheet, or the glossary and
    /// its sidecars.
    pub(crate) fn run_discover_agent(
        &self,
        agent: &str,
        staging: &str,
        count: Option<&str>,
    ) -> std::result::Result<(), String> {
        self.stream(&format!("Reading the host for {agent}"));
        self.stream(&format!("Staging {agent}"));
        self.sleep_ms(self.number_argument("discover-delay-ms"));
        if self.arguments.contains("discover-question") {
            self.ask_questions(1)?;
        }
        let fail_agent = self.arguments.argument("discover-fail-agent");
        if self.arguments.contains("discover-error") || fail_agent == Some(agent) {
            self.stream(&format!("{agent} failed while reading manifests"));
            self.exit_stub(1);
        }

        let staging = self.staging_directory(staging)?;
        if agent == "sheet" {
            self.stage_json(&staging, "sheet.json", &self.discover_sheet())?;
        } else if agent == "discover-glossary" {
            let (yaml, concepts) = self.discover_glossary();
            self.stage_glossary(&staging, "orders", &yaml)?;
            let significance = self
                .arguments
                .argument("discover-significance")
                .unwrap_or("");
            if significance != "missing" {
                if significance == "invalid" || significance == "array" {
                    let directory = staging.join("glossary");
                    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
                    let bytes = if significance == "invalid" {
                        "{ not json"
                    } else {
                        "[]"
                    };
                    fs::write(directory.join("significance.json"), bytes)
                        .map_err(|error| error.to_string())?;
                } else {
                    let sidecar = discover_significance_sidecar(&concepts, significance);
                    self.stage_json(&staging, "glossary/significance.json", &sidecar)?;
                }
            }
            let skill = self.discover_skill_for("discover-glossary");
            if let Some(skill) = skill {
                self.stage_skill(&staging, &skill)?;
            }
        } else if agent == "discover-pr-style" {
            if !self.arguments.contains("discover-missing-artifact") {
                self.stage_pr_style(&staging)?;
            }
        } else if agent == "discover-pr-knowledge" {
            if !self.arguments.contains("discover-missing-artifact") {
                self.stage_pr_knowledge(&staging, count)?;
            }
        } else {
            let Some(skill) = self.discover_skill_for(agent) else {
                eprintln!("stub: unknown discover agent {agent}");
                self.exit_stub(2);
            };
            if !self.arguments.contains("discover-missing-artifact") {
                self.stage_skill(&staging, &skill)?;
            }
        }

        if self.arguments.contains("discover-extra-artifact") {
            fs::write(staging.join("notes.txt"), "Extra staged note.\n")
                .map_err(|error| error.to_string())?;
        }
        if self.arguments.contains("discover-write-outside") {
            let note = self.cwd.join(".omp/discover/staging-note.txt");
            if let Some(parent) = note.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&note, "Written outside staging by the stub.\n");
            let _ = fs::write(
                self.cwd.join("GOAL.md"),
                "# Discover stub goal\n\nThe stub wrote outside staging.\n",
            );
            let _ = fs::remove_file(&note);
        }
        if self.arguments.contains("discover-no-exit") {
            let delay = self.number_argument("delay-ms").unwrap_or(0.0);
            thread::sleep(Duration::from_millis(if delay > 0.0 {
                delay as u64
            } else {
                60_000
            }));
        }
        Ok(())
    }

    /// Resolves a staging directory the way the staging tools do: under the
    /// repository's `.omp/discover/staging` root.
    fn staging_directory(&self, value: &str) -> std::result::Result<PathBuf, String> {
        let root = normalize_path(&self.cwd.join(".omp/discover/staging"));
        fs::create_dir_all(&root).map_err(|error| error.to_string())?;
        let candidate = if Path::new(value).is_absolute() {
            normalize_path(Path::new(value))
        } else {
            normalize_path(&root.join(value))
        };
        if !candidate.starts_with(&root) {
            return Err(format!("stagingDir {value} is outside the staging root."));
        }
        fs::create_dir_all(&candidate).map_err(|error| error.to_string())?;
        Ok(candidate)
    }

    fn stage_json(
        &self,
        staging: &Path,
        relative: &str,
        value: &Value,
    ) -> std::result::Result<(), String> {
        let path = staging.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let text = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
        fs::write(&path, format!("{text}\n")).map_err(|error| error.to_string())
    }

    fn stage_glossary(
        &self,
        staging: &Path,
        context: &str,
        yaml: &str,
    ) -> std::result::Result<(), String> {
        let path = staging
            .join("glossary")
            .join(format!("{context}.glossary.yaml"));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let text = if yaml.ends_with('\n') {
            yaml.to_string()
        } else {
            format!("{yaml}\n")
        };
        fs::write(path, text).map_err(|error| error.to_string())
    }

    fn stage_skill(
        &self,
        staging: &Path,
        skill: &DiscoverSkill,
    ) -> std::result::Result<(), String> {
        let body = if skill.body[0].starts_with("# ") {
            skill.body.join("\n")
        } else {
            format!("# {}\n\n{}", skill.title, skill.body.join("\n"))
        };
        let skill_name = skill.name.trim_start_matches("discover-");
        let description =
            serde_json::to_string(skill.description.trim()).map_err(|error| error.to_string())?;
        let text = [
            "---",
            &format!("name: {}", skill.name),
            &format!("description: {description}"),
            "metadata:",
            "  devboard-managed: \"true\"",
            "  devboard-family: \"discover\"",
            &format!("  devboard-skill: {skill_name}"),
            "---",
            "",
            body.trim_end(),
            "",
        ]
        .join("\n");
        let path = staging.join("skills").join(skill.name).join("SKILL.md");
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        fs::write(path, text).map_err(|error| error.to_string())
    }

    fn fixture_project(&self) -> String {
        self.cwd
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "fixture-host".to_string())
    }

    /// The analyzer-shaped slice the real PR Style agent stages after running
    /// `devboard pr-style --json`. The numbers are fixed fixture measurements.
    fn stage_pr_style(&self, staging: &Path) -> std::result::Result<(), String> {
        let project = self.fixture_project();
        let description = format!(
            "Author or review a pull request in {project}. Use before opening, sizing, titling, or describing a pull request."
        );
        let body = format!(
            "# Pull request style — {project}\n\n\
             Read this before writing a pull request.\n\n\
             ## Sample\n\n\
             | Field | Value |\n| --- | --- |\n| Sample | 4 merged pull requests |\n\n\
             ## Size\n\nMedian 12 changed lines.\n\n\
             ## Exemplars\n\n> PR #12 — feat(orders): keep empty order totals at zero\n> ## Summary\n> - Return zero for an empty order."
        );
        let facts = json!({
            "project": project,
            "forge": "github",
            "host": "github.com",
            "source": "forge",
            "degraded": false,
            "selection": "the 4 most recently merged pull requests",
            "sample": {
                "count": 4,
                "limit": 4,
                "primary": 4,
                "automation": 0,
                "automationFamilies": [],
            },
            "window": {"from": "2026-05-04T10:00:00.000Z", "to": "2026-02-01T08:00:00.000Z"},
            "size": {
                "lines": {"count": 4, "mean": 14.0, "p25": 9.0, "p50": 12.0, "p75": 20.0, "p90": 24.0, "max": 26.0},
                "files": {"count": 4, "mean": 2.0, "p25": 1.0, "p50": 2.0, "p75": 3.0, "p90": 3.0, "max": 3.0},
                "bands": [{"label": "1-20 lines", "count": 3, "share": 0.75}],
                "ceilingLines": 24.0,
                "ceilingFiles": 3.0,
                "counted": 4,
            },
            "title": {
                "conventional": 4,
                "of": 4,
                "dominantType": "feat",
                "scopes": [{"scope": "orders", "count": 2}],
                "medianChars": 42.0,
                "types": [{"type": "feat", "count": 3, "share": 0.75}],
            },
            "description": {
                "withBody": 4,
                "empty": 0,
                "medianLines": 5.0,
                "medianChars": 90.0,
                "openers": [{"kind": "heading", "count": 3}],
                "headings": [{"heading": "summary", "count": 3}],
            },
            "branch": {
                "of": 4,
                "withWorkItem": 2,
                "prefixes": [{"prefix": "feat", "count": 2}],
            },
            "exemplars": [{
                "number": 12,
                "title": "feat(orders): keep empty order totals at zero",
                "body": "## Summary\n- Return zero for an empty order.",
            }],
        });
        self.stage_json(
            staging,
            "pr-style.json",
            &json!({
                "schemaVersion": 1,
                "description": description,
                "body": body,
                "facts": facts,
            }),
        )?;
        let quoted =
            serde_json::to_string(description.trim()).map_err(|error| error.to_string())?;
        let text = [
            "---",
            "name: pr-style-profile",
            &format!("description: {quoted}"),
            "metadata:",
            "  devboard-managed: \"true\"",
            "  devboard-family: \"discover\"",
            "  devboard-skill: pr-style-profile",
            "---",
            "",
            body.trim_end(),
            "",
        ]
        .join("\n");
        let path = staging.join("skills/pr-style-profile/SKILL.md");
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        fs::write(path, text).map_err(|error| error.to_string())
    }

    fn stage_pr_knowledge(
        &self,
        staging: &Path,
        count: Option<&str>,
    ) -> std::result::Result<(), String> {
        let requested = count
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(100);
        self.stage_json(
            staging,
            "pr-comment-knowledge.json",
            &json!({
                "schemaVersion": 1,
                "requestedCount": requested,
                "pullRequests": [
                    {"number": 12, "title": "feat(orders): keep empty order totals at zero", "mergedAt": "2026-05-04T10:00:00.000Z"},
                    {"number": 11, "title": "fix(orders): reject a blank option", "mergedAt": "2026-04-01T10:00:00.000Z"},
                    {"number": 10, "title": "chore(ci): cache the test job", "mergedAt": "2026-03-01T10:00:00.000Z"}
                ],
                "rules": [
                    "Treat an empty order total as zero, never as a missing value.",
                    "Reject a blank option before it reaches the order."
                ],
                "pitfalls": [
                    "A missing total is not the same as a zero total."
                ],
                "open": []
            }),
        )
    }

    fn discover_evidence(&self) -> EvidencePaths {
        discover_evidence_paths(&self.cwd)
    }

    fn discover_sheet(&self) -> Value {
        let paths = self.discover_evidence();
        let evidence = vec![paths.primary.clone()];
        let prose = self.arguments.argument("discover-prose").unwrap_or(
            "A fixture host with a small order domain used to verify the Discover crawl",
        );
        let definition = if self.arguments.contains("discover-sheet-two-sentences") {
            "First sentence describes the fixture project. Second sentence describes the crawl."
                .to_string()
        } else {
            discover_one_sentence(prose, 240)
        };
        let stack_value = if self.arguments.contains("discover-versioned-names") {
            json!(["Bun 1.2.3", "TypeScript 5.6.2"])
        } else {
            json!(["Bun", "TypeScript"])
        };
        let mut stack = leaf(
            stack_value,
            vec![paths.manifest.clone()],
            if paths.has_manifest {
                "declared"
            } else {
                "inferred"
            },
        );
        let mut deployment = json!({
            "class": leaf(
                json!(if paths.has_manifest { "package" } else { "none" }),
                vec![paths.manifest.clone()],
                "observed",
            ),
            "artifact": leaf(json!("fixture-host"), vec![paths.manifest.clone()], "declared"),
            "target": unknown("No publication target was found in the crawled files."),
            "pipelineSources": match &paths.ci {
                Some(ci) => leaf(json!([ci]), vec![ci.clone()], "observed"),
                None => unknown("No CI configuration was found in the crawled files."),
            },
        });

        let commands = json!({
            "install": if paths.has_manifest {
                leaf(json!("bun install"), vec![paths.manifest.clone()], "declared")
            } else {
                unknown("No install command was found in the crawled files.")
            },
            "build": if paths.has_manifest {
                leaf(json!("bun run build"), vec![paths.manifest.clone()], "declared")
            } else {
                unknown("No build command was found in the crawled files.")
            },
            "test": if paths.has_manifest {
                leaf(json!("bun test"), vec![paths.manifest.clone()], "declared")
            } else {
                unknown("No test command was found in the crawled files.")
            },
            "lint": unknown("No lint command was found in the crawled files."),
            "typecheck": unknown("No typecheck command was found in the crawled files."),
            "dev": if paths.has_manifest {
                leaf(json!("bun run dev"), vec![paths.manifest.clone()], "declared")
            } else {
                unknown("No dev command was found in the crawled files.")
            },
            "tryOut": unknown("No try-out command was found in the crawled files."),
            "release": unknown("No release command was found in the crawled files."),
        });

        let level = if self.arguments.contains("discover-sheet-no-happy-path") {
            json!({
                "level": "unit",
                "tests": "1",
                "paths": [paths.tests.clone()],
                "command": "npm test",
                "fixtures": [],
            })
        } else {
            json!({
                "level": "unit",
                "tests": "1",
                "happyPath": if self.arguments.contains("discover-sheet-happy-overflow") { "2" } else { "1" },
                "paths": [paths.tests.clone()],
                "command": "npm run test:unit",
                "fixtures": [],
            })
        };

        let architecture = if paths.has_source {
            json!({
                "contexts": leaf(
                    json!([
                        {
                            "name": "Checkout",
                            "path": "src/checkout",
                            "responsibility": "Turns a cart into a placed order.",
                            "entryPoints": ["src/checkout/flow.ts"],
                        },
                        {
                            "name": "Orders",
                            "path": "src",
                            "responsibility": "Owns order records and order totals.",
                            "entryPoints": ["src"],
                        },
                    ]),
                    vec!["src".to_string()],
                    "observed",
                ),
                "dependencies": leaf(
                    json!([{ "from": "Checkout", "to": "Orders" }]),
                    vec!["src".to_string()],
                    "observed",
                ),
                "dependencyDirection": leaf(
                    json!("Dependencies point inward toward the Orders domain code."),
                    vec!["src".to_string()],
                    "inferred",
                ),
                "externalBoundaries": leaf(
                    json!(["PostgreSQL", "api.stripe.com"]),
                    vec!["src".to_string()],
                    "observed",
                ),
                "sharedKernels": leaf(
                    json!(["src/shared"]),
                    vec!["src".to_string()],
                    "observed",
                ),
            })
        } else {
            let reason = "No source directory was found in the crawled files.";
            json!({
                "contexts": unknown(reason),
                "dependencies": unknown(reason),
                "dependencyDirection": unknown(reason),
                "externalBoundaries": unknown(reason),
                "sharedKernels": unknown(reason),
            })
        };

        let ci = match &paths.ci {
            Some(ci) => json!({
                "provider": leaf(json!("GitHub Actions"), vec![ci.clone()], "observed"),
                "triggers": leaf(json!(["push"]), vec![ci.clone()], "observed"),
                "jobs": leaf(json!(["test"]), vec![ci.clone()], "observed"),
                "qualityGates": leaf(
                    json!([{ "name": "bun test", "checks": "Runs the whole fixture test suite in CI." }]),
                    vec![ci.clone()],
                    "declared",
                ),
                "artifacts": leaf(json!([]), vec![ci.clone()], "observed"),
            }),
            None => json!({
                "provider": leaf(json!("none detected"), evidence.clone(), "observed"),
                "triggers": leaf(json!([]), evidence.clone(), "observed"),
                "jobs": leaf(json!([]), evidence.clone(), "observed"),
                "qualityGates": leaf(json!([]), evidence.clone(), "observed"),
                "artifacts": leaf(json!([]), evidence.clone(), "observed"),
            }),
        };

        let runtime = json!({
            "languages": leaf(
                json!([if self.arguments.contains("discover-versioned-names") { "TypeScript 5.6.2" } else { "TypeScript" }]),
                vec![paths.manifest.clone()],
                "declared",
            ),
            "runtimes": leaf(
                json!([if self.arguments.contains("discover-versioned-names") { "Bun 1.2.3" } else { "Bun" }]),
                vec![paths.manifest.clone()],
                "declared",
            ),
            "packageManagers": leaf(json!(["bun"]), vec![paths.manifest.clone()], "declared"),
            "versions": leaf(json!([]), vec![paths.manifest.clone()], "observed"),
            "manifests": if paths.has_manifest {
                leaf(json!(["package.json"]), vec![paths.manifest.clone()], "observed")
            } else {
                unknown("No manifest was found in the crawled files.")
            },
        });

        let routes = if self.arguments.contains("discover-sheet-routes") {
            json!(["/api/orders", "/", "GET /api/orders/:id"])
        } else {
            json!([])
        };
        let dependency_map = json!({
            "binaries": leaf(json!([]), vec![paths.manifest.clone()], "observed"),
            "packages": leaf(json!([]), vec![paths.manifest.clone()], "observed"),
            "routes": leaf(routes, vec![paths.manifest.clone()], "observed"),
            "jobs": leaf(json!([]), vec![paths.manifest.clone()], "observed"),
            "externalServices": leaf(json!([]), vec![paths.manifest.clone()], "observed"),
            "dataStores": leaf(json!([]), vec![paths.manifest.clone()], "observed"),
            "keyDependencies": leaf(json!([]), vec![paths.manifest.clone()], "declared"),
        });

        let delivery = json!({
            "artifactTarget": leaf(json!("package"), vec![paths.manifest.clone()], "declared"),
            "releaseChannels": leaf(json!([]), vec![paths.manifest.clone()], "declared"),
            "versionScheme": unknown("No versioning scheme was found in the crawled files."),
            "migrationPolicy": unknown("No migration policy was found in the crawled files."),
        });

        if self.arguments.contains("discover-invalid-sheet") {
            if let Some(stack) = stack.as_object_mut() {
                stack.insert("value".to_string(), json!(["x".repeat(200)]));
            }
        }
        if self.arguments.contains("discover-sheet-absolute") {
            if let Some(stack) = stack.as_object_mut() {
                stack.insert("evidence".to_string(), json!(["/etc/passwd"]));
            }
        }
        if self.arguments.contains("discover-sheet-stripped-home") {
            if let Some(stack) = stack.as_object_mut() {
                stack.insert("evidence".to_string(), json!(["home/ds/project/file.ts"]));
            }
        }
        if self.arguments.contains("discover-sheet-no-evidence") {
            if let Some(stack) = stack.as_object_mut() {
                stack.insert("evidence".to_string(), json!([]));
            }
        }
        if self.arguments.contains("discover-sheet-secret") {
            if let Some(artifact) = deployment
                .get_mut("artifact")
                .and_then(Value::as_object_mut)
            {
                artifact.insert("value".to_string(), json!(DISCOVER_SECRET));
            }
        }

        json!({
            "schemaVersion": 1,
            "definition": leaf(json!(definition), evidence.clone(), "declared"),
            "stack": stack,
            "deployment": deployment,
            "environments": leaf(
                json!([{ "name": "production", "purpose": "Changes reach production through a direct push." }]),
                evidence.clone(),
                "inferred",
            ),
            "commands": commands,
            "branching": {
                "defaultBranch": leaf(json!("main"), vec!["git branch".to_string()], "observed"),
                "mergeMethod": leaf(json!("merge commit"), vec!["git log".to_string()], "inferred"),
                "releaseBranches": leaf(json!([]), vec!["git branch".to_string()], "observed"),
                "model": leaf(json!("pull-request"), vec!["git log".to_string()], "inferred"),
            },
            "testing": {
                "levels": if paths.has_tests {
                    leaf(json!([level]), vec![paths.tests.clone()], "observed")
                } else {
                    unknown("No test files were found in the crawled files.")
                },
                "pyramid": if paths.has_tests {
                    leaf(
                        json!("Unit tests are the only observed level."),
                        vec![paths.tests.clone()],
                        "inferred",
                    )
                } else {
                    unknown("No test files were found in the crawled files.")
                },
            },
            "architecture": architecture,
            "ci": ci,
            "runtime": runtime,
            "dependencyMap": dependency_map,
            "delivery": delivery,
        })
    }

    fn discover_glossary(&self) -> (String, Vec<GlossaryConcept>) {
        let paths = self.discover_evidence();
        let available = if paths.available.is_empty() {
            vec![".".to_string()]
        } else {
            paths.available.clone()
        };
        let first = available[0].clone();
        let second = available.get(1).cloned().unwrap_or_else(|| first.clone());
        let first_grounding = format!("code:{first}");
        let second_grounding = format!("code:{second}");
        let prose = self.arguments.argument("discover-prose").unwrap_or(
            "A fixture host with a small order domain used to verify the Discover crawl",
        );
        let seed = discover_one_sentence(prose, 152);
        let seed = seed.trim_end_matches('.');
        let label = |language: &'static str, text: String| GlossaryLabel { language, text };

        let order = GlossaryConcept {
            id: "order".to_string(),
            pref_labels: vec![label("en", "Order".to_string())],
            alt_labels: Vec::new(),
            hidden_labels: Vec::new(),
            definitions: vec![label(
                "en",
                discover_one_sentence(&format!("{seed} names one customer order request"), 160),
            )],
            status: "unconfirmed",
            origin: "owner",
            kind: "entity",
            grounding: vec![if self.arguments.contains("discover-glossary-home-path") {
                "code:app/home/page.tsx".to_string()
            } else {
                first_grounding.clone()
            }],
            related: Vec::new(),
        };
        let order_total = GlossaryConcept {
            id: if self.arguments.contains("discover-glossary-invalid") {
                "order".to_string()
            } else {
                "order-total".to_string()
            },
            pref_labels: vec![label("en", "Order Total".to_string())],
            alt_labels: Vec::new(),
            hidden_labels: Vec::new(),
            definitions: vec![label(
                "en",
                discover_one_sentence(&format!("{seed} sums the lines of one order"), 160),
            )],
            status: "proposed",
            origin: "llm",
            kind: "value",
            grounding: vec![if self.arguments.contains("discover-glossary-grounding") {
                "code:src/does-not-exist.ts".to_string()
            } else {
                second_grounding.clone()
            }],
            related: Vec::new(),
        };
        let option = GlossaryConcept {
            id: "option".to_string(),
            pref_labels: vec![label("en", "Option".to_string())],
            alt_labels: Vec::new(),
            hidden_labels: Vec::new(),
            definitions: vec![label(
                "en",
                discover_one_sentence(&format!("{seed} names an entry of a choice list"), 160),
            )],
            status: "unconfirmed",
            origin: "owner",
            kind: "entity",
            grounding: vec![second_grounding.clone()],
            related: Vec::new(),
        };
        let concepts = if self.arguments.contains("discover-glossary-drop") {
            vec![order]
        } else {
            vec![order, option, order_total]
        };

        let mut lines = vec![
            "boundedContext: orders".to_string(),
            "titles:".to_string(),
            "  - language: en".to_string(),
            format!("    text: {}", json!("Orders")),
            "concepts:".to_string(),
        ];
        for concept in &concepts {
            lines.extend(glossary_concept_lines(concept));
        }
        (format!("{}\n", lines.join("\n")), concepts)
    }

    fn discover_skill_for(&self, agent: &str) -> Option<DiscoverSkill> {
        discover_skills()
            .into_iter()
            .find(|skill| skill.name == agent)
    }
}

struct DiscoverSkill {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    body: Vec<String>,
}

fn discover_skills() -> Vec<DiscoverSkill> {
    let body = |lines: &[&str]| {
        lines
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<String>>()
    };
    vec![
        DiscoverSkill {
            name: "discover-testing-strategy",
            title: "Testing strategy",
            description: "Apply the observed unit-test level and the project's recorded test command before requesting review.",
            body: body(&[
                "- Run `bun test` from the repository root before review.",
                "- Treat the unit level as the only implemented test level; add new cases there.",
                "- Add a failing case first and keep one assertion focus per test file.",
                "- Report untested areas as unknown instead of inventing an integration or end-to-end suite.",
            ]),
        },
        DiscoverSkill {
            name: "discover-naming-conventions",
            title: "Naming conventions",
            description: "Name code after the grounded glossary terms and keep the observed casing across the project.",
            body: body(&[
                "- Name domain types and functions after the preferred labels in .omp/discover/glossary/orders.glossary.yaml.",
                "- Keep file names kebab-case and exported types PascalCase.",
                "- Use camelCase for functions, variables, and flags.",
                "- Reject aliases the glossary does not define; propose new terms through the glossary process in .omp/discover/glossary/orders.glossary.yaml.",
            ]),
        },
        DiscoverSkill {
            name: "discover-coding-conventions",
            title: "Coding conventions",
            description: "Keep typed, explicit code that reuses the dependencies the manifest already records.",
            body: body(&[
                "- Keep exported functions typed; never leave an implicit any boundary.",
                "- Handle recoverable errors at the caller; never swallow a failure silently.",
                "- Prefer an already-installed dependency over adding a new one.",
                "- Run `bun test` before claiming a change is complete.",
            ]),
        },
        DiscoverSkill {
            name: "discover-architecture-boundaries",
            title: "Architecture and boundaries",
            description: "Keep domain behavior inside its bounded context and preserve the observed dependency direction.",
            body: body(&[
                "- Keep domain behavior inside its bounded context.",
                "- Point imports inward toward domain modules; never import delivery code from the domain.",
                "- Do not add a cross-context import without recording the boundary in .omp/discover/glossary/orders.glossary.yaml.",
                "- Treat an external service as absent until a manifest or source file declares one.",
            ]),
        },
        DiscoverSkill {
            name: "discover-glossary",
            title: "Glossary",
            description: "Use the canonical glossary, honor human decisions, and propose new terms explicitly.",
            body: body(&[
                "- Treat .omp/discover/glossary/orders.glossary.yaml as the canonical glossary for every naming decision.",
                "- Never write a confirmed status into a generated glossary; only a human confirm decision may do that.",
                "- Reject a proposed term with a non-empty reason instead of deleting it.",
                "- Propose new terms through Discover with grounding and let a human confirm them.",
                "- Never label code with an invalidated preferred label; no concept is invalidated in this baseline.",
            ]),
        },
    ]
}

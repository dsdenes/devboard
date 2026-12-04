use std::fs;
use std::path::Path;
use std::process::Command;

use super::super::Stub;

impl Stub {
    pub(crate) fn run_setup_step(&self, text: &str) -> Result<(), String> {
        self.sleep_ms(self.number_argument("setup-delay-ms"));
        let root = self.cwd.clone();
        if text.contains("codebase-setup-design") {
            self.prepare_design(&root)
        } else {
            self.prepare_ast_grep(&root)
        }
    }

    fn prepare_design(&self, root: &Path) -> Result<(), String> {
        self.stream("Writing DESIGN.md and design/tokens.json");
        write(
            &root.join("DESIGN.md"),
            "# Fixture design\n\n## Layout\n\nThe spacing base unit is 4px on a 4/8/16 scale with a \
             24px section rhythm. Component padding is 8px, gaps are 8px, and the container is \
             1200px wide.\n",
        )?;
        write(
            &root.join("design/tokens.json"),
            "{\n  \"color\": {\n    \"primary\": {\n      \"$value\": \"#000000\",\n      \"$type\": \
             \"color\"\n    }\n  }\n}\n",
        )?;
        let package = root.join("node_modules/@google/design.md");
        fs::create_dir_all(&package).map_err(|error| error.to_string())?;
        write(
            &package.join("package.json"),
            "{\"name\":\"@google/design.md\",\"bin\":{\"design.md\":\"cli.js\"}}\n",
        )?;
        write(
            &package.join("cli.js"),
            "#!/bin/sh\nprintf '{\"summary\":{\"errors\":0,\"warnings\":0},\"findings\":[]}'\n",
        )?;
        make_executable(&package.join("cli.js"))?;
        self.commit_and_push(
            root,
            &["DESIGN.md", "design/tokens.json"],
            "docs(design): prepare the design system",
        )
    }

    fn prepare_ast_grep(&self, root: &Path) -> Result<(), String> {
        self.stream("Writing the ast-grep rule set and the CI quality gate");
        write(
            &root.join("sgconfig.yml"),
            "ruleDirs:\n  - rules\ntestConfigs:\n  - testDir: rule-tests\n",
        )?;
        write(
            &root.join("rules/prefer-const.yml"),
            "id: prefer-const\nlanguage: TypeScript\nseverity: error\nmessage: Prefer const over \
             var.\nrule:\n  pattern: var $NAME = $VALUE\n",
        )?;
        write(
            &root.join("rule-tests/prefer-const-test.yml"),
            "id: prefer-const\nvalid:\n  - const total = 1\ninvalid:\n  - var total = 1\n",
        )?;
        write(
            &root.join("rule-tests/__snapshots__/prefer-const-snapshot.yml"),
            "id: prefer-const\nsnapshots:\n  var total = 1:\n    labels:\n    - source: var total = \
             1\n      style: primary\n      start: 0\n      end: 13\n",
        )?;
        let workflow = root.join(".github/workflows/ci.yml");
        let existing = fs::read_to_string(&workflow).map_err(|error| error.to_string())?;
        write(
            &workflow,
            &format!(
                "{existing}  quality:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: \
                 actions/checkout@v4\n      - run: ast-grep scan\n"
            ),
        )?;
        self.commit_and_push(
            root,
            &[
                "sgconfig.yml",
                "rules/prefer-const.yml",
                "rule-tests/prefer-const-test.yml",
                "rule-tests/__snapshots__/prefer-const-snapshot.yml",
                ".github/workflows/ci.yml",
            ],
            "ci(quality): add the ast-grep rule set",
        )
    }

    fn commit_and_push(&self, root: &Path, paths: &[&str], subject: &str) -> Result<(), String> {
        let mut add = Command::new("git");
        add.arg("-C").arg(root).arg("add");
        for path in paths {
            add.arg(path);
        }
        run(&mut add)?;
        run(Command::new("git").arg("-C").arg(root).args([
            "-c",
            "user.name=Codebase Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "-q",
            "-m",
            subject,
        ]))?;
        let pushed = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["push", "--quiet", "origin", "HEAD:main"])
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !pushed {
            self.stream("The upstream refused the setup landing.");
            run(Command::new("git")
                .arg("-C")
                .arg(root)
                .args(["reset", "--hard", "HEAD~1"]))?;
            return Ok(());
        }
        run(Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["fetch", "--quiet", "origin"]))?;
        self.stream("The setup landed and its remote tip is verified.");
        Ok(())
    }
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::write(path, text).map_err(|error| error.to_string())
}

fn run(command: &mut Command) -> Result<(), String> {
    let output = command.output().map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path)
        .map_err(|error| error.to_string())?
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).map_err(|error| error.to_string())
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

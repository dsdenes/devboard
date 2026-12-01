//! The `/prepare-skills` turn and the skill files it writes.

use std::fs;

use super::super::Stub;

impl Stub {
    /// The `/prepare-skills` turn: research noise, then the installed skills.
    pub(crate) fn run_prepare_skills(&self) -> std::result::Result<(), String> {
        self.stream("Researching public standards, architecture patterns, and testing practice");
        self.sleep_ms(self.number_argument("delay-ms"));
        let count = self
            .number_argument("questions")
            .map(|value| value.max(0.0) as u64)
            .unwrap_or(0);
        self.ask_questions(count)?;
        if self.arguments.contains("prepare-skills-error") {
            self.exit_stub(1);
        }
        self.write_prepared_skills();
        self.log("prepared");
        self.stream("Reviewed every installed skill; no contradictions");
        Ok(())
    }

    fn write_prepared_skills(&self) {
        if self.arguments.contains("prepare-skills-empty") {
            return;
        }
        self.write_skill(
            "dependency-direction",
            "Choose dependency direction and boundary ownership for any layered design.",
            "# Dependency direction\n\n- Always declare dependencies in one direction.\n- \
             Keep policy separate from delivery and storage concerns.\n",
            None,
        );
        self.write_skill(
            "cohesive-units",
            "Organize units of code so each owns one cohesive responsibility.",
            "# Cohesive units\n\n- Prefer small units with one responsibility.\n- \
             Keep each public interface narrow and explicit.\n",
            None,
        );
        self.write_skill(
            "behavior-first-testing",
            "Verify observable behavior with focused automated tests.",
            "# Behavior-first testing\n\n- Test observable behavior at the public boundary.\n- \
             Prefer focused tests that fail for one reason.\n",
            None,
        );

        if self.arguments.contains("prepare-skills-conflict") {
            self.write_skill(
                "dependency-direction",
                "Choose dependency direction and boundary ownership for any layered design.",
                "# Dependency direction\n\n- Always use dependency injection.\n- \
                 Keep policy separate from delivery and storage concerns.\n",
                None,
            );
            // The contradiction check pairs one positive directive with the
            // same subject stated negatively in another skill. The conflict
            // fixture writes that second skill, so the flag produces the
            // contradiction it is named for.
            self.write_skill(
                "cohesive-units",
                "Organize units of code so each owns one cohesive responsibility.",
                "# Cohesive units\n\n- Never use dependency injection.\n- \
                 Keep each public interface narrow and explicit.\n",
                None,
            );
        }
        if self.arguments.contains("prepare-skills-collision") {
            let name = self
                .arguments
                .argument("collision-name")
                .unwrap_or("custom-skill");
            self.write_skill(
                name,
                "A generated skill placed at an unmanaged skill's name.",
                "# Generated skill\n\n- Keep one writer for every installed skill.\n",
                None,
            );
        }
        if self.arguments.contains("prepare-skills-invalid") {
            self.write_skill(
                "invalid-skill",
                "",
                "# Invalid skill\n\n- Missing a description.\n",
                Some("name: Invalid Name\ndescription:"),
            );
        }

        // The peer crosses the write boundary: a file inside a hand-authored
        // skill, and a whole new skill directory without the managed marker.
        if self.arguments.contains("prepare-skills-unmanaged-write") {
            let directory = self.cwd.join(".omp/skills/house-style");
            let _ = fs::create_dir_all(&directory);
            let _ = fs::write(
                directory.join("extra.md"),
                "# Extra\n\n- Added by the preparation peer.\n",
            );
            self.log("unmanaged house-style/extra.md");
        }
        if self.arguments.contains("prepare-skills-unmanaged-skill") {
            let directory = self.cwd.join(".omp/skills/stray-style");
            let _ = fs::create_dir_all(&directory);
            let _ = fs::write(
                directory.join("SKILL.md"),
                "---\nname: stray-style\ndescription: A hand-authored skill the peer invented.\n\
                 ---\n\n# Stray style\n\n- Keep one writer.\n",
            );
            self.log("unmanaged stray-style/SKILL.md");
        }
    }

    fn write_skill(&self, name: &str, description: &str, body: &str, header: Option<&str>) {
        let directory = self.cwd.join(".omp/skills").join(name);
        let _ = fs::create_dir_all(&directory);
        let header = header
            .map(str::to_string)
            .unwrap_or_else(|| format!("name: {name}\ndescription: {description}"));
        let text =
            format!("---\n{header}\nmetadata:\n  devboard-managed: \"true\"\n---\n\n{body}\n");
        let _ = fs::write(directory.join("SKILL.md"), text);
        self.log(&format!("skill {name}"));
    }
}

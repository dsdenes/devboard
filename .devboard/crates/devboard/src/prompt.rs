//! Every prompt and prompt template the harness sends to an agent.
//!
//! The bytes live under `.devboard/prompts/`; this module embeds those files at
//! build time so one source serves the source checkout, an installed host, and
//! the tests. `render` substitutes `{{name}}` placeholders and keeps
//! `{{#name}}...{{/name}}` blocks only when `name` has a non-empty value.

pub const ASK: &str = include_str!("../../../prompts/ask.md");
pub const ASK_FOLLOW_UP: &str = include_str!("../../../prompts/ask-follow-up.md");
pub const ASK_GUIDANCE: &str = include_str!("../../../prompts/ask-guidance.md");
pub const GOAL_REVISION: &str = include_str!("../../../prompts/goal-revision.md");
pub const ADR_RESOLVE_SINGLE: &str = include_str!("../../../prompts/adr-resolve-single.md");
pub const IMPLEMENT_ISSUE_PR: &str = include_str!("../../../prompts/implement-issue-pr.md");
pub const IMPLEMENT_ISSUE_CONTINUATION: &str =
    include_str!("../../../prompts/implement-issue-continuation.md");
pub const IMPLEMENT_ISSUE_PR_CONTINUATION: &str =
    include_str!("../../../prompts/implement-issue-pr-continuation.md");
pub const PR_MAINTENANCE: &str = include_str!("../../../prompts/pr-maintenance.md");
pub const MCP_OPTIMIZER: &str = include_str!("../../../prompts/mcp-optimizer.md");
pub const MCP_OPTIMIZER_CATALOG: &str = include_str!("../../../prompts/mcp-optimizer-catalog.md");
pub const MCP_OPTIMIZER_ISSUES_UNAVAILABLE: &str =
    include_str!("../../../prompts/mcp-optimizer-issues-unavailable.md");
pub const FLOW_SURGICAL_CHANGE: &str = include_str!("../../../prompts/flow-surgical-change.md");
pub const FLOW_CHANGE_CONTEXT: &str = include_str!("../../../prompts/flow-change-context.md");
pub const FLOW_DECISION_CONTEXT: &str = include_str!("../../../prompts/flow-decision-context.md");

pub fn render(template: &str, variables: &[(&str, &str)]) -> String {
    let mut rendered = String::with_capacity(template.len());
    expand(template.trim_end_matches('\n'), variables, &mut rendered);
    rendered
}

fn expand(template: &str, variables: &[(&str, &str)], rendered: &mut String) {
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        rendered.push_str(&rest[..start]);
        let tail = &rest[start + 2..];
        if let Some(block) = tail.strip_prefix('#') {
            let Some(name_end) = block.find("}}") else {
                rendered.push_str(&rest[start..]);
                return;
            };
            let name = &block[..name_end];
            let inner = &block[name_end + 2..];
            let close = format!("{{{{/{name}}}}}");
            let Some(close_at) = inner.find(&close) else {
                rendered.push_str(&rest[start..]);
                return;
            };
            if variable(variables, name).is_some_and(|value| !value.is_empty()) {
                expand(&inner[..close_at], variables, rendered);
            }
            rest = &inner[close_at + close.len()..];
            continue;
        }
        let Some(name_end) = tail.find("}}") else {
            rendered.push_str(&rest[start..]);
            return;
        };
        let name = &tail[..name_end];
        match variable(variables, name) {
            Some(value) => rendered.push_str(value),
            None => rendered.push_str(&rest[start..start + 2 + name_end + 2]),
        }
        rest = &tail[name_end + 2..];
    }
    rendered.push_str(rest);
}

fn variable<'a>(variables: &'a [(&str, &str)], name: &str) -> Option<&'a str> {
    variables
        .iter()
        .find_map(|(key, value)| (*key == name).then_some(*value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_replaced_once_and_unknown_names_stay_put() {
        assert_eq!(
            render("{{a}} {{b}} {{a}}", &[("a", "{{b}}"), ("b", "two")]),
            "{{b}} two {{b}}"
        );
        assert_eq!(render("keep {{missing}}", &[]), "keep {{missing}}");
    }

    #[test]
    fn an_optional_block_follows_its_value() {
        let template = "head{{#note}}\n\nNote: {{note}}{{/note}}";
        assert_eq!(render(template, &[("note", "")]), "head");
        assert_eq!(render(template, &[("note", "why")]), "head\n\nNote: why");
        assert_eq!(render(template, &[]), "head");
    }

    #[test]
    fn a_trailing_newline_never_reaches_the_agent() {
        assert_eq!(render("one\n", &[]), "one");
        assert_eq!(render("one\n\n", &[]), "one");
    }

    #[test]
    fn every_full_prompt_opens_with_the_manifesto() {
        for template in [
            ASK,
            ASK_FOLLOW_UP,
            GOAL_REVISION,
            ADR_RESOLVE_SINGLE,
            IMPLEMENT_ISSUE_PR,
            IMPLEMENT_ISSUE_CONTINUATION,
            IMPLEMENT_ISSUE_PR_CONTINUATION,
            PR_MAINTENANCE,
            MCP_OPTIMIZER,
        ] {
            assert!(
                template.trim_start().starts_with("## Manifesto"),
                "{template:.40}"
            );
        }
    }
}

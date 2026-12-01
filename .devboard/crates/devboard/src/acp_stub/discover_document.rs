//! The Discover documents: evidence paths, sheet leaves, and glossary concepts.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{json, Map, Value};

use super::DISCOVER_SECRET;

pub(super) struct EvidencePaths {
    pub(super) available: Vec<String>,
    pub(super) primary: String,
    pub(super) manifest: String,
    pub(super) tests: String,
    pub(super) ci: Option<String>,
    pub(super) has_manifest: bool,
    pub(super) has_tests: bool,
    pub(super) has_source: bool,
}

const DISCOVER_EVIDENCE_CANDIDATES: [&str; 5] = [
    "README.md",
    "package.json",
    "src",
    "test",
    ".github/workflows",
];

/// Existing repo-relative evidence paths, in candidate order, plus a safe
/// fallback.
pub(super) fn discover_evidence_paths(cwd: &Path) -> EvidencePaths {
    let available: Vec<String> = DISCOVER_EVIDENCE_CANDIDATES
        .iter()
        .filter(|path| cwd.join(path).exists())
        .map(|path| path.to_string())
        .collect();
    let fallback = if available.is_empty() {
        vec![".".to_string()]
    } else {
        available.clone()
    };
    let first = fallback[0].clone();
    let has_manifest = cwd.join("package.json").exists();
    let has_source = cwd.join("src").exists();
    let has_tests = cwd.join("test").exists();
    EvidencePaths {
        available,
        primary: first.clone(),
        manifest: if has_manifest {
            "package.json".to_string()
        } else {
            first.clone()
        },
        tests: if has_tests { "test".to_string() } else { first },
        ci: cwd
            .join(".github/workflows")
            .exists()
            .then(|| ".github/workflows".to_string()),
        has_manifest,
        has_tests,
        has_source,
    }
}

pub(super) fn leaf(value: Value, evidence: Vec<String>, confidence: &str) -> Value {
    let unique: BTreeSet<String> = evidence.into_iter().collect();
    json!({
        "value": value,
        "evidence": unique.into_iter().collect::<Vec<String>>(),
        "confidence": confidence,
    })
}

pub(super) fn unknown(reason: &str) -> Value {
    json!({
        "value": null,
        "evidence": [],
        "confidence": "unknown",
        "reason": reason,
    })
}

/// One-line, one-sentence bounded prose no longer than `limit` characters.
pub(super) fn discover_one_sentence(text: &str, limit: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<&str>>().join(" ");
    let mut flat = collapsed.trim_end_matches(['.', '!', '?']).to_string();
    let mut cleaned = String::with_capacity(flat.len());
    let mut chars = flat.chars().peekable();
    while let Some(character) = chars.next() {
        if matches!(character, '.' | '!' | '?')
            && chars.peek().is_some_and(|next| next.is_whitespace())
        {
            cleaned.push(' ');
            while chars.peek().is_some_and(|next| next.is_whitespace()) {
                chars.next();
            }
            continue;
        }
        cleaned.push(character);
    }
    flat = cleaned;
    let length = flat.chars().count();
    if length > limit.saturating_sub(1) {
        let truncated: String = flat.chars().take(limit.saturating_sub(1)).collect();
        format!("{}.", truncated.trim_end())
    } else {
        format!("{flat}.")
    }
}

pub(super) struct GlossaryLabel {
    pub(super) language: &'static str,
    pub(super) text: String,
}

pub(super) struct HiddenLabel {
    pub(super) language: &'static str,
    pub(super) text: String,
    pub(super) reason: String,
    pub(super) rejected_on: String,
}

pub(super) struct GlossaryConcept {
    pub(super) id: String,
    pub(super) pref_labels: Vec<GlossaryLabel>,
    pub(super) alt_labels: Vec<GlossaryLabel>,
    pub(super) hidden_labels: Vec<HiddenLabel>,
    pub(super) definitions: Vec<GlossaryLabel>,
    pub(super) status: &'static str,
    pub(super) origin: &'static str,
    pub(super) kind: &'static str,
    pub(super) grounding: Vec<String>,
    pub(super) related: Vec<String>,
}

pub(super) fn glossary_label_lines(field: &str, labels: &[GlossaryLabel]) -> Vec<String> {
    if labels.is_empty() {
        return vec![format!("    {field}: []")];
    }
    let mut lines = vec![format!("    {field}:")];
    for label in labels {
        lines.push(format!("      - language: {}", label.language));
        lines.push(format!("        text: {}", json!(label.text)));
    }
    lines
}

pub(super) fn glossary_concept_lines(concept: &GlossaryConcept) -> Vec<String> {
    let mut lines = vec![format!("  - id: {}", concept.id)];
    lines.extend(glossary_label_lines("prefLabels", &concept.pref_labels));
    lines.extend(glossary_label_lines("altLabels", &concept.alt_labels));
    if concept.hidden_labels.is_empty() {
        lines.push("    hiddenLabels: []".to_string());
    } else {
        lines.push("    hiddenLabels:".to_string());
        for label in &concept.hidden_labels {
            lines.push(format!("      - language: {}", label.language));
            lines.push(format!("        text: {}", json!(label.text)));
            lines.push(format!("        reason: {}", json!(label.reason)));
            lines.push(format!("        rejectedOn: {}", json!(label.rejected_on)));
        }
    }
    lines.extend(glossary_label_lines("definitions", &concept.definitions));
    lines.push("    scopeNote: null".to_string());
    lines.push("    example: null".to_string());
    lines.push("    historyNote: null".to_string());
    lines.push(format!("    status: {}", concept.status));
    lines.push(format!("    origin: {}", concept.origin));
    lines.push("    standardRef: null".to_string());
    lines.push(format!("    kind: {}", concept.kind));
    lines.push("    grounding:".to_string());
    for entry in &concept.grounding {
        lines.push(format!("      - {}", json!(entry)));
    }
    lines.push("    broader: null".to_string());
    lines.push(format!("    related: {}", json!(concept.related)));
    lines
}

/// Scores the fixture concepts; the generic `option` scores lowest on purpose.
pub(super) fn significance_score(id: &str) -> Value {
    match id {
        "order" => json!({
            "score": 80,
            "reason": "Every fixture checkout creates one order record.",
        }),
        "option" => json!({
            "score": 10,
            "reason": "A framework option token, not a domain term.",
        }),
        "order-total" => json!({
            "score": 90,
            "reason": "The order total is the domain's central summed value.",
        }),
        _ => json!({
            "score": 50,
            "reason": "Observed in the fixture host.",
        }),
    }
}

pub(super) fn discover_significance_sidecar(concepts: &[GlossaryConcept], defect: &str) -> Value {
    let mut ids: Vec<String> = Vec::new();
    for concept in concepts {
        if !ids.contains(&concept.id) {
            ids.push(concept.id.clone());
        }
    }
    let mut entries = Map::new();
    for id in &ids {
        entries.insert(id.clone(), significance_score(id));
    }
    let first = ids.first().cloned();
    let second = ids.get(1).cloned().or_else(|| first.clone());
    match defect {
        "unknown-concept" => {
            if let Some(id) = &second {
                entries.remove(id);
            }
        }
        "extra-concept" => {
            if first.is_some() {
                entries.insert(
                    "ghost-term".to_string(),
                    json!({ "score": 50, "reason": "A concept that is not staged." }),
                );
            }
        }
        "score" => {
            entries.insert(
                "option".to_string(),
                json!({ "score": 101, "reason": "Out of range." }),
            );
        }
        "reason-empty" => {
            entries.insert("option".to_string(), json!({ "score": 10, "reason": "  " }));
        }
        "reason-multiline" => {
            entries.insert(
                "option".to_string(),
                json!({ "score": 10, "reason": "One line.\nA second line." }),
            );
        }
        "reason-absolute" => {
            entries.insert(
                "option".to_string(),
                json!({ "score": 10, "reason": "/home/operator/secret.ts defines it." }),
            );
        }
        "reason-secret" => {
            entries.insert(
                "option".to_string(),
                json!({ "score": 10, "reason": format!("Pinned by {DISCOVER_SECRET}") }),
            );
        }
        _ => {}
    }
    let mut contexts = Map::new();
    contexts.insert("orders".to_string(), Value::Object(entries));
    match defect {
        "unknown-context" => {
            contexts.insert(
                "other-context".to_string(),
                json!({ "another-term": { "score": 50, "reason": "Not a staged context." } }),
            );
        }
        "extra-key" => {
            return json!({ "schemaVersion": 1, "contexts": contexts, "note": "extra" });
        }
        "schema" => {
            return json!({ "schemaVersion": 2, "contexts": contexts });
        }
        "score-object" => {
            return json!({
                "schemaVersion": 1,
                "contexts": {
                    "orders": { "order": { "score": "80", "reason": "Text score." } },
                },
            });
        }
        _ => {}
    }
    json!({ "schemaVersion": 1, "contexts": contexts })
}

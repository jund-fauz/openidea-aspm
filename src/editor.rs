//! Gutter icons on global functions, and actions on the conflict markers ASPM leaves in a file.

use crate::Main;
use crate::model::slashes;
use crate::script::{conflict, global_functions};
use openidea_plugin::language_features::{CodeLens, GutterAction, LanguageFeatures};
use openidea_plugin::providers::Document;
use openidea_plugin::{Position, Range, host, text};

/// `path` relative to the nearest folder above it holding `.clasp.json`, without its extension: the
/// name of the file on Google.
fn script_file(path: &str) -> Option<String> {
    let path = slashes(path);
    let lower = path.to_lowercase();
    let source =
        [".js", ".gs", ".ts"].iter().any(|e| lower.ends_with(e)) && !lower.ends_with(".d.ts");
    if !source || lower.contains("/node_modules/") {
        return None;
    }
    let project = host::project_of(&path)?;
    let root = slashes(&project.root().ok()?);
    let rel = path.get(root.len()..)?.trim_start_matches('/');
    let mut dir = rel;
    loop {
        dir = dir.rfind('/').map_or("", |i| &dir[..i]);
        let config = if dir.is_empty() {
            ".clasp.json".to_owned()
        } else {
            format!("{dir}/.clasp.json")
        };
        if project.exists(&config).unwrap_or(false) {
            let inside = rel[dir.len()..].trim_start_matches('/');
            return Some(inside[..inside.rfind('.')?].to_owned());
        }
        if dir.is_empty() {
            return None;
        }
    }
}

impl LanguageFeatures for Main {
    fn gutter_actions(&mut self, doc: &Document) -> Vec<GutterAction> {
        let functions = global_functions(&doc.text);
        if functions.is_empty() {
            return Vec::new();
        }
        let Some(hint) = script_file(&doc.path) else {
            return Vec::new();
        };
        functions
            .into_iter()
            .map(|(at, name)| GutterAction {
                line: text::position(&doc.text, at).line,
                icon: Some("gutter-run".into()),
                tooltip: format!("Push & Run '{name}' in Apps Script"),
                command: "run-function".into(),
                argument: Some(
                    serde_json::json!({ "path": doc.path, "name": name, "hint": hint }).to_string(),
                ),
            })
            .collect()
    }

    fn code_lenses(&mut self, doc: &Document) -> Vec<CodeLens> {
        let Some((line, theirs)) = conflict(&doc.text) else {
            return Vec::new();
        };
        if self
            .state
            .as_ref()
            .and_then(|s| s.containing(&doc.path))
            .is_none()
        {
            return Vec::new();
        }
        let at = Position::new(line, 0);
        let lens = |title: String, command: &str| CodeLens {
            range: Range { start: at, end: at },
            title,
            command: command.into(),
            argument: Some(doc.path.clone()),
        };
        vec![
            lens(
                format!("ASPM: merge conflicts (local vs {theirs}). Resolve in merge tool..."),
                "resolve",
            ),
            lens("Use Local".into(), "use-local"),
            lens(format!("Use {theirs}"), "use-theirs"),
            lens("Abort Merge".into(), "abort-merge"),
            lens("Diff...".into(), "file-diff"),
        ]
    }
}

//! Compare Library Versions: what changed between two versions of a library the project calls, or of
//! the project itself. ASPM fetches them; any script the user can view will do.

use crate::dialogs::Dialog;
use crate::model::{ProjectItem, slashes};
use crate::{Main, Then, compat};
use openidea_plugin::{Error, FileDiff, Invocation, host};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const VIEW: &str = "versions";
/// The code as it is now, which clasp calls HEAD.
const LATEST: &str = "latest";

/// A script whose versions can be compared.
#[derive(Clone, Debug, PartialEq)]
struct Source {
    name: String,
    script: String,
    /// The version this project calls; `None` for the project itself.
    used: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct VersionFile {
    path: String,
    /// `added`, `deleted` or `modified`.
    change: String,
    from_text: Option<String>,
    to_text: Option<String>,
}

#[derive(Clone)]
pub struct VersionsPanel {
    sources: Vec<Source>,
    /// Why the libraries are missing from `sources`.
    note: Option<&'static str>,
    source: usize,
    /// `latest`, then the numbers, newest first. Empty until ASPM listed them.
    versions: Vec<String>,
    descriptions: BTreeMap<String, String>,
    from: String,
    to: String,
    /// What changed from `from` to `to`, once compared.
    files: Option<Vec<VersionFile>>,
    status: String,
    error: bool,
    /// The request whose answer is awaited.
    waiting: Option<u64>,
}

fn label(version: &str) -> String {
    if version == LATEST {
        "Latest code (HEAD)".into()
    } else {
        format!("Version {version}")
    }
}

/// The same, inside a sentence.
fn named(version: &str) -> String {
    if version == LATEST {
        "the latest code".into()
    } else {
        format!("version {version}")
    }
}

/// The libraries in the text of an `appsscript.json`, or `None` when it isn't valid.
fn libraries(manifest: &str) -> Option<Vec<Source>> {
    let manifest: Value = serde_json::from_str(manifest.trim_start_matches('\u{feff}')).ok()?;
    let listed = manifest["dependencies"]["libraries"].as_array();
    let libraries = listed.into_iter().flatten().filter_map(|l| {
        let script = l["libraryId"].as_str()?.trim();
        // It ends up in a URL
        let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        if script.is_empty() || !script.chars().all(valid) {
            return None;
        }
        // In development mode Google runs the latest code, whatever version is written there
        let version = match &l["version"] {
            _ if l["developmentMode"] == true => LATEST.into(),
            Value::String(v) => v.trim().to_owned(),
            v => v.to_string(),
        };
        Some(Source {
            name: l["userSymbol"].as_str().unwrap_or(script).to_owned(),
            script: script.to_owned(),
            used: Some(version),
        })
    });
    Some(libraries.collect())
}

/// What is most likely of interest, given what is `used`: for an outdated library what an update
/// brings, for an up-to-date one what the last update brought, else what is not in a version yet.
fn default_pair(versions: &[String], used: Option<&str>) -> Option<(String, String)> {
    let numbers: Vec<&String> = versions.iter().filter(|v| *v != LATEST).collect();
    let newest = *numbers.first()?;
    let (from, to) = match numbers.iter().position(|v| Some(v.as_str()) == used) {
        Some(0) if numbers.len() > 1 => (numbers[1].as_str(), newest.as_str()),
        Some(i) if i > 0 => (numbers[i].as_str(), newest.as_str()),
        _ => (newest.as_str(), LATEST),
    };
    Some((from.into(), to.into()))
}

impl VersionsPanel {
    fn say(&mut self, status: String, error: bool) {
        self.status = status;
        self.error = error;
    }

    fn chosen(&self) -> &Source {
        &self.sources[self.source]
    }

    /// Both are listed, and they differ.
    fn comparable(&self) -> bool {
        self.from != self.to
            && [&self.from, &self.to].map(|v| self.versions.contains(v)) == [true; 2]
    }

    fn failed(&mut self, error: &str) {
        let hint = if self.chosen().used.is_some() {
            "\nIf you can't open this library in Apps Script either, ask its owner for view access."
        } else {
            ""
        };
        self.say(format!("{error}{hint}"), true);
    }

    pub fn content(&self) -> Value {
        let source = self.chosen();
        let busy = self.waiting.is_some();
        let versions = self.versions.iter().map(|v| {
            // ASPM's own text for `latest` says no more than the label
            let about = self.descriptions.get(v).map(|d| d.trim());
            let about = about.filter(|d| !d.is_empty() && v != LATEST);
            let used = if source.used.as_ref() == Some(v) {
                " (used here)"
            } else {
                ""
            };
            let about = about.map_or(String::new(), |d| format!(": {d}"));
            json!({ "id": v, "label": format!("{}{used}{about}", label(v)) })
        });
        json!({
            "kind": "versions",
            "sources": self.sources.iter().map(|s| match &s.used {
                Some(v) => format!("{} (uses {})", s.name, named(v)),
                None => format!("This project: {}", s.name),
            }).collect::<Vec<_>>(),
            "source": self.source, "note": self.note,
            "versions": versions.collect::<Vec<_>>(), "from": self.from, "to": self.to,
            "status": self.status, "error": self.error,
            "files": self.files.iter().flatten()
                .map(|f| json!({ "path": f.path, "change": f.change }))
                .collect::<Vec<_>>(),
            "empty": if busy {
                "Loading..."
            } else if self.files.is_some() {
                "No differences"
            } else if self.comparable() {
                "Press Compare to see what changed."
            } else {
                "Nothing to compare yet"
            },
            "comparable": !busy && self.comparable(),
            // Something the user must solve elsewhere
            "stuck": !busy && (self.error || self.versions.len() < 2),
        })
    }
}

impl Main {
    pub fn open_versions(&mut self, ctx: &Invocation, p: &ProjectItem) -> Result<(), Error> {
        self.require(compat::VERSION_DIFF, "Comparing versions")?;
        let root = slashes(&p.path);
        let read = |file: &str| {
            let project = ctx.project()?;
            project.read_file(&format!("{root}/{file}")).ok()
        };
        // clasp keeps the script's files in `rootDir`, if there is one
        let folder = read(".clasp.json")
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v["rootDir"].as_str().map(slashes))
            .map(|dir| dir.trim_start_matches("./").to_owned())
            .filter(|dir| !matches!(dir.as_str(), "" | "."));
        let manifest = folder
            .and_then(|dir| read(&format!("{dir}/appsscript.json")))
            .or_else(|| read("appsscript.json"));
        let found = manifest.as_deref().and_then(libraries);
        let note = found.is_none().then_some(
            "The project's appsscript.json can't be read, so its libraries aren't listed.",
        );
        let mut sources = found.unwrap_or_default();
        sources.push(Source {
            name: p.name(),
            script: p.id.clone(),
            used: None,
        });
        let panel = VersionsPanel {
            sources,
            note,
            source: 0,
            versions: Vec::new(),
            descriptions: BTreeMap::new(),
            from: String::new(),
            to: String::new(),
            files: None,
            status: String::new(),
            error: false,
            waiting: None,
        };
        self.open(ctx, VIEW, Dialog::Versions(panel))?;
        self.list_versions(ctx);
        Ok(())
    }

    /// Sends `message` for the dialog. Only the answer to the newest request counts.
    fn ask_versions(&mut self, ctx: &Invocation, message: Value, status: String) {
        let id = self.new_id();
        let sent = self.call(ctx, message, Then::Versions(id));
        if let Some(panel) = self.panel(ctx).versions() {
            panel.files = None;
            panel.waiting = sent.is_ok().then_some(id);
            match sent {
                Ok(()) => panel.say(status, false),
                Err(e) => panel.say(e.to_string(), true),
            }
        }
        self.redraw(ctx, VIEW);
    }

    fn list_versions(&mut self, ctx: &Invocation) {
        let Some(panel) = self.panel(ctx).versions() else {
            return;
        };
        panel.versions.clear();
        panel.descriptions.clear();
        let status = format!("Getting the versions of {}...", panel.chosen().name);
        let message = json!({ "cmd": "script_versions", "script": panel.chosen().script });
        self.ask_versions(ctx, message, status);
    }

    fn compare_versions(&mut self, ctx: &Invocation) {
        let Some(panel) = self.panel(ctx).versions().filter(|p| p.comparable()) else {
            return;
        };
        let (from, to) = (&panel.from, &panel.to);
        let status = format!(
            "Comparing {} with {}. This takes a few seconds...",
            named(from),
            named(to)
        );
        let message = json!({ "cmd": "compare_versions", "script": panel.chosen().script, "from": from, "to": to });
        self.ask_versions(ctx, message, status);
    }

    pub fn versions_answered(&mut self, ctx: &Invocation, id: u64, answer: Result<Value, String>) {
        let panel = self.panel(ctx).versions();
        let Some(panel) = panel.filter(|p| p.waiting == Some(id)) else {
            return;
        };
        panel.waiting = None;
        let mut compare = false;
        match answer {
            Err(e) => panel.failed(&e),
            Ok(v) if v["type"] == "version_diff" => {
                let files: Vec<VersionFile> =
                    serde_json::from_value(v["files"].clone()).unwrap_or_default();
                let (from, to) = (named(&panel.from), named(&panel.to));
                let status = match files.len() {
                    0 => format!("Nothing changed from {from} to {to}."),
                    1 => format!("1 file changed from {from} to {to}."),
                    n => format!("{n} files changed from {from} to {to}."),
                };
                panel.say(status, false);
                panel.files = Some(files);
            }
            Ok(v) => {
                panel.versions = serde_json::from_value(v["versions"].clone()).unwrap_or_default();
                panel.descriptions =
                    serde_json::from_value(v["descriptions"].clone()).unwrap_or_default();
                match default_pair(&panel.versions, panel.chosen().used.as_deref()) {
                    Some(pair) => {
                        (panel.from, panel.to) = pair;
                        compare = true;
                    }
                    None => panel.say(
                        format!(
                            "{} has no saved versions yet. Create one in Apps Script with Deploy > New deployment, then try again.",
                            panel.chosen().name
                        ),
                        false,
                    ),
                }
            }
        }
        if compare {
            self.compare_versions(ctx);
        } else {
            self.redraw(ctx, VIEW);
        }
    }

    pub fn act_on_versions(
        &mut self,
        ctx: &Invocation,
        action: &str,
        message: &Value,
    ) -> Result<(), Error> {
        let text = |key: &str| message[key].as_str().unwrap_or_default().to_owned();
        let Some(panel) = self.panel(ctx).versions() else {
            return Ok(());
        };
        match action {
            "source" => {
                let source = message["source"].as_u64().unwrap_or(0) as usize;
                if source < panel.sources.len() {
                    panel.source = source;
                    self.list_versions(ctx);
                }
            }
            "choose" => {
                (panel.from, panel.to) = (text("from"), text("to"));
                // The files were those of another pair
                panel.files = None;
                panel.waiting = None;
                let same = panel.from == panel.to;
                let status = if same {
                    "Choose two different versions."
                } else {
                    ""
                };
                panel.say(status.into(), false);
                self.redraw(ctx, VIEW);
            }
            "compare" => self.compare_versions(ctx),
            "retry" if panel.comparable() => self.compare_versions(ctx),
            "retry" => self.list_versions(ctx),
            "script" => {
                let script = &panel.chosen().script;
                return host::open_url(&format!(
                    "https://script.google.com/home/projects/{script}/edit"
                ));
            }
            "show" => {
                let path = text("file");
                let file = panel.files.iter().flatten().find(|f| f.path == path);
                if let Some(f) = file {
                    let diff = FileDiff {
                        left: f.from_text.clone(),
                        right: f.to_text.clone(),
                        left_label: Some(label(&panel.from)),
                        right_label: Some(label(&panel.to)),
                        title: Some(format!("{}: {path}", panel.chosen().name)),
                    };
                    return host::open_file_diff(&diff, Some(&path));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_come_with_the_version_that_runs() {
        let manifest = r#"{ "dependencies": { "libraries": [
            { "userSymbol": "MASTER", "libraryId": "abc-_1", "version": "38", "developmentMode": true },
            { "userSymbol": "OLD", "libraryId": "def", "version": 7 },
            { "userSymbol": "BAD", "libraryId": "../x", "version": "1" }, { "userSymbol": "NONE" }] } }"#;
        let found = libraries(manifest).unwrap();
        let used: Vec<_> = found
            .iter()
            .map(|s| (&*s.name, s.used.as_deref()))
            .collect();
        assert_eq!(used, [("MASTER", Some("latest")), ("OLD", Some("7"))]);
        assert_eq!(libraries("{}"), Some(vec![]));
        assert_eq!(libraries("{"), None);
    }

    #[test]
    fn the_first_comparison_answers_the_likely_question() {
        let pair = |versions: &[&str], used| {
            let versions: Vec<String> = versions.iter().map(|v| v.to_string()).collect();
            default_pair(&versions, used)
        };
        let all = ["latest", "60", "59", "47"];
        let some = |from: &str, to: &str| Some((from.to_owned(), to.to_owned()));
        assert_eq!(pair(&all, Some("47")), some("47", "60"), "an update");
        assert_eq!(pair(&all, Some("60")), some("59", "60"), "the last update");
        assert_eq!(pair(&["latest", "1"], Some("1")), some("1", "latest"));
        assert_eq!(pair(&all, Some("latest")), some("60", "latest"));
        assert_eq!(pair(&all, None), some("60", "latest"), "not released yet");
        assert_eq!(pair(&["latest"], None), None);
    }
}

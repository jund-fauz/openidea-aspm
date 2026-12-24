//! The JSON payloads of the ASPM Windows app (`state_payload`, `diff_payload`, ... in its `app.rs`).

use serde::{Deserialize, Deserializer, Serialize};
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// `null` and a missing field both mean the default, as in the JetBrains plugin.
fn lenient<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ProjectItem {
    pub id: String,
    pub path: String,
    #[serde(deserialize_with = "lenient")]
    pub version: String,
    pub archived: bool,
    pub archived_at: Option<i64>,
    pub pinned: bool,
    pub last_touched: Option<i64>,
}

impl ProjectItem {
    pub fn name(&self) -> String {
        let base = name_from_path(&self.path);
        match self.version.as_str() {
            "" | "latest" => base,
            v => format!("{base} (v{v})"),
        }
    }

    pub fn is_at(&self, path: &str) -> bool {
        normalize(&self.path) == normalize(path)
    }

    /// `path` relative to this project, with `/`, when it lies inside.
    pub fn relative(&self, path: &str) -> Option<String> {
        let root = normalize(&self.path);
        let inside = !root.is_empty() && normalize(path).starts_with(&format!("{root}/"));
        // Lowercasing may change byte lengths, so count path segments instead of slicing bytes.
        let skip = root.split('/').count();
        inside.then(|| {
            slashes(path)
                .split('/')
                .skip(skip)
                .collect::<Vec<_>>()
                .join("/")
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub preserved: Vec<String>,
    pub auto_archive_enabled: bool,
    pub auto_archive_days: u32,
    pub auto_delete_archived_enabled: bool,
    pub auto_delete_archived_days: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            preserved: Vec::new(),
            auto_archive_enabled: true,
            auto_archive_days: 14,
            auto_delete_archived_enabled: true,
            auto_delete_archived_days: 30,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct State {
    #[serde(deserialize_with = "lenient")]
    pub projects: Vec<ProjectItem>,
    #[serde(deserialize_with = "lenient")]
    pub settings: Settings,
    /// Paths of the projects ASPM is working on.
    #[serde(deserialize_with = "lenient")]
    pub cloning: Vec<String>,
    /// Script ids with a function running in Chrome, and those already asked to stop.
    #[serde(deserialize_with = "lenient")]
    pub running: Vec<String>,
    #[serde(deserialize_with = "lenient")]
    pub stopping: Vec<String>,
    pub chrome_count: u32,
    #[serde(deserialize_with = "lenient")]
    pub bridge_status: String,
    #[serde(deserialize_with = "lenient")]
    pub default_preserved: Vec<String>,
    pub default_auto_archive_days: u32,
    pub default_archive_delete_days: u32,
    /// Version handshake (absent before ASPM 2.8.0); see `compat`.
    pub app_version: Option<String>,
    pub app_public_version: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub features: Vec<String>,
    pub min_openidea_plugin_version: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            projects: Vec::new(),
            settings: Settings::default(),
            cloning: Vec::new(),
            running: Vec::new(),
            stopping: Vec::new(),
            chrome_count: 0,
            bridge_status: String::new(),
            default_preserved: Vec::new(),
            default_auto_archive_days: 14,
            default_archive_delete_days: 30,
            app_version: None,
            app_public_version: None,
            features: Vec::new(),
            min_openidea_plugin_version: None,
        }
    }
}

impl State {
    /// The project in the folder `path`. ASPM may list a folder twice, with an old script id and a
    /// new one: the entry that isn't archived counts, then the first.
    pub fn at(&self, path: &str) -> Option<&ProjectItem> {
        self.projects
            .iter()
            .filter(|p| p.is_at(path))
            .min_by_key(|p| p.archived)
    }

    /// The project whose folder holds `file`: the deepest one, chosen as in [`State::at`].
    pub fn containing(&self, file: &str) -> Option<&ProjectItem> {
        self.projects
            .iter()
            .filter(|p| p.relative(file).is_some())
            .min_by_key(|p| (Reverse(normalize(&p.path).len()), p.archived))
    }

    pub fn is_busy(&self, p: &ProjectItem) -> bool {
        self.cloning.iter().any(|path| p.is_at(path))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PushPrompt {
    pub name: String,
    pub kind: String,
    pub title: String,
    pub question: String,
    pub url: Option<String>,
    /// Both sides of `appsscript.json` when the question is about it (ASPM 2.14.0).
    pub manifest: Option<DiffFile>,
    pub project_path: String,
}

/// A Pull / Push question with two answers besides Cancel.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncPrompt {
    pub name: String,
    pub title: String,
    pub question: String,
    pub primary: String,
    pub secondary: String,
    #[serde(deserialize_with = "lenient")]
    pub files: Vec<String>,
    /// Both sides of `appsscript.json` when the question is about it (ASPM 2.14.0).
    pub manifest: Option<DiffFile>,
    pub project_path: String,
}

/// A file that differs between the local folder and Google. A missing side has no text.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DiffFile {
    pub path: String,
    pub summary: String,
    /// What changed since the last sync; `None` when that side didn't.
    pub local: Option<String>,
    pub remote: Option<String>,
    pub local_text: Option<String>,
    pub remote_text: Option<String>,
}

/// The three sides of a file still in conflict.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct MergeFile {
    pub path: String,
    pub base: String,
    pub local: String,
    pub theirs: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MergeInfo {
    pub theirs_label: String,
    pub files: Vec<MergeFile>,
}

impl MergeInfo {
    pub fn theirs(&self) -> &'static str {
        if self.theirs_label == "STASH" {
            "Stash"
        } else {
            "Google"
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Diff {
    pub has_base: bool,
    pub stash_count: u32,
    pub stash_label: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub files: Vec<DiffFile>,
    pub merge: Option<MergeInfo>,
}

impl Diff {
    pub fn conflicts(&self) -> &[MergeFile] {
        self.merge.as_ref().map_or(&[], |m| &m.files)
    }

    pub fn conflict(&self, path: &str) -> Option<&MergeFile> {
        self.conflicts().iter().find(|f| f.path == path)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClaspIgnore {
    /// False while `entries` are clasp's defaults.
    pub exists: bool,
    pub entries: Vec<String>,
    pub defaults: Vec<String>,
    pub kept_on_clone: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Fetched {
    pub script_id: String,
    pub title: String,
    #[serde(deserialize_with = "lenient")]
    pub versions: Vec<String>,
    #[serde(deserialize_with = "lenient")]
    pub descriptions: BTreeMap<String, String>,
    #[serde(deserialize_with = "lenient")]
    pub suggested_path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ScriptMatch {
    pub id: String,
    pub name: String,
}

pub fn slashes(path: &str) -> String {
    path.trim()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_owned()
}

/// Paths compare without case, separator or trailing separator, as ASPM compares them.
pub fn normalize(path: &str) -> String {
    slashes(path).to_lowercase()
}

/// ASPM's display name: the folder name with `-` and `_` as spaces, each word capitalised.
pub fn name_from_path(path: &str) -> String {
    let path = slashes(path);
    let folder = path.rsplit('/').next().unwrap_or_default();
    if folder.is_empty() {
        return "(unnamed)".into();
    }
    let mut out = String::new();
    let mut in_word = false;
    for c in folder.chars() {
        let c = if matches!(c, '-' | '_') { ' ' } else { c };
        if !c.is_alphabetic() {
            out.push(c);
        } else if in_word {
            out.extend(c.to_lowercase());
        } else {
            out.extend(c.to_uppercase());
        }
        in_word = c.is_alphabetic();
    }
    out
}

pub fn age(then: i64, now: i64) -> String {
    match (now - then).max(0) / 86_400 {
        0 => "<1d ago".into(),
        days => format!("{days}d ago"),
    }
}

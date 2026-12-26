//! The dialogs of the WebStorm plugin. One page (`web/dialog.html`) draws them all from what
//! [`Main::content`] says, and sends back what was entered.

use crate::merge::{self, Block};
use crate::model::{
    ClaspIgnore, Diff, DiffFile, Fetched, MergeFile, MergeInfo, ProjectItem, ScriptMatch, Settings,
    name_from_path, normalize, slashes,
};
use crate::versions::VersionsPanel;
use crate::{FormReply, Main, STORE_URL, Then, compat, fail, post, root_of, save_all};
use openidea_plugin::views::ViewEvent;
use openidea_plugin::{Error, FileDiff, Invocation, host};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The dialogs a question of ASPM opens in: a small one, and one with room for `appsscript.json`.
const QUESTIONS: [&str; 2] = ["question", "manifest"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Push,
    Sync,
}

#[derive(Clone)]
pub enum Dialog {
    Run {
        project: ProjectItem,
        /// Name and file.
        functions: Vec<(String, String)>,
    },
    Project(ProjectForm),
    Pick(Vec<ScriptMatch>),
    ClaspIgnore {
        project: ProjectItem,
        data: ClaspIgnore,
    },
    Settings,
    Diff(DiffPanel),
    Versions(VersionsPanel),
    Merge {
        project: ProjectItem,
        file: MergeFile,
        theirs: &'static str,
    },
    Question(Ask),
    Launcher,
}

#[derive(Clone, Default)]
pub struct ProjectForm {
    pub editing: Option<ProjectItem>,
    input: String,
    busy: bool,
    fetched: Option<Fetched>,
    path: String,
    /// The saved folder stays until another script is chosen.
    keep_path: bool,
}

/// The comparison of a project.
#[derive(Clone)]
pub struct DiffPanel {
    pub project: ProjectItem,
    pub diff: Option<Diff>,
    pub status: String,
    pub error: bool,
    pub busy: bool,
    /// Busy with a comparison, so the files of the last one are not shown.
    comparing: bool,
    /// Open the merge dialog once the next comparison finds conflicts.
    pub resolve: bool,
}

impl DiffPanel {
    fn new(project: ProjectItem) -> Self {
        Self {
            project,
            diff: None,
            status: String::new(),
            error: false,
            busy: false,
            comparing: false,
            resolve: false,
        }
    }

    pub fn say(&mut self, status: &str, error: bool) {
        self.status = status.into();
        self.error = error;
    }
}

struct Open {
    /// Tells an answer for this dialog from one for an earlier dialog.
    id: u64,
    dialog: Dialog,
}

/// The dialogs of one window.
#[derive(Default)]
pub struct Panel {
    open: BTreeMap<String, Open>,
    /// Pages told to close, and the id of the dialog they showed.
    closing: BTreeMap<String, u64>,
    /// The compared files changed.
    pub outdated: bool,
}

impl Panel {
    pub fn diff(&mut self) -> Option<&mut DiffPanel> {
        match &mut self.open.get_mut("diff")?.dialog {
            Dialog::Diff(panel) => Some(panel),
            _ => None,
        }
    }

    pub fn versions(&mut self) -> Option<&mut VersionsPanel> {
        match &mut self.open.get_mut("versions")?.dialog {
            Dialog::Versions(panel) => Some(panel),
            _ => None,
        }
    }

    fn form(&mut self, view: &str, id: u64) -> Option<&mut ProjectForm> {
        match self.open.get_mut(view).filter(|o| o.id == id) {
            Some(Open {
                dialog: Dialog::Project(form),
                ..
            }) => Some(form),
            _ => None,
        }
    }
}

fn button(id: &str, label: &str) -> Value {
    json!({ "id": id, "label": label })
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .map(str::to_owned)
        .collect()
}

fn ask(title: &str, body: &str) -> Result<(), Error> {
    if host::confirm(title, body)? {
        Ok(())
    } else {
        Err(Error::Cancelled)
    }
}

/// Opens a changed file in the IDE's diff viewer.
fn show_file(f: &DiffFile) -> Result<(), Error> {
    let title = if f.summary.trim().is_empty() {
        f.path.clone()
    } else {
        format!("{}  ({})", f.path, f.summary)
    };
    let diff = FileDiff {
        left: f.remote_text.clone(),
        right: f.local_text.clone(),
        left_label: Some("Google (remote)".into()),
        right_label: Some("Local".into()),
        title: Some(title),
    };
    host::open_file_diff(&diff, Some(&f.path))
}

/// The labels of a push question's two answers.
fn push_answers(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "manifest_overwrite" => ("Push & Overwrite", "Skip Push"),
        "login" => ("Login", "Cancel"),
        "enable_api" => ("Retry Push", "Cancel"),
        _ => ("Yes", "Cancel"),
    }
}

/// Replaces `file` (relative) of the project at `root`, which lies in the window's project. The text
/// comes from a page and gets the line ends the file has.
fn write(ctx: &Invocation, root: &str, file: &str, text: &str) -> Result<(), Error> {
    save_all()?;
    let project = ctx.project().ok_or("Open a project window first.")?;
    let path = format!("{}/{file}", slashes(root));
    let windows = project
        .read_file(&path)
        .is_ok_and(|old| old.contains("\r\n"));
    if windows {
        project.write_file(&path, &text.replace('\n', "\r\n"))
    } else {
        project.write_file(&path, text)
    }
}

/// Whether `path` lies in the project of this window, where files can be written.
fn is_inside(ctx: &Invocation, path: &str) -> bool {
    let root = normalize(&root_of(ctx));
    let path = normalize(path);
    !root.is_empty() && (path == root || path.starts_with(&format!("{root}/")))
}

fn window_of(name: &str) -> bool {
    host::projects()
        .unwrap_or_default()
        .iter()
        .any(|p| p.root().is_ok_and(|r| name_from_path(&r) == name))
}

impl Main {
    // ---- Opening and closing ----

    pub fn panel(&mut self, ctx: &Invocation) -> &mut Panel {
        self.panels.entry(root_of(ctx)).or_default()
    }

    /// Opens a dialog, or replaces what it shows. Returns its id.
    pub fn open(&mut self, ctx: &Invocation, view: &str, dialog: Dialog) -> Result<u64, Error> {
        let id = self.new_id();
        let panel = self.panel(ctx);
        let shown = panel.open.insert(view.into(), Open { id, dialog });
        if panel.closing.contains_key(view) {
            // It opens again once its page has closed, see `closed`
            return Ok(id);
        }
        if shown.is_some() {
            post(view, &json!({ "op": "changed" }));
        }
        host::reveal_view(view).inspect_err(|_| {
            self.panel(ctx).open.remove(view);
        })?;
        Ok(id)
    }

    pub fn close(&mut self, ctx: &Invocation, view: &str) {
        let panel = self.panel(ctx);
        if let Some(open) = panel.open.get(view)
            && !panel.closing.contains_key(view)
        {
            panel.closing.insert(view.into(), open.id);
            post(view, &json!({ "op": "close" }));
        }
    }

    fn closed(&mut self, ctx: &Invocation, view: &str) {
        let panel = self.panel(ctx);
        let told = panel.closing.remove(view);
        let Some(open) = panel.open.get(view) else {
            return;
        };
        if told.is_some_and(|id| id != open.id) {
            let _ = host::reveal_view(view);
            return;
        }
        let open = panel.open.remove(view);
        if told.is_none()
            && let Some(Open {
                dialog: Dialog::Question(ask),
                ..
            }) = open
            && let Err(e) = self.answer_question(ctx, ask, "cancel", None)
        {
            fail("ASPM", &e.to_string());
        }
    }

    pub fn redraw(&mut self, ctx: &Invocation, view: &str) {
        if self.panel(ctx).open.contains_key(view) {
            post(view, &json!({ "op": "changed" }));
        }
    }

    /// Brings the dialogs of this window up to date with what ASPM said.
    pub fn update_dialogs(&mut self, ctx: &Invocation) {
        if ctx.project().is_none() {
            return;
        }
        let name = name_from_path(&root_of(ctx));
        if let Some(i) = self.conflicts.iter().position(|n| *n == name) {
            self.conflicts.remove(i);
            let state = self.state.as_ref();
            if let Some(p) = state.and_then(|s| s.at(&root_of(ctx))).cloned()
                && let Err(e) = self.open_diff(ctx, p, true)
            {
                fail("Merge", &e.to_string());
            }
        } else if std::mem::take(&mut self.panel(ctx).outdated) {
            self.compare(ctx);
        }
        self.offer_question(ctx);
        self.redraw(ctx, "diff");
    }

    // ---- What the page shows ----

    fn content(&self, ctx: &Invocation, dialog: &Dialog) -> Option<Value> {
        Some(match dialog {
            Dialog::Run { project, functions } => json!({
                "kind": "run", "title": format!("Run Function — {}", project.name()),
                "functions": functions,
            }),
            Dialog::Project(form) => self.project_content(form),
            Dialog::Pick(matches) => json!({
                "kind": "pick",
                "matches": matches.iter().map(|m| json!({ "id": m.id, "name": m.name })).collect::<Vec<_>>(),
            }),
            Dialog::ClaspIgnore { project, data } => json!({
                "kind": "claspignore", "title": format!(".claspignore — {}", project.name()),
                "exists": data.exists, "entries": data.entries, "defaults": data.defaults,
                "keep": data.kept_on_clone,
            }),
            Dialog::Settings => {
                let state = self.state.as_ref()?;
                let defaults = Settings {
                    preserved: if state.default_preserved.is_empty() {
                        [
                            ".idea",
                            ".gitignore",
                            "global.d.ts",
                            "index.d.ts",
                            "tsconfig.json",
                        ]
                        .map(String::from)
                        .into()
                    } else {
                        state.default_preserved.clone()
                    },
                    auto_archive_days: state.default_auto_archive_days,
                    auto_delete_archived_days: state.default_archive_delete_days,
                    ..Settings::default()
                };
                json!({ "kind": "settings", "settings": state.settings, "defaults": defaults })
            }
            Dialog::Diff(panel) => self.diff_content(panel),
            Dialog::Versions(panel) => panel.content(),
            Dialog::Merge { file, theirs, .. } => {
                let [left, base, right] =
                    [&file.local, &file.base, &file.theirs].map(|t| merge::unix(t));
                json!({
                    "kind": "merge", "title": format!("Merge {}", file.path),
                    "left": "Local (yours)", "middle": "Result",
                    "right": if *theirs == "Google" { "Google (remote)" } else { theirs },
                    "blocks": merge::three_way(&left, &base, &right),
                })
            }
            Dialog::Question(ask) => self.question_content(ctx, *ask)?,
            Dialog::Launcher => json!({
                "kind": "question",
                "question": "Could not find the ASPM Windows app (MSIX or aspm.exe).\nInstall it from the Microsoft Store, or locate aspm.exe if you already have it.",
                "buttons": [button("store", "Get from Microsoft Store"), button("locate", "Locate aspm.exe...")],
                "cancel": "Cancel",
            }),
        })
    }

    fn project_content(&self, form: &ProjectForm) -> Value {
        let mut content = json!({ "kind": "project", "input": form.input, "busy": form.busy });
        if let Some(f) = &form.fetched {
            let version = form.editing.as_ref().map(|p| &p.version);
            content["details"] = json!({
                "title": f.title, "versions": f.versions, "descriptions": f.descriptions, "path": form.path,
                "version": version.filter(|v| f.versions.contains(v)).map_or("latest", |v| v),
            });
        }
        content
    }

    fn diff_content(&self, panel: &DiffPanel) -> Value {
        let d = panel.diff.as_ref();
        let ready = self.state.is_some() && !panel.busy;
        let based = ready && d.is_some_and(|d| d.has_base);
        let any = |changed: fn(&DiffFile) -> bool| d.is_some_and(|d| d.files.iter().any(changed));
        let stashes = d.map_or(0, |d| d.stash_count);
        let merging = d
            .and_then(|d| d.merge.as_ref())
            .filter(|m| !m.files.is_empty());
        json!({
            "kind": "diff", "title": format!("Diff - {}", panel.project.name()),
            "status": panel.status, "error": panel.error,
            "empty": if panel.busy {
                "Loading..."
            } else if d.is_none() {
                "Differences not loaded"
            } else {
                "No differences"
            },
            "files": d.iter().filter(|_| !(panel.busy && panel.comparing)).flat_map(|d| &d.files)
                .map(|f| json!({ "path": f.path, "summary": f.summary }))
                .collect::<Vec<_>>(),
            "merge": merging.map(|m| json!({
                "files": m.files.iter().map(|f| &f.path).collect::<Vec<_>>(), "theirs": m.theirs(),
            })),
            "ready": ready,
            "merge_on": based && any(|f| f.remote.is_some()),
            "local_on": based && any(|f| f.local.is_some()),
            "stashes": stashes,
            "stash": d.and_then(|d| d.stash_label.as_ref()),
        })
    }

    fn question_content(&self, ctx: &Invocation, ask: Ask) -> Option<Value> {
        let blocks = |m: &DiffFile| -> Vec<Block> {
            let [left, right] =
                [&m.remote_text, &m.local_text].map(|t| merge::unix(t.as_deref().unwrap_or("")));
            merge::two_way(&left, &right)
        };
        let diff = |m: &DiffFile, editable: bool| {
            json!({
                "left": "Google (remote)", "right": "Local", "file": m.path, "editable": editable,
                "blocks": blocks(m),
            })
        };
        let title = |title: &str, other: &str| {
            if title.trim().is_empty() {
                other.to_owned()
            } else {
                title.to_owned()
            }
        };
        if ask == Ask::Sync {
            let p = self.sync.as_ref()?;
            return Some(json!({
                "kind": "question", "title": title(&p.title, "ASPM"), "name": p.name, "question": p.question,
                "files": p.files,
                "buttons": [button("primary", &p.primary), button("secondary", &p.secondary)],
                "cancel": "Cancel",
                "diff": p.manifest.as_ref().map(|m| diff(m, false)),
            }));
        }
        let p = self.push.as_ref()?;
        let (yes, no) = push_answers(&p.kind);
        let mut buttons = vec![button("yes", yes)];
        let mut hint = None;
        let mut shown = None;
        if let Some(m) = &p.manifest {
            buttons.push(button("use_remote", "Use Google's & Push"));
            let editable = is_inside(ctx, &p.project_path);
            if editable {
                hint = Some(
                    "The local side is editable: Push & Overwrite sends it as you leave it here."
                        .to_owned(),
                );
            }
            shown = Some(diff(m, editable));
        } else if p.kind == "manifest_overwrite" {
            hint = self
                .state
                .as_ref()
                .and_then(|s| compat::missing(s, compat::MANIFEST_DIFF, "Showing what differs"));
        }
        let url = p.url.as_ref().filter(|u| !u.trim().is_empty());
        Some(json!({
            "kind": "question", "title": title(&p.title, "ASPM Push Prompt"), "name": p.name,
            "question": p.question, "hint": hint, "buttons": buttons, "cancel": no, "diff": shown,
            "link": url.map(|u| button("url", &format!("Open Apps Script Settings ({u})"))),
        }))
    }

    // ---- What the page sends ----

    pub fn handle_dialog(
        &mut self,
        view: &str,
        event: ViewEvent,
        ctx: &Invocation,
    ) -> Result<(), Error> {
        if event.closed() {
            self.closed(ctx, view);
            self.offer_question(ctx);
            return Ok(());
        }
        let ViewEvent::Message(text) = event else {
            return Ok(());
        };
        let message: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let open = self.panel(ctx).open.get(view);
        let open = open.map(|o| (o.id, o.dialog.clone()));
        if message["op"] == "get" {
            let content = open.and_then(|(_, d)| self.content(ctx, &d));
            // Nothing to show after the plugin was reloaded
            let answer = content.map_or(
                json!({ "op": "close" }),
                |c| json!({ "op": "show", "dialog": c }),
            );
            post(view, &answer);
            return Ok(());
        }
        let Some((id, dialog)) = open else {
            return Ok(());
        };
        if let Err(e) = self.act(ctx, view, id, dialog, &message) {
            if e != Error::Cancelled {
                fail("Error", &e.to_string());
            }
            post(view, &json!({ "op": "idle" }));
        }
        Ok(())
    }

    fn act(
        &mut self,
        ctx: &Invocation,
        view: &str,
        id: u64,
        dialog: Dialog,
        message: &Value,
    ) -> Result<(), Error> {
        let action = message["id"].as_str().unwrap_or_default();
        let text = |key: &str| message[key].as_str().unwrap_or_default().trim().to_owned();
        let on = |key: &str| message[key] == true;
        match dialog {
            Dialog::Run { project, functions } => {
                let name = text("name");
                let valid = name.chars().enumerate().all(|(i, c)| {
                    matches!(c, '_' | '$')
                        || c.is_ascii_alphabetic()
                        || (i > 0 && c.is_ascii_digit())
                });
                if name.is_empty() || !valid {
                    return Err("Enter a valid function name.".into());
                }
                let file = functions.iter().find(|(n, _)| *n == name);
                let file = file.map_or("", |(_, f)| f.as_str());
                self.run(ctx, &project, &name, file, on("push"), on("reload"))?;
                self.close(ctx, view);
                Ok(())
            }
            Dialog::Project(form) => match action {
                "fetch" => {
                    let input = text("input");
                    if input.is_empty() {
                        return Err("Please enter a Script ID, editor URL or title first.".into());
                    }
                    self.fetch(ctx, view, id, &input)
                }
                "suggest" => {
                    let message = json!({ "cmd": "suggest_path", "title": text("title"), "version": text("version") });
                    self.form_call(ctx, view, id, FormReply::Path, message)
                }
                _ => {
                    let (script, path) = (text("input"), text("path"));
                    if script.is_empty() || path.is_empty() {
                        return Err("All fields are required.".into());
                    }
                    let message = match form.editing {
                        Some(old) => json!({
                            "cmd": "edit_project", "oldId": old.id, "oldPath": old.path,
                            "id": script, "path": path, "version": text("version"),
                        }),
                        None => json!({
                            "cmd": "add_project", "id": script, "path": path,
                            "version": text("version"), "title": text("title"),
                        }),
                    };
                    self.form_call(ctx, view, id, FormReply::Saved("Save Project"), message)
                }
            },
            Dialog::Pick(matches) => {
                let chosen = matches.into_iter().find(|m| m.id == text("script"));
                self.close(ctx, view);
                let asking = ["add-project", "edit-project"].into_iter().find_map(|v| {
                    let open = self.panel(ctx).open.get(v)?;
                    Some((v, open.id))
                });
                match (asking, chosen) {
                    (Some((view, id)), Some(chosen)) => self.use_script(ctx, view, id, &chosen),
                    _ => Ok(()),
                }
            }
            Dialog::ClaspIgnore { project, .. } => {
                let message = json!({
                    "cmd": "save_claspignore", "id": project.id, "path": project.path,
                    "entries": strings(&message["entries"]), "keepOnClone": on("keep"),
                });
                self.form_call(
                    ctx,
                    view,
                    id,
                    FormReply::Saved(".claspignore Error"),
                    message,
                )
            }
            Dialog::Settings => {
                let saved = self.connected(ctx)?.settings.clone();
                let days = |on: bool, key: &str, saved: u32, what: &str| match text(key).parse() {
                    Ok(days) if days >= 1 => Ok(days),
                    // Not used while its box is off
                    _ if !on => Ok(saved.max(1)),
                    _ => Err(Error::from(format!(
                        "{what} duration must be a whole number of at least 1 day."
                    ))),
                };
                let (archive, delete) = (on("archive"), on("delete"));
                let settings = Settings {
                    preserved: strings(&message["preserved"]),
                    auto_archive_enabled: archive,
                    auto_archive_days: days(
                        archive,
                        "archive_days",
                        saved.auto_archive_days,
                        "Auto-archive",
                    )?,
                    auto_delete_archived_enabled: delete,
                    auto_delete_archived_days: days(
                        delete,
                        "delete_days",
                        saved.auto_delete_archived_days,
                        "Auto-delete archive",
                    )?,
                };
                let message = json!({ "cmd": "save_settings", "settings": settings });
                self.form_call(ctx, view, id, FormReply::Saved("Settings Error"), message)
            }
            Dialog::Diff(panel) => self.act_on_diff(ctx, panel, action, &text("file")),
            Dialog::Versions(_) => self.act_on_versions(ctx, action, message),
            Dialog::Merge { project, file, .. } => {
                // Not trimmed: it is the whole file
                let result = message["text"].as_str().ok_or("The page sent no result.")?;
                write(ctx, &project.path, &file.path, result)?;
                self.close(ctx, view);
                self.compare(ctx);
                Ok(())
            }
            Dialog::Question(ask) => {
                if action == "url" {
                    let url = self.push.as_ref().and_then(|p| p.url.clone());
                    return host::open_url(&url.unwrap_or_default());
                }
                self.answer_question(ctx, ask, action, message["text"].as_str())?;
                self.close(ctx, view);
                Ok(())
            }
            Dialog::Launcher => {
                self.close(ctx, view);
                match action {
                    "store" => host::open_url(STORE_URL),
                    _ if self.choose_exe()? => self.launch(ctx),
                    _ => Ok(()),
                }
            }
        }
    }

    // ---- Questions ASPM asks ----

    fn waits(&self, ask: Ask) -> bool {
        match ask {
            Ask::Push => self.push.is_some(),
            Ask::Sync => self.sync.is_some(),
        }
    }

    /// Opens a new question in the window of its project, else in this one, and closes the dialog of
    /// a question answered elsewhere.
    fn offer_question(&mut self, ctx: &Invocation) {
        let open = |view: &&str| match self.panels.get(&root_of(ctx))?.open.get(*view)?.dialog {
            Dialog::Question(ask) => Some(ask),
            _ => None,
        };
        let answered: Vec<_> = QUESTIONS
            .into_iter()
            .filter(|view| open(view).is_some_and(|ask| !self.waits(ask)))
            .collect();
        for view in answered {
            self.close(ctx, view);
        }
        let (ask, name) = match (&self.sync, &self.push) {
            (Some(p), _) if !self.asked_sync => (Ask::Sync, &p.name),
            (_, Some(p)) if !self.asked_push => (Ask::Push, &p.name),
            _ => return,
        };
        let here =
            ctx.project().is_some() && (name_from_path(&root_of(ctx)) == *name || !window_of(name));
        if here && let Err(e) = self.open_question(ctx, ask) {
            fail("ASPM", &e.to_string());
        }
    }

    pub fn open_question(&mut self, ctx: &Invocation, ask: Ask) -> Result<(), Error> {
        let (manifest, name) = match ask {
            Ask::Push => {
                self.asked_push = true;
                let p = self.push.as_ref();
                p.map(|p| (p.manifest.is_some(), None))
            }
            Ask::Sync => {
                self.asked_sync = true;
                let p = self.sync.as_ref();
                p.map(|p| {
                    (
                        p.manifest.is_some(),
                        Some((p.name.clone(), p.title.clone())),
                    )
                })
            }
        }
        .ok_or("ASPM no longer waits for an answer.")?;
        // The pull or push may have been started in the Diff dialog
        if let Some((name, title)) = name
            && let Some(diff) = self.panel(ctx).diff()
            && name_from_path(&diff.project.path) == name
        {
            diff.busy = false;
            diff.say(&format!("Waiting for your answer: {title}"), false);
            self.redraw(ctx, "diff");
        }
        self.close(ctx, QUESTIONS[usize::from(!manifest)]);
        self.open(ctx, QUESTIONS[usize::from(manifest)], Dialog::Question(ask))?;
        Ok(())
    }

    /// `answer` is the id of a button, or `cancel`. `text` is the edited `appsscript.json`.
    fn answer_question(
        &mut self,
        ctx: &Invocation,
        ask: Ask,
        answer: &str,
        text: Option<&str>,
    ) -> Result<(), Error> {
        if ask == Ask::Sync {
            if self.sync.is_none() {
                return Ok(());
            }
            let message = json!({ "cmd": "sync_prompt_answer", "answer": answer });
            self.call(ctx, message, Then::Report("Sync Error"))?;
            self.sync = None;
        } else {
            let Some(p) = &self.push else { return Ok(()) };
            if let Some(m) = p.manifest.as_ref().filter(|_| answer != "cancel") {
                // clasp reads the file from disk, or ASPM is about to replace it
                save_all()?;
                let before = merge::unix(m.local_text.as_deref().unwrap_or(""));
                if let Some(text) = text.filter(|t| answer == "yes" && *t != before) {
                    write(ctx, &p.project_path, &m.path, text)?;
                }
            }
            let mut message = json!({ "cmd": "push_prompt_answer", "answer": answer == "yes" });
            if answer == "use_remote" {
                message["choice"] = json!(answer);
            }
            self.call(ctx, message, Then::Report("Push Error"))?;
            self.push = None;
        }
        self.refresh_page();
        Ok(())
    }

    // ---- Add and edit a project ----

    pub fn open_project(
        &mut self,
        ctx: &Invocation,
        editing: Option<ProjectItem>,
    ) -> Result<(), Error> {
        let script = editing.as_ref().map(|p| p.id.clone());
        let view = if script.is_some() {
            "edit-project"
        } else {
            "add-project"
        };
        let form = ProjectForm {
            input: script.clone().unwrap_or_default(),
            path: editing.as_ref().map_or(String::new(), |p| p.path.clone()),
            keep_path: editing.is_some(),
            editing,
            ..Default::default()
        };
        let id = self.open(ctx, view, Dialog::Project(form))?;
        match script {
            Some(script) => self.fetch(ctx, view, id, &script),
            None => Ok(()),
        }
    }

    /// Sends a request of a dialog, which waits for the answer.
    fn form_call(
        &mut self,
        ctx: &Invocation,
        view: &str,
        id: u64,
        reply: FormReply,
        message: Value,
    ) -> Result<(), Error> {
        let view = view.to_owned();
        self.call(ctx, message, Then::Form { view, id, reply })
    }

    fn fetch(&mut self, ctx: &Invocation, view: &str, id: u64, input: &str) -> Result<(), Error> {
        let message = json!({ "cmd": "fetch_info", "input": input });
        self.form_call(ctx, view, id, FormReply::Fetch, message)?;
        if let Some(form) = self.panel(ctx).form(view, id) {
            form.input = input.into();
            form.busy = true;
        }
        Ok(())
    }

    pub fn form_answered(
        &mut self,
        ctx: &Invocation,
        view: &str,
        id: u64,
        reply: FormReply,
        answer: Result<Value, String>,
    ) {
        let open = self.panel(ctx).open.get(view).is_some_and(|o| o.id == id);
        if let Some(form) = self.panel(ctx).form(view, id)
            && reply == FormReply::Fetch
        {
            form.busy = false;
        }
        let failed = match (reply, answer) {
            (FormReply::Path, Err(_)) => return,
            (FormReply::Path, Ok(v)) => {
                if open {
                    post(view, &json!({ "op": "path", "path": v["path"] }));
                }
                return;
            }
            (FormReply::Saved(_), Ok(_)) => {
                if open {
                    self.close(ctx, view);
                }
                return;
            }
            // A failed save matters even after its dialog was closed
            (FormReply::Saved(title), Err(e)) => Some((title, e)),
            _ if !open => return,
            (FormReply::Fetch, Err(e)) => Some(("Fetch Error", e)),
            (FormReply::Fetch, Ok(v)) if v["type"] == "searched" => {
                match self.choose_script(ctx, view, id, &v) {
                    Ok(()) => None,
                    Err(Error::Cancelled) => Some(("", String::new())),
                    Err(e) => Some(("Not Found", e.to_string())),
                }
            }
            (FormReply::Fetch, Ok(v)) => {
                self.fetched(ctx, view, id, v);
                None
            }
        };
        if let Some((title, e)) = failed {
            if open {
                post(view, &json!({ "op": "idle" }));
            }
            if !e.is_empty() {
                fail(title, &e);
            }
        }
    }

    fn fetched(&mut self, ctx: &Invocation, view: &str, id: u64, answer: Value) {
        let mut fetched: Fetched = serde_json::from_value(answer).unwrap_or_default();
        if fetched.versions.is_empty() {
            fetched.versions.push("latest".into());
        }
        if let Some(form) = self.panel(ctx).form(view, id) {
            if !fetched.script_id.trim().is_empty() {
                form.input = fetched.script_id.clone();
            }
            if !std::mem::take(&mut form.keep_path) && !fetched.suggested_path.trim().is_empty() {
                form.path = fetched.suggested_path.clone();
            }
            form.fetched = Some(fetched);
            self.redraw(ctx, view);
        }
    }

    /// Scripts found by title.
    fn choose_script(
        &mut self,
        ctx: &Invocation,
        view: &str,
        id: u64,
        answer: &Value,
    ) -> Result<(), Error> {
        let mut matches: Vec<ScriptMatch> =
            serde_json::from_value(answer["matches"].clone()).unwrap_or_default();
        if matches.len() > 1 {
            post(view, &json!({ "op": "idle" }));
            return self.open(ctx, "pick", Dialog::Pick(matches)).map(|_| ());
        }
        let Some(found) = matches.pop() else {
            let query = self
                .panel(ctx)
                .form(view, id)
                .map_or(String::new(), |f| f.input.clone());
            return Err(format!(
                "No standalone Apps Script project titled \"{query}\" found in your Drive.\n\n\
                 Scripts attached to a Spreadsheet/Doc can't be searched by title. \
                 Open the script in the browser and paste its URL (or ID) here instead."
            )
            .into());
        };
        ask(
            "Confirm Project",
            &format!(
                "Is this the right project?\n\nTitle: {}\nID: {}",
                found.name, found.id
            ),
        )?;
        self.use_script(ctx, view, id, &found)
    }

    /// Adding takes a script found by title as it is, editing fetches its details.
    fn use_script(
        &mut self,
        ctx: &Invocation,
        view: &str,
        id: u64,
        script: &ScriptMatch,
    ) -> Result<(), Error> {
        let Some(form) = self.panel(ctx).form(view, id) else {
            return Ok(());
        };
        if form.editing.is_some() {
            form.keep_path = false;
            self.fetch(ctx, view, id, &script.id)?;
            self.redraw(ctx, view);
            return Ok(());
        }
        // ASPM picks the folder
        let message = json!({ "cmd": "add_project", "id": script.id, "path": "", "version": "latest", "title": script.name });
        self.form_call(ctx, view, id, FormReply::Saved("Add Project"), message)
    }

    // ---- Diff ----

    /// Opens the comparison. `resolve` goes on to the merge dialog when there are conflicts.
    pub fn open_diff(
        &mut self,
        ctx: &Invocation,
        p: ProjectItem,
        resolve: bool,
    ) -> Result<(), Error> {
        self.require(compat::DIFF, "Diff")?;
        match self.panel(ctx).diff() {
            Some(open) if open.project.is_at(&p.path) => open.resolve |= resolve,
            _ => {
                let mut panel = DiffPanel::new(p);
                panel.resolve = resolve;
                self.open(ctx, "diff", Dialog::Diff(panel))?;
            }
        }
        self.panel(ctx).outdated = false;
        self.compare(ctx);
        Ok(())
    }

    /// Asks for the comparison shown in this window again.
    pub fn compare(&mut self, ctx: &Invocation) {
        let root = root_of(ctx);
        let Some(panel) = self.panel(ctx).diff() else {
            return;
        };
        panel.busy = true;
        panel.comparing = true;
        panel.say("Reading local files and fetching from Google...", false);
        let project = panel.project.clone();
        // Only the newest answer counts
        self.calls
            .retain(|c| !matches!(&c.then, Then::Diff { root: r, .. } if *r == root));
        let path = project.path.clone();
        let sent = self.call_project(
            ctx,
            "diff",
            &project,
            Value::Null,
            Then::Diff { root, path },
        );
        if let (Err(e), Some(panel)) = (sent, self.panel(ctx).diff()) {
            panel.busy = false;
            panel.comparing = false;
            panel.say(&e.to_string(), true);
        }
        self.redraw(ctx, "diff");
    }

    pub fn compared(&mut self, ctx: &Invocation, path: &str, answer: Result<Value, String>) {
        let old_app = self
            .state
            .as_ref()
            .filter(|s| !compat::has(s, compat::MERGE_TOOL))
            .map(compat::min_app_text);
        let Some(panel) = self.panel(ctx).diff().filter(|p| p.project.is_at(path)) else {
            return;
        };
        panel.busy = false;
        panel.comparing = false;
        let resolve = std::mem::take(&mut panel.resolve);
        let mut conflict = None;
        match answer.and_then(|v| serde_json::from_value::<Diff>(v).map_err(|e| e.to_string())) {
            Ok(d) => {
                let mut status = if d.files.is_empty() {
                    "Local files match Google.".to_owned()
                } else {
                    format!(
                        "{} file(s) differ between local and Google. Double-click a file to see the diff.",
                        d.files.len()
                    )
                };
                if !d.has_base {
                    status.push_str(
                        " No sync base yet: Pull or Push once to enable Merge, Stash and Discard.",
                    );
                }
                if let Some(min) = old_app {
                    status.push_str(&format!(
                        " Update ASPM to {min} or newer for the 3-way merge tool and Abort Merge."
                    ));
                }
                panel.say(&status, false);
                if let (true, Some(m)) = (resolve, &d.merge) {
                    conflict = m.files.first().map(|f| (m.clone(), f.path.clone()));
                }
                panel.diff = Some(d);
            }
            Err(e) => {
                panel.diff = None;
                panel.say(&e, true);
            }
        }
        let project = panel.project.clone();
        self.redraw(ctx, "diff");
        if let Some((merge, file)) = conflict {
            self.open_merge(ctx, project, &merge, &file);
        }
    }

    /// Opens the merge dialog for `file`, or says in the Diff dialog why it can't.
    pub fn open_merge(
        &mut self,
        ctx: &Invocation,
        project: ProjectItem,
        merge: &MergeInfo,
        file: &str,
    ) {
        let opened = (|| {
            let f = merge.files.iter().find(|f| f.path == file).ok_or_else(|| {
                format!(
                    "ASPM has no unfinished merge for {file}, so there is nothing to compare. \
                     Edit the <<<<<<< / ======= / >>>>>>> blocks by hand."
                )
            })?;
            let window = ctx.project().ok_or("Open a project window first.")?;
            if !window.exists(&format!("{}/{file}", slashes(&project.path)))? {
                return Err(Error::from(format!(
                    "{file} is missing from the project folder. Refresh and try again."
                )));
            }
            let dialog = Dialog::Merge {
                project,
                file: f.clone(),
                theirs: merge.theirs(),
            };
            self.open(ctx, "merge", dialog)
        })();
        if let Err(e) = opened {
            self.sync_failed(ctx, "Merge Error", &e.to_string());
        }
    }

    /// An error of the comparison's project: in its dialog, or on its own.
    pub fn sync_failed(&mut self, ctx: &Invocation, title: &str, error: &str) {
        if let Some(panel) = self.panel(ctx).diff() {
            panel.busy = false;
            panel.resolve = false;
            panel.say(error, true);
            self.redraw(ctx, "diff");
        } else {
            fail(title, error);
        }
    }

    fn act_on_diff(
        &mut self,
        ctx: &Invocation,
        panel: DiffPanel,
        action: &str,
        file: &str,
    ) -> Result<(), Error> {
        let p = &panel.project;
        let (merge, stash) = panel
            .diff
            .as_ref()
            .map_or((None, None), |d| (d.merge.clone(), d.stash_label.clone()));
        let theirs = merge.as_ref().map_or("Google", |m| m.theirs());
        match action {
            "show" => {
                let files = panel.diff.iter().flat_map(|d| &d.files);
                files
                    .into_iter()
                    .find(|f| f.path == file)
                    .map_or(Ok(()), show_file)
            }
            "refresh" => {
                save_all()?;
                self.compare(ctx);
                Ok(())
            }
            "pull" | "push" => {
                self.command(action, ctx, Some(&format!("project:{}", p.path)))?;
                if let Some(panel) = self.panel(ctx).diff() {
                    if action == "pull" {
                        panel.busy = true;
                        panel.say("Pulling...", false);
                    } else {
                        panel.say(
                            "Pushing... see the ASPM log. The list refreshes when the push succeeds.",
                            false,
                        );
                    }
                }
                self.redraw(ctx, "diff");
                Ok(())
            }
            "merge" => self.sync_op(ctx, p, "merge", "Merge", None),
            "stash" => self.sync_op(ctx, p, "stash", "Stash", None),
            "stash_pop" => self.sync_op(ctx, p, "stash_pop", "Stash Pop", None),
            "stash_drop" => {
                let newest = stash.map_or(String::new(), |l| format!("\n{l}"));
                ask("Drop Stash", &format!("Delete the newest stash?{newest}"))?;
                self.sync_op(ctx, p, "stash_drop", "Drop Stash", None)
            }
            "discard" => {
                ask(
                    "Discard Local Changes",
                    "Restore every changed file to the last sync?\nLocal changes are lost (Stash keeps them instead).",
                )?;
                self.sync_op(ctx, p, "discard", "Discard", None)
            }
            "abort_merge" => self.abort_merge(ctx, p),
            "resolve" => {
                if let Some(merge) = &merge {
                    self.open_merge(ctx, p.clone(), merge, file);
                }
                Ok(())
            }
            "use_local" => self.take_side(ctx, p, file, None),
            "use_theirs" => self.take_side(ctx, p, file, Some(theirs)),
            _ => Ok(()),
        }
    }

    pub fn abort_merge(&mut self, ctx: &Invocation, p: &ProjectItem) -> Result<(), Error> {
        self.require(compat::MERGE_TOOL, "Abort Merge")?;
        ask(
            "Abort Merge",
            "Undo the merge? Every file it changed goes back to how it was before,\nincluding your conflict fixes so far.",
        )?;
        self.sync_op(ctx, p, "abort_merge", "Abort Merge", None)
    }

    /// Runs one of the sync operations (`merge`, `stash`, ...), on one file for the `use_` ones.
    /// ASPM only says that it started; `sync_changed` follows once it is done.
    fn sync_op(
        &mut self,
        ctx: &Invocation,
        p: &ProjectItem,
        op: &str,
        title: &'static str,
        file: Option<&str>,
    ) -> Result<(), Error> {
        save_all()?;
        let extra = file.map_or(Value::Null, |f| json!({ "file": f }));
        self.call_project(ctx, op, p, extra, Then::Sync(title))?;
        if let Some(panel) = self.panel(ctx).diff() {
            panel.busy = true;
            panel.resolve = matches!(op, "merge" | "stash_pop");
            panel.say(&format!("{title}..."), false);
        }
        self.redraw(ctx, "diff");
        Ok(())
    }

    /// Keeps one side of a conflicted file whole, after asking: the local one, or `theirs`.
    pub fn take_side(
        &mut self,
        ctx: &Invocation,
        p: &ProjectItem,
        file: &str,
        theirs: Option<&str>,
    ) -> Result<(), Error> {
        self.require(compat::MERGE_TOOL, "Use Local / Use Google")?;
        let side = theirs.unwrap_or("local");
        ask(
            &format!("Resolve {file}"),
            &format!(
                "Keep the {side} version of {file} whole?\nThe other side's changes to this file are dropped."
            ),
        )?;
        let op = if theirs.is_some() {
            "use_remote"
        } else {
            "use_local"
        };
        self.sync_op(ctx, p, op, "Resolve", Some(file))
    }
}

//! OpenIDEA client of the ASPM desktop app. All logic stays in the app; this shows its state and
//! sends its commands. See `link` for the transport.

mod compat;
mod editor;
mod link;
mod model;
mod script;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_link;
mod ui;

use link::Call;
use model::{Diff, DiffFile, ProjectItem, PushPrompt, State, SyncPrompt, name_from_path, slashes};
use openidea_plugin::host::{self, Project, WebSocket, storage};
use openidea_plugin::{
    Context, Error, Event, FileDialog, Invocation, NotificationAction, NotificationLevel, PickItem,
    Plugin, register_plugin,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use ui::Form;

const STORE_URL: &str = "https://apps.microsoft.com/detail/9P116KDPH87J";
/// The bytes of ASPM's log kept for the tool window.
const MAX_LOG: usize = 200_000;
/// The timer that connects again.
const RECONNECT: &str = "reconnect";
/// The storage key of the chosen ASPM executable.
const EXE: &str = "exe";

/// What to do with the answer to a command.
enum Then {
    /// Nothing but showing an error under this title.
    Report(&'static str),
    Pull(ProjectItem),
    PickFunction(ProjectItem),
    /// Show the comparison in the window at `root`.
    Diff {
        root: String,
        path: String,
    },
    /// Compare again in the window at `root`.
    Sync {
        root: String,
        title: &'static str,
    },
    /// For the form with this id in the window at `root`.
    Form {
        root: String,
        form: u64,
        kind: FormReply,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum FormReply {
    ClaspIgnore,
    Fetch,
    Path,
    Saved,
}

/// The comparison of a project shown in one window.
struct DiffPanel {
    project: ProjectItem,
    diff: Option<Diff>,
    error: Option<String>,
    busy: Option<String>,
    selected: Option<String>,
}

/// What one window shows besides ASPM's state.
#[derive(Default)]
struct Panel {
    diff: Option<DiffPanel>,
    form: Option<Form>,
}

#[derive(Default)]
pub struct Main {
    link: Option<WebSocket>,
    parts: link::Parts,
    /// Connected as the WebStorm plugin, see [`link::connect`].
    legacy: bool,
    /// Failed attempts to connect since the last success.
    failures: u32,
    state: Option<State>,
    push: Option<PushPrompt>,
    sync: Option<SyncPrompt>,
    /// Tells the buttons of an outdated notification from those of the current question.
    question: u32,
    log: String,
    calls: Vec<Call<Then>>,
    next_id: u64,
    /// By project root.
    panels: BTreeMap<String, Panel>,
    warned: bool,
}

fn fail(title: &str, text: &str) {
    let _ = host::message(NotificationLevel::Error, title, text);
}

fn root_of(ctx: &Invocation) -> String {
    ctx.project()
        .and_then(|p| p.root().ok())
        .map(|r| slashes(&r))
        .unwrap_or_default()
}

fn project_at(root: &str) -> Option<Project> {
    host::projects()
        .ok()?
        .into_iter()
        .find(|p| p.root().is_ok_and(|r| slashes(&r) == root))
}

/// Sends `message` to the tool window's page: in the invoking window, or in all of them during an
/// event without one.
fn post(message: &Value) {
    let _ = host::post_view_message("projects", &message.to_string());
}

/// The tool window's page asks for its content again.
fn refresh_projects() {
    post(&json!({ "op": "changed" }));
}

fn refresh_views() {
    refresh_projects();
    for view in ["diff", "form"] {
        host::refresh_view(view);
    }
}

/// ASPM reads the files from disk, so unsaved changes must land there first.
fn save_all() -> Result<(), Error> {
    if host::execute_command("file.save", None).is_ok() {
        return Ok(());
    }
    let dirty: Vec<String> = host::open_editors()?
        .into_iter()
        .filter(|e| e.dirty)
        .map(|e| e.path)
        .collect();
    if dirty.is_empty() {
        return Ok(());
    }
    Err(format!(
        "Save your files first; ASPM reads them from disk:\n{}\n\nAllow \"ide.commands\" for this plugin to save them automatically.",
        dirty.join("\n")
    )
    .into())
}

impl Main {
    // ---- Connection ----

    fn connect(&mut self) {
        if self.link.is_some() {
            return;
        }
        let project = host::projects().ok().and_then(|p| p.into_iter().next());
        // Every second retry: a refusal by an old ASPM looks the same as no ASPM at all
        self.legacy = self.failures > 0 && self.failures.is_multiple_of(2);
        match project.map(|p| link::connect(&p, self.legacy)) {
            Some(Ok(ws)) => {
                self.link = Some(ws);
                self.failures = 0;
                self.receive();
            }
            _ => self.retry_later(),
        }
    }

    fn retry_later(&mut self) {
        let _ = host::schedule(RECONNECT, 2_000 << self.failures.min(4));
        self.failures += 1;
    }

    fn receive(&mut self) {
        while let Some(link) = &self.link {
            let Ok(batch) = link.drain(32) else {
                return self.disconnected();
            };
            let empty = batch.messages.is_empty();
            for frame in batch.messages {
                if let Some(message) = self.parts.add(frame) {
                    self.on_message(message);
                }
            }
            if batch.closed {
                return self.disconnected();
            }
            if empty {
                return;
            }
        }
    }

    fn disconnected(&mut self) {
        self.link = None;
        self.parts = link::Parts::default();
        for call in &mut self.calls {
            let lost = || Err("The connection to ASPM was lost.".into());
            call.answer.get_or_insert_with(lost);
        }
        self.state = None;
        self.push = None;
        self.sync = None;
        refresh_views();
        self.retry_later();
    }

    fn on_message(&mut self, message: Value) {
        let text = |key: &str| message[key].as_str().unwrap_or_default().to_owned();
        let id = text("reqId");
        if let Some(call) = self.calls.iter_mut().find(|c| c.id == id) {
            call.answer = Some(Ok(message));
            return;
        }
        match message["type"].as_str().unwrap_or_default() {
            "state" => match serde_json::from_value::<State>(message) {
                // ASPM was updated between the two attempts to connect
                Ok(state) if self.legacy && compat::has(&state, compat::OPENIDEA) => {
                    self.link = None;
                    self.failures = 0;
                    self.connect();
                }
                Ok(state) => {
                    self.warn_once(&state);
                    self.state = Some(state);
                    refresh_views();
                }
                Err(e) => {
                    self.add_log(&format!("Can't read ASPM's state: {e}"));
                }
            },
            "log_snapshot" => {
                self.log = text("text");
                post(&json!({ "op": "log-reset", "text": self.log }));
            }
            "log" => self.add_log(&text("line")),
            "clone_finished" | "sync_changed" => self.files_changed(&text("path")),
            "push_prompt" => {
                let Ok(prompt) = serde_json::from_value::<PushPrompt>(message) else {
                    return;
                };
                if self.push.as_ref() != Some(&prompt) {
                    self.question += 1;
                    self.announce_push(&prompt);
                    self.push = Some(prompt);
                }
                refresh_projects();
            }
            "sync_prompt" => {
                let Ok(prompt) = serde_json::from_value::<SyncPrompt>(message) else {
                    return;
                };
                if self.sync.as_ref() != Some(&prompt) {
                    self.question += 1;
                    self.announce_sync(&prompt);
                    self.sync = Some(prompt);
                }
                refresh_projects();
            }
            "push_prompt_cleared" => {
                self.push = None;
                refresh_projects();
            }
            "sync_prompt_cleared" => {
                self.sync = None;
                refresh_projects();
            }
            "notice" => host::notify(NotificationLevel::Info, &text("title"), &text("body")),
            _ => {}
        }
    }

    fn add_log(&mut self, line: &str) {
        let line = format!("{}\n", line.trim_end_matches(['\r', '\n']));
        self.log.push_str(&line);
        if self.log.len() > MAX_LOG {
            let cut = self.log.ceil_char_boundary(self.log.len() - MAX_LOG);
            self.log.drain(..cut);
        }
        post(&json!({ "op": "log", "text": line }));
    }

    fn warn_once(&mut self, state: &State) {
        if self.warned {
            return;
        }
        if let Some(text) = compat::app_warning(state) {
            self.warned = true;
            let update = [NotificationAction::new("Update ASPM...", "get-aspm")];
            let _ = host::notify_with_actions(
                NotificationLevel::Warning,
                "Update ASPM",
                &text,
                &update,
            );
        } else if let Some(text) = compat::plugin_warning(state) {
            self.warned = true;
            host::notify(NotificationLevel::Warning, "Update the ASPM plugin", &text);
        }
    }

    // ---- Questions ASPM asks ----

    /// In the window of the project the question is about, else in the focused one.
    fn announce(name: &str, title: &str, body: &str, actions: &[NotificationAction]) {
        let owner = host::projects()
            .unwrap_or_default()
            .into_iter()
            .find(|p| p.root().is_ok_and(|r| name_from_path(&r) == name));
        let title = format!("{title} - {name}");
        let shown = owner.is_some_and(|p| {
            p.notify(NotificationLevel::Warning, &title, body, actions)
                .is_ok()
        });
        if !shown {
            let _ = host::notify_with_actions(NotificationLevel::Warning, &title, body, actions);
        }
    }

    fn announce_push(&self, p: &PushPrompt) {
        let (yes, no) = ui::push_answers(p);
        let button = |label: &str, answer: &str| {
            NotificationAction::new(label, "answer-push")
                .argument(format!("{answer}:{}", self.question))
        };
        let mut actions = vec![button(yes, "yes"), button(no, "no")];
        if p.manifest.is_some() {
            // The IDE shows three buttons at most; skipping is in the tool window
            actions = vec![
                button("Show Diff", "diff"),
                button(yes, "yes"),
                button(ui::USE_GOOGLE, "use_remote"),
            ];
        } else if p.url.is_some() {
            actions.insert(0, NotificationAction::new("Open Page", "prompt-url"));
        }
        let mut question = p.question.clone();
        if let Some(hint) = self.manifest_hint(p) {
            question.push_str(&format!("\n\n{hint}"));
        }
        Self::announce(&p.name, &p.title, &question, &actions);
    }

    /// Why a question about `appsscript.json` can't show what differs, with an older ASPM.
    fn manifest_hint(&self, p: &PushPrompt) -> Option<String> {
        let state = self.state.as_ref()?;
        (p.kind == "manifest_overwrite" && p.manifest.is_none())
            .then(|| compat::missing(state, compat::MANIFEST_DIFF, "Showing what differs"))?
    }

    fn announce_sync(&self, p: &SyncPrompt) {
        let button = |label: &str, answer: &str| {
            NotificationAction::new(label, "answer-sync")
                .argument(format!("{answer}:{}", self.question))
        };
        let actions = [
            button(&p.primary, "primary"),
            button(&p.secondary, "secondary"),
            // Three buttons at most; cancelling is in the tool window then
            if p.manifest.is_some() {
                button("Show Diff", "diff")
            } else {
                button("Cancel", "cancel")
            },
        ];
        Self::announce(&p.name, &p.title, &ui::sync_text(p), &actions);
    }

    /// The answer in a button's argument, unless its question is no longer the current one.
    fn answer_in<'a>(&self, arg: Option<&'a str>, waiting: bool) -> Result<&'a str, Error> {
        arg.and_then(|a| a.split_once(':'))
            .filter(|(_, question)| waiting && *question == self.question.to_string())
            .map(|(answer, _)| answer)
            .ok_or_else(|| "ASPM no longer waits for this answer.".into())
    }

    /// `answer`: `yes`, `no`, `use_remote` to push with Google's `appsscript.json`, or `diff` to look
    /// at both sides of it first.
    fn answer_push(&mut self, ctx: &Invocation, answer: &str) -> Result<(), Error> {
        let manifest = self.push.as_ref().and_then(|p| p.manifest.as_ref());
        if answer == "diff" {
            return self.show_manifest(manifest);
        }
        if manifest.is_some() && answer != "no" {
            // clasp reads the file from disk, or ASPM is about to replace it
            save_all()?;
        }
        let mut message = json!({ "cmd": "push_prompt_answer", "answer": answer == "yes" });
        if answer == "use_remote" {
            message["choice"] = json!(answer);
        }
        self.call(ctx, message, Then::Report("Push Error"))?;
        self.push = None;
        refresh_projects();
        Ok(())
    }

    /// The question stays open in the tool window, which comes to the front with the diff.
    fn show_manifest(&self, manifest: Option<&DiffFile>) -> Result<(), Error> {
        let manifest = manifest.ok_or("ASPM sent no comparison with this question.")?;
        host::reveal_view("projects")?;
        ui::show_manifest(manifest)
    }

    fn answer_sync(&mut self, ctx: &Invocation, answer: &str) -> Result<(), Error> {
        if answer == "diff" {
            return self.show_manifest(self.sync.as_ref().and_then(|p| p.manifest.as_ref()));
        }
        self.call(
            ctx,
            json!({ "cmd": "sync_prompt_answer", "answer": answer }),
            Then::Report("Sync Error"),
        )?;
        self.sync = None;
        refresh_projects();
        Ok(())
    }

    /// Asks the open question in a dialog.
    fn answer(&mut self, ctx: &Invocation) -> Result<(), Error> {
        let show_diff =
            || PickItem::new("diff", "Show Diff").description("appsscript.json on Google and here");
        if let Some(p) = self.sync.clone() {
            let mut items = vec![
                PickItem::new("primary", &p.primary),
                PickItem::new("secondary", &p.secondary),
                PickItem::new("cancel", "Cancel"),
            ];
            if p.manifest.is_some() {
                items.insert(0, show_diff());
            }
            let title = format!("{} - {}: {}", p.title, p.name, p.question);
            if let Some(answer) = host::pick(&title, &items)? {
                return self.answer_sync(ctx, &answer);
            }
        } else if let Some(p) = self.push.clone() {
            let (yes, no) = ui::push_answers(&p);
            let mut items = vec![PickItem::new("yes", yes), PickItem::new("no", no)];
            if p.manifest.is_some() {
                items.insert(1, PickItem::new("use_remote", ui::USE_GOOGLE));
                items.insert(
                    0,
                    PickItem::new("edit", "Edit the local appsscript.json")
                        .description("Then answer: Push & Overwrite sends it as you leave it"),
                );
                items.insert(0, show_diff());
            }
            if let Some(url) = &p.url {
                items.insert(0, PickItem::new("url", "Open Page").description(url));
            }
            match host::pick(&format!("{} - {}: {}", p.title, p.name, p.question), &items)?
                .as_deref()
            {
                Some("url") => host::open_url(p.url.as_deref().unwrap_or_default())?,
                Some("edit") => {
                    let file = p.manifest.map(|m| m.path).unwrap_or_default();
                    host::open_editor(&format!("{}/{file}", slashes(&p.project_path)), None)?
                }
                Some(answer) => return self.answer_push(ctx, answer),
                None => {}
            }
        }
        Ok(())
    }

    // ---- Commands to ASPM ----

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Sends `message`; its answer arrives in the window of `ctx`.
    fn call(&mut self, ctx: &Invocation, message: Value, then: Then) -> Result<(), Error> {
        ctx.project().ok_or("Open a project window first.")?;
        self.send(message, then)
    }

    fn send(&mut self, message: Value, then: Then) -> Result<(), Error> {
        self.require(compat::OPENIDEA, "This plugin")?;
        // The slow ones talk to Google
        let timeout = match message["cmd"].as_str() {
            Some("diff") => 120_000,
            Some("fetch_info") => 45_000,
            _ => 30_000,
        };
        let id = format!("call-{}", self.new_id());
        let link = self.link.as_ref().ok_or("ASPM isn't running.")?;
        self.calls
            .push(Call::start(id, message, timeout, link, then)?);
        Ok(())
    }

    /// Sends `cmd` about `p`, with the fields of `extra`.
    fn call_project(
        &mut self,
        ctx: &Invocation,
        cmd: &str,
        p: &ProjectItem,
        extra: Value,
        then: Then,
    ) -> Result<(), Error> {
        let mut message = json!({ "cmd": cmd, "id": p.id, "path": p.path });
        if let (Value::Object(message), Value::Object(extra)) = (&mut message, extra) {
            message.extend(extra);
        }
        self.call(ctx, message, then)
    }

    fn poll_call(&mut self, id: &str, ctx: &Invocation) {
        let Some(i) = self.calls.iter().position(|c| c.id == id) else {
            return;
        };
        match self.calls[i].poll() {
            None => {
                let _ = host::schedule(id, link::POLL_MS);
            }
            Some(answer) => {
                let then = self.calls.remove(i).then;
                self.answered(then, answer, ctx);
            }
        }
    }

    fn answered(&mut self, then: Then, answer: Result<Value, String>, ctx: &Invocation) {
        let answer = answer.and_then(|v| match v["error"].as_str().filter(|e| !e.is_empty()) {
            Some(error) if v["ok"] != true => Err(error.to_owned()),
            None if v["ok"] == false => Err("ASPM could not do this.".into()),
            _ => Ok(v),
        });
        match (then, answer) {
            // The command's name before ASPM called it Pull
            (Then::Pull(p), Err(e)) if e == "Unknown command." => {
                if let Err(e) =
                    self.call_project(ctx, "clone", &p, Value::Null, Then::Report("Pull Error"))
                {
                    fail("Pull Error", &e.to_string());
                }
            }
            (Then::Report(title), Err(e)) => fail(title, &e),
            (Then::Pull(_), Err(e)) => fail("Pull Error", &e),
            (Then::Report(_) | Then::Pull(_), Ok(_)) => {}
            (Then::PickFunction(_), Err(e)) => fail("Run Error", &e),
            (Then::PickFunction(p), Ok(v)) => {
                if let Err(e) = self.pick_function(&p, &v, ctx)
                    && e != Error::Cancelled
                {
                    fail("Run Error", &e.to_string());
                }
            }
            (Then::Diff { root, path }, answer) => {
                let Some(panel) = self.panels.get_mut(&root).and_then(|p| p.diff.as_mut()) else {
                    return;
                };
                if !panel.project.is_at(&path) {
                    return;
                }
                panel.busy = None;
                match answer
                    .and_then(|v| serde_json::from_value::<Diff>(v).map_err(|e| e.to_string()))
                {
                    Ok(diff) => {
                        panel.diff = Some(diff);
                        panel.error = None;
                    }
                    Err(e) => panel.error = Some(e),
                }
                host::refresh_view("diff");
            }
            (Then::Sync { root, title }, answer) => {
                if let Err(e) = answer {
                    fail(&format!("{title} Error"), &e);
                }
                self.compare(&root);
            }
            (Then::Form { root, form, kind }, answer) => {
                self.form_answered(&root, form, kind, answer, ctx)
            }
        }
    }

    // ---- Diff ----

    /// Asks for the comparison shown in the window at `root` again.
    fn compare(&mut self, root: &str) {
        let Some(panel) = self.panels.get_mut(root).and_then(|p| p.diff.as_mut()) else {
            return;
        };
        let path = panel.project.path.clone();
        let message = json!({ "cmd": "diff", "id": panel.project.id, "path": path });
        panel.busy = Some("Reading local files and fetching from Google...".into());
        // Only the newest answer counts
        self.calls
            .retain(|c| !matches!(&c.then, Then::Diff { root: r, .. } if r == root));
        let sent = project_at(root)
            .ok_or_else(|| Error::from("The project was closed."))
            .and_then(|_| {
                self.send(
                    message,
                    Then::Diff {
                        root: root.into(),
                        path,
                    },
                )
            });
        if let (Err(e), Some(panel)) = (
            sent,
            self.panels.get_mut(root).and_then(|p| p.diff.as_mut()),
        ) {
            panel.busy = None;
            panel.error = Some(e.to_string());
        }
        host::refresh_view("diff");
    }

    /// Compares again in every window whose comparison `outdated` picks.
    fn compare_where(&mut self, outdated: impl Fn(&DiffPanel) -> bool) {
        let roots: Vec<String> = self
            .panels
            .iter()
            .filter(|(_, p)| p.diff.as_ref().is_some_and(&outdated))
            .map(|(root, _)| root.clone())
            .collect();
        for root in roots {
            self.compare(&root);
        }
    }

    fn files_changed(&mut self, path: &str) {
        self.compare_where(|d| d.project.is_at(path));
    }

    /// Saving a conflicted file may resolve it; ASPM tells from its markers.
    fn saved(&mut self, file: &str) {
        self.compare_where(|d| {
            let rel = d.project.relative(file);
            rel.is_some_and(|rel| {
                d.diff
                    .as_ref()
                    .is_some_and(|diff| diff.conflict(&rel).is_some())
            })
        });
    }

    fn open_diff(&mut self, p: ProjectItem, ctx: &Invocation) -> Result<(), Error> {
        self.require(compat::DIFF, "Diff")?;
        save_all()?;
        let root = root_of(ctx);
        self.panels.entry(root.clone()).or_default().diff = Some(DiffPanel {
            project: p,
            diff: None,
            error: None,
            busy: None,
            selected: None,
        });
        host::set_context("diff", true)?;
        self.compare(&root);
        host::reveal_view("diff")
    }

    /// Runs one of the sync operations (`merge`, `stash`, ...), on one file for the `use_` ones.
    fn sync_op(
        &mut self,
        ctx: &Invocation,
        p: &ProjectItem,
        op: &str,
        title: &'static str,
        file: Option<&str>,
    ) -> Result<(), Error> {
        save_all()?;
        let root = root_of(ctx);
        let extra = file.map_or(Value::Null, |f| json!({ "file": f }));
        self.call_project(
            ctx,
            op,
            p,
            extra,
            Then::Sync {
                root: root.clone(),
                title,
            },
        )?;
        if let Some(panel) = self.panels.get_mut(&root).and_then(|p| p.diff.as_mut()) {
            panel.busy = Some(format!("{title}..."));
        }
        host::refresh_view("diff");
        Ok(())
    }

    /// Keeps one side of a conflicted file whole, after asking: the local one, or `theirs`.
    fn take_side(
        &mut self,
        ctx: &Invocation,
        p: &ProjectItem,
        file: &str,
        theirs: Option<&str>,
    ) -> Result<(), Error> {
        self.require(compat::MERGE_TOOL, "Use Local / Use Google")?;
        let side = theirs.unwrap_or("local");
        let body = format!(
            "Keep the {side} version of {file} whole?\nThe other side's changes to this file are dropped."
        );
        if !host::confirm(&format!("Resolve {file}"), &body)? {
            return Err(Error::Cancelled);
        }
        self.sync_op(
            ctx,
            p,
            if theirs.is_some() {
                "use_remote"
            } else {
                "use_local"
            },
            "Resolve",
            Some(file),
        )
    }

    // ---- Run ----

    fn pick_function(
        &mut self,
        p: &ProjectItem,
        answer: &Value,
        ctx: &Invocation,
    ) -> Result<(), Error> {
        // No function has this name
        const OTHER: &str = "...";
        let functions: Vec<(String, String)> =
            serde_json::from_value(answer["functions"].clone()).unwrap_or_default();
        let mut items: Vec<PickItem> = functions
            .iter()
            .map(|(name, file)| PickItem::new(name, name).description(&format!("in {file}.gs")))
            .collect();
        items.push(
            PickItem::new(OTHER, "Enter a function name...")
                .description("The extension searches every file"),
        );
        let picked =
            host::pick(&format!("Run Function - {}", p.name()), &items)?.ok_or(Error::Cancelled)?;
        let name = if picked == OTHER {
            host::input("Function to run", None)?
                .ok_or(Error::Cancelled)?
                .trim()
                .to_owned()
        } else {
            picked
        };
        let valid = name.chars().enumerate().all(|(i, c)| {
            matches!(c, '_' | '$') || c.is_ascii_alphabetic() || (i > 0 && c.is_ascii_digit())
        });
        if name.is_empty() || !valid {
            return Err("Enter a valid function name.".into());
        }
        let hint = functions
            .iter()
            .find(|(n, _)| *n == name)
            .map_or("", |(_, f)| f.as_str());
        let how = host::pick(
            &format!("Run {name}"),
            &[
                PickItem::new("push", "Push local code first")
                    .description("Save, clasp push, reload the editor tab"),
                PickItem::new("reload", "Reload the editor tab first")
                    .description("Picks up pushed code"),
                PickItem::new("run", "Run right away"),
            ],
        )?
        .ok_or(Error::Cancelled)?;
        self.run(ctx, p, &name, hint, &how)
    }

    /// `how`: `push` local code first, only `reload` the editor tab, or just `run`.
    fn run(
        &mut self,
        ctx: &Invocation,
        p: &ProjectItem,
        name: &str,
        hint: &str,
        how: &str,
    ) -> Result<(), Error> {
        if how == "push" {
            save_all()?;
        }
        let extra = json!({ "functionName": name, "fileHint": hint, "reload": how != "run", "pushFirst": how == "push" });
        self.call_project(ctx, "run", p, extra, Then::Report("Run Error"))
    }

    // ---- Targets ----

    /// ASPM's state, or an offer to open ASPM.
    fn connected(&mut self, ctx: &Invocation) -> Result<&State, Error> {
        if self.state.is_none() {
            self.connect();
        }
        if self.state.is_none() {
            if self.link.is_some() {
                return Err("Connecting to ASPM. Try again in a moment.".into());
            }
            if host::confirm(
                "ASPM Not Running",
                "The ASPM desktop app isn't running. Open it now?",
            )? {
                self.launch(ctx)?;
            }
        }
        self.state.as_ref().ok_or(Error::Cancelled)
    }

    fn require(&self, feature: &str, what: &str) -> Result<(), Error> {
        match self
            .state
            .as_ref()
            .and_then(|s| compat::missing(s, feature, what))
        {
            Some(text) => Err(text.into()),
            None => Ok(()),
        }
    }

    /// The project of a view item (`kind:path`), else the one of this window.
    fn target(&mut self, ctx: &Invocation, arg: Option<&str>) -> Result<ProjectItem, Error> {
        let root = root_of(ctx);
        let file = ctx.editor().map(|e| e.path());
        let state = self.connected(ctx)?;
        let found = match arg.and_then(|a| a.split_once(':')) {
            Some((_, path)) => state.at(path),
            None => state
                .at(&root)
                .or_else(|| file.as_deref().and_then(|f| state.containing(f)))
                .or_else(|| state.containing(&root)),
        };
        found.cloned().ok_or_else(|| {
            format!("Project Not Found in ASPM: {root} isn't in the ASPM list. Add it with ASPM: Add Project...").into()
        })
    }

    /// The project holding `file`, and the file's path in it.
    fn target_file(
        &mut self,
        ctx: &Invocation,
        file: &str,
    ) -> Result<(ProjectItem, String), Error> {
        let state = self.connected(ctx)?;
        let p = state
            .containing(file)
            .ok_or("This file isn't in a project of the ASPM list.")?;
        Ok((p.clone(), p.relative(file).unwrap_or_default()))
    }

    // ---- The app ----

    fn launch(&mut self, ctx: &Invocation) -> Result<(), Error> {
        let exe = storage::get(EXE)?;
        let out = {
            // Looking for a Store app can outlast a command's time limit
            let _task = host::begin_task("Opening ASPM", false);
            host::run_command(
                &link::launch_command(exe.as_deref()),
                ctx.project().as_ref(),
                None,
            )?
        };
        match out.status {
            Some(0) => {
                self.failures = 0;
                host::schedule(RECONNECT, 2_000)
            }
            Some(link::NOT_FOUND) => {
                let items = [
                    PickItem::new("store", "Get ASPM from the Microsoft Store"),
                    PickItem::new("locate", "Locate aspm.exe..."),
                ];
                match host::pick("ASPM was not found on this PC", &items)?.as_deref() {
                    Some("store") => host::open_url(STORE_URL),
                    Some(_) if self.choose_exe()? => self.launch(ctx),
                    _ => Err(Error::Cancelled),
                }
            }
            _ => Err(format!("Could not open ASPM: {}", out.stderr.trim()).into()),
        }
    }

    fn choose_exe(&mut self) -> Result<bool, Error> {
        let Some(path) = host::pick_file("Select aspm.exe", &FileDialog::default())? else {
            return Ok(false);
        };
        if !path.to_lowercase().ends_with(".exe") {
            return Err("Choose the ASPM executable (aspm.exe).".into());
        }
        storage::set(EXE, &path)?;
        Ok(true)
    }

    /// Sends `cmd` about the target project and reports only errors.
    fn simple(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
        cmd: &str,
        title: &'static str,
    ) -> Result<(), Error> {
        let p = self.target(ctx, arg)?;
        self.call_project(ctx, cmd, &p, Value::Null, Then::Report(title))
    }

    fn command(&mut self, id: &str, ctx: &Invocation, arg: Option<&str>) -> Result<(), Error> {
        match id {
            "push" => {
                self.target(ctx, arg)?;
                save_all()?;
                self.simple(ctx, arg, "push", "Push Error")
            }
            "pull" => {
                let p = self.target(ctx, arg)?;
                save_all()?;
                self.call_project(ctx, "pull", &p, Value::Null, Then::Pull(p.clone()))
            }
            "diff" => {
                let p = self.target(ctx, arg)?;
                self.open_diff(p, ctx)
            }
            "run" => {
                let p = self.target(ctx, arg)?;
                self.call_project(
                    ctx,
                    "list_functions",
                    &p,
                    Value::Null,
                    Then::PickFunction(p.clone()),
                )
            }
            "run-function" => {
                let v: Value =
                    serde_json::from_str(arg.unwrap_or_default()).map_err(|e| e.to_string())?;
                let text = |key: &str| v[key].as_str().unwrap_or_default();
                let (p, _) = self.target_file(ctx, text("path"))?;
                self.run(ctx, &p, text("name"), text("hint"), "push")
            }
            "stop" => self.simple(ctx, arg, "stop", "Stop Error"),
            "toggle-pin" => self.simple(ctx, arg, "toggle_pin", "Pin Error"),
            "archive" => {
                let p = self.target(ctx, arg)?;
                if p.pinned || self.state.as_ref().is_some_and(|s| s.is_busy(&p)) {
                    return Err("A pinned or busy project can't be archived.".into());
                }
                self.simple(ctx, arg, "archive", "Archive Error")
            }
            "restore" => self.simple(ctx, arg, "restore", "Restore Error"),
            "delete" => {
                let name = self.target(ctx, arg)?.name();
                let body = format!(
                    "Delete \"{name}\" from the ASPM list?\n\nThe project folder on disk is not touched."
                );
                if !host::confirm("Confirm Delete", &body)? {
                    return Err(Error::Cancelled);
                }
                self.simple(ctx, arg, "delete", "Delete Error")
            }
            "add" => {
                self.connected(ctx)?;
                self.open_form(ctx, Form::project(None))
            }
            "edit" => {
                let p = self.target(ctx, arg)?;
                self.edit_project(ctx, p)
            }
            "claspignore" => {
                let p = self.target(ctx, arg)?;
                self.edit_claspignore(ctx, p)
            }
            "settings" => {
                let form = Form::settings(&self.connected(ctx)?.settings);
                self.open_form(ctx, form)
            }
            "refresh" => {
                self.connected(ctx)?;
                self.call(
                    ctx,
                    json!({ "cmd": "refresh" }),
                    Then::Report("Refresh Error"),
                )
            }
            "use-local" | "use-theirs" => {
                let file = arg.ok_or("Open the conflicted file first.")?;
                let (p, rel) = self.target_file(ctx, file)?;
                let text = ctx
                    .project()
                    .ok_or("Open a project window first.")?
                    .read_file(file)?;
                let (_, theirs) =
                    script::conflict(&text).ok_or("This file has no conflict markers left.")?;
                self.take_side(ctx, &p, &rel, (id == "use-theirs").then_some(theirs))
            }
            "file-diff" => {
                let (p, _) = self.target_file(ctx, arg.unwrap_or_default())?;
                self.open_diff(p, ctx)
            }
            "answer-push" => {
                let answer = self.answer_in(arg, self.push.is_some())?;
                self.answer_push(ctx, answer)
            }
            "answer-sync" => {
                let answer = self.answer_in(arg, self.sync.is_some())?;
                self.answer_sync(ctx, answer)
            }
            "answer" => self.answer(ctx),
            "prompt-url" => {
                let url = self.push.as_ref().and_then(|p| p.url.clone());
                host::open_url(&url.ok_or("ASPM no longer waits for this answer.")?)
            }
            "log" => host::reveal_view("projects"),
            "open-aspm" => self.launch(ctx),
            "set-path" => self.choose_exe().map(|_| ()),
            "get-aspm" => host::open_url(STORE_URL),
            _ => Err(Error::NotFound(id.into())),
        }
    }
}

impl Plugin for Main {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        self.connect();
        Ok(())
    }

    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        self.command(id, ctx, arg).map(|()| None)
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        for event in events {
            match event {
                Event::WebSocketReady(r)
                    if self.link.as_ref().is_some_and(|l| l.id() == r.connection) =>
                {
                    self.receive()
                }
                Event::Timer(id) if id == RECONNECT => self.connect(),
                Event::Timer(id) => self.poll_call(id, ctx),
                Event::FileSaved(path) => self.saved(path),
                Event::ProjectClosed(root) => {
                    self.panels.remove(&slashes(root));
                }
                _ => {}
            }
        }
    }
}

register_plugin!(Main, views, language_features);

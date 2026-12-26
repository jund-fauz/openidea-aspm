//! OpenIDEA client of the ASPM desktop app. All logic stays in the app; this shows its state and
//! sends its commands. See `link` for the transport.

mod compat;
mod dialogs;
mod editor;
mod link;
mod log;
mod merge;
mod model;
mod script;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_link;
mod ui;
mod versions;

use dialogs::{Ask, Dialog, Panel};
use link::Call;
use log::Log;
use model::{Diff, ProjectItem, PushPrompt, State, SyncPrompt, name_from_path, slashes};
use openidea_plugin::host::{self, WebSocket, storage};
use openidea_plugin::{
    Context, Error, Event, FileDialog, Invocation, NotificationAction, NotificationLevel, Plugin,
    register_plugin,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const STORE_URL: &str = "https://apps.microsoft.com/detail/9P116KDPH87J";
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
    PickClaspIgnore(ProjectItem),
    /// Show the comparison of the project at `path` in the window at `root`.
    Diff {
        root: String,
        path: String,
    },
    /// One of the sync operations, by its title.
    Sync(&'static str),
    /// Open the merge dialog for a file.
    Resolve {
        project: ProjectItem,
        file: String,
    },
    /// For the Compare Library Versions dialog, when it still waits for this request.
    Versions(u64),
    /// For the dialog with this id.
    Form {
        view: String,
        id: u64,
        reply: FormReply,
    },
}

#[derive(Clone, Copy, PartialEq)]
pub enum FormReply {
    Fetch,
    Path,
    /// Its error has this title.
    Saved(&'static str),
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
    /// Whether the question was shown.
    asked_push: bool,
    asked_sync: bool,
    /// The names of projects where a merge just left conflicts.
    conflicts: Vec<String>,
    log: Log,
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

/// Sends `message` to the page of a view or dialog in the invoking window. It reaches no other window,
/// so what changes for all of them is sent by [`Main::update_window`].
fn post(view: &str, message: &Value) {
    let _ = host::post_view_message(view, &message.to_string());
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
                }
                Err(e) => {
                    self.log.note(&format!("Can't read ASPM's state: {e}"));
                }
            },
            "log_snapshot" => {
                let names = self.names();
                self.log.replace(&text("text"), &names);
            }
            "log" => {
                let names = self.names();
                let line = text("line");
                // ASPM's merges and stashes tell of conflicts only here
                if let Some((_, rest)) = line.split_once("] CONFLICT: ") {
                    let found = names.iter().find(|n| rest.starts_with(&format!("{n}: ")));
                    self.conflicts.extend(found.cloned());
                }
                self.log.add(&line, &names);
            }
            "clone_finished" | "sync_changed" => self.files_changed(&text("path")),
            "push_prompt" => {
                let Ok(prompt) = serde_json::from_value::<PushPrompt>(message) else {
                    return;
                };
                if self.push.as_ref() != Some(&prompt) {
                    self.push = Some(prompt);
                    self.asked_push = false;
                }
            }
            "sync_prompt" => {
                let Ok(prompt) = serde_json::from_value::<SyncPrompt>(message) else {
                    return;
                };
                if self.sync.as_ref() != Some(&prompt) {
                    self.sync = Some(prompt);
                    self.asked_sync = false;
                }
            }
            "push_prompt_cleared" => self.push = None,
            "sync_prompt_cleared" => self.sync = None,
            "notice" => host::notify(NotificationLevel::Info, &text("title"), &text("body")),
            _ => {}
        }
    }

    /// The names ASPM's log has for its projects.
    fn names(&self) -> Vec<String> {
        let projects = self.state.iter().flat_map(|s| &s.projects);
        projects.map(|p| name_from_path(&p.path)).collect()
    }

    /// The page asks for its content again.
    fn refresh_page(&self) {
        post("projects", &json!({ "op": "changed" }));
    }

    /// Shows in the window of `ctx` what ASPM sent. Every window gets the event about it, but only
    /// the first finds the messages; each must then update itself.
    fn update_window(&mut self, ctx: &Invocation) {
        self.refresh_page();
        self.update_dialogs(ctx);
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
            Some("diff" | "compare_versions") => 120_000,
            Some("fetch_info" | "script_versions") => 45_000,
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
                let functions = serde_json::from_value(v["functions"].clone()).unwrap_or_default();
                let dialog = Dialog::Run {
                    project: p,
                    functions,
                };
                if let Err(e) = self.open(ctx, "run", dialog) {
                    fail("Run Error", &e.to_string());
                }
            }
            (Then::PickClaspIgnore(_), Err(e)) => fail(".claspignore Error", &e),
            (Then::PickClaspIgnore(project), Ok(v)) => {
                let data = serde_json::from_value(v).unwrap_or_default();
                let dialog = Dialog::ClaspIgnore { project, data };
                if let Err(e) = self.open(ctx, "claspignore", dialog) {
                    fail(".claspignore Error", &e.to_string());
                }
            }
            (Then::Diff { path, .. }, answer) => self.compared(ctx, &path, answer),
            // ASPM only started it: `sync_changed` tells when it is done
            (Then::Sync(_), Ok(_)) => {}
            (Then::Sync(title), Err(e)) => self.sync_failed(ctx, &format!("{title} Error"), &e),
            (Then::Resolve { .. }, Err(e)) => fail("Merge Error", &e),
            (Then::Resolve { project, file }, Ok(v)) => {
                let merge = serde_json::from_value::<Diff>(v).unwrap_or_default().merge;
                self.open_merge(ctx, project, &merge.unwrap_or_default(), &file);
            }
            (Then::Versions(id), answer) => self.versions_answered(ctx, id, answer),
            (Then::Form { view, id, reply }, answer) => {
                self.form_answered(ctx, &view, id, reply, answer)
            }
        }
    }

    // ---- Diff ----

    fn files_changed(&mut self, path: &str) {
        for panel in self.panels.values_mut() {
            if panel.diff().is_some_and(|d| d.project.is_at(path)) {
                panel.outdated = true;
            }
        }
    }

    /// Saving a conflicted file may resolve it; ASPM tells from its markers.
    fn saved(&mut self, ctx: &Invocation, file: &str) {
        let panel = self.panels.get_mut(&root_of(ctx)).and_then(Panel::diff);
        let conflicted = panel.is_some_and(|d| {
            let rel = d.project.relative(file);
            rel.is_some_and(|rel| d.diff.as_ref().is_some_and(|d| d.conflict(&rel).is_some()))
        });
        if conflicted {
            self.compare(ctx);
        }
    }

    // ---- Run ----

    /// Pushing first always reloads the editor tab.
    fn run(
        &mut self,
        ctx: &Invocation,
        p: &ProjectItem,
        name: &str,
        hint: &str,
        push: bool,
        reload: bool,
    ) -> Result<(), Error> {
        if push {
            save_all()?;
        }
        let extra = json!({ "functionName": name, "fileHint": hint, "reload": push || reload, "pushFirst": push });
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
            Some(link::NOT_FOUND) => self.open(ctx, "launcher", Dialog::Launcher).map(|_| ()),
            _ => Err(format!("Could not open ASPM: {}", out.stderr.trim()).into()),
        }
    }

    fn choose_exe(&mut self) -> Result<bool, Error> {
        let Some(path) =
            host::pick_file("Select ASPM Executable (aspm.exe)", &FileDialog::default())?
        else {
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
                save_all()?;
                self.open_diff(ctx, p, false)
            }
            "compare-versions" => {
                let p = self.target(ctx, arg)?;
                self.open_versions(ctx, &p)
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
                self.run(ctx, &p, text("name"), text("hint"), true, true)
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
                self.open_project(ctx, None)
            }
            "edit" => {
                let p = self.target(ctx, arg)?;
                self.open_project(ctx, Some(p))
            }
            "claspignore" => {
                let p = self.target(ctx, arg)?;
                self.require("claspignore", ".claspignore")?;
                save_all()?;
                let then = Then::PickClaspIgnore(p.clone());
                self.call_project(ctx, "get_claspignore", &p, Value::Null, then)
            }
            "settings" => {
                self.connected(ctx)?;
                self.open(ctx, "settings", Dialog::Settings).map(|_| ())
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
                save_all()?;
                self.open_diff(ctx, p, false)
            }
            "resolve" => {
                let (project, file) = self.target_file(ctx, arg.unwrap_or_default())?;
                self.require(compat::MERGE_TOOL, "The 3-way merge tool")?;
                save_all()?;
                let p = project.clone();
                self.call_project(
                    ctx,
                    "diff",
                    &p,
                    Value::Null,
                    Then::Resolve { project, file },
                )
            }
            "abort-merge" => {
                let (p, _) = self.target_file(ctx, arg.unwrap_or_default())?;
                self.abort_merge(ctx, &p)
            }
            "answer" => {
                let ask = if self.sync.is_some() {
                    Ask::Sync
                } else {
                    Ask::Push
                };
                self.open_question(ctx, ask)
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
        let mut news = false;
        for event in events {
            match event {
                // Even when another window has read the messages already
                Event::WebSocketReady(r) => {
                    if self.link.as_ref().is_some_and(|l| l.id() == r.connection) {
                        self.receive();
                    }
                    news = true;
                }
                Event::Timer(id) if id == RECONNECT => {
                    self.connect();
                    news = true;
                }
                Event::Timer(id) => self.poll_call(id, ctx),
                Event::FileSaved(path) => self.saved(ctx, path),
                Event::ProjectClosed(root) => {
                    self.panels.remove(&slashes(root));
                }
                _ => {}
            }
        }
        if news {
            self.update_window(ctx);
        }
    }
}

register_plugin!(Main, views, language_features);

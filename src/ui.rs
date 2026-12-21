//! The tool window: the projects, the comparison of one project, and the form being edited. All of
//! it is the IDE's own tree and form views.

use crate::model::{
    ClaspIgnore, Fetched, ProjectItem, PushPrompt, ScriptMatch, Settings, State, SyncPrompt, age,
    slashes,
};
use crate::{FormReply, Main, Panel, Then, compat, fail, root_of, save_all};
use openidea_plugin::views::{
    Body, Button, Field, FieldValue, TreeItem, View, ViewEvent, Viewport, Views,
};
use openidea_plugin::{Error, FileDiff, Invocation, PickItem, host};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Form {
    /// Tells an answer for this form from one for an earlier form.
    id: u64,
    kind: Kind,
    /// Waiting for ASPM.
    busy: Option<&'static str>,
}

enum Kind {
    Settings(SettingsForm),
    ClaspIgnore {
        project: ProjectItem,
        data: Option<ClaspIgnore>,
        entries: String,
        keep: bool,
    },
    Project(ProjectForm),
}

struct SettingsForm {
    preserved: String,
    archive: bool,
    archive_days: String,
    delete: bool,
    delete_days: String,
}

struct ProjectForm {
    editing: Option<ProjectItem>,
    input: String,
    fetched: Option<Fetched>,
    title: String,
    version: String,
    path: String,
}

impl Form {
    pub fn settings(s: &Settings) -> Self {
        Self::new(Kind::Settings(SettingsForm {
            preserved: s.preserved.join("\n"),
            archive: s.auto_archive_enabled,
            archive_days: s.auto_archive_days.max(1).to_string(),
            delete: s.auto_delete_archived_enabled,
            delete_days: s.auto_delete_archived_days.max(1).to_string(),
        }))
    }

    pub fn project(editing: Option<ProjectItem>) -> Self {
        let p = editing.clone().unwrap_or_else(|| ProjectItem {
            version: "latest".into(),
            ..Default::default()
        });
        Self::new(Kind::Project(ProjectForm {
            editing,
            input: p.id,
            fetched: None,
            title: String::new(),
            version: p.version,
            path: p.path,
        }))
    }

    fn new(kind: Kind) -> Self {
        Self {
            id: 0,
            kind,
            busy: None,
        }
    }
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The labels of a push question's two answers.
pub fn push_answers(p: &PushPrompt) -> (&'static str, &'static str) {
    match p.kind.as_str() {
        "manifest_overwrite" => ("Push & Overwrite", "Skip Push"),
        "login" => ("Login", "Cancel"),
        "enable_api" => ("Retry Push", "Cancel"),
        _ => ("Yes", "Cancel"),
    }
}

/// A pull or push question with the files it is about.
pub fn sync_text(p: &SyncPrompt) -> String {
    const SHOWN: usize = 10;
    let mut text = p.question.clone();
    for file in p.files.iter().take(SHOWN) {
        text.push_str(&format!("\n{file}"));
    }
    if p.files.len() > SHOWN {
        text.push_str(&format!("\n... and {} more", p.files.len() - SHOWN));
    }
    text
}

fn project_row(s: &State, p: &ProjectItem, now: i64) -> TreeItem {
    let (kind, icon) = match (p.archived, p.pinned) {
        (true, _) => ("archived", "archive"),
        (_, true) => ("pinned", "pin"),
        _ => ("project", "folder"),
    };
    let mut detail = Vec::new();
    if s.is_busy(p) {
        detail.push("Busy...".to_owned());
    }
    if s.stopping.contains(&p.id) {
        detail.push("Stopping...".into());
    } else if s.running.contains(&p.id) {
        detail.push("Running...".into());
    }
    if p.archived {
        detail.push(
            p.archived_at
                .map_or("archived".into(), |at| format!("archived {}", age(at, now))),
        );
    } else if let Some(at) = p.last_touched {
        detail.push(age(at, now));
    }
    detail.push(p.path.clone());
    TreeItem::new(&format!("{kind}:{}", p.path), &p.name())
        .icon(icon)
        .detail(&detail.join(" · "))
}

fn compare_texts(
    file: &str,
    left: (Option<&str>, &str),
    right: (Option<&str>, &str),
) -> Result<(), Error> {
    let diff = FileDiff {
        left: left.0.map(Into::into),
        right: right.0.map(Into::into),
        left_label: Some(left.1.into()),
        right_label: Some(right.1.into()),
        title: Some(file.into()),
    };
    host::open_file_diff(&diff, Some(file))
}

impl Main {
    fn panel(&mut self, ctx: &Invocation) -> &mut Panel {
        self.panels.entry(root_of(ctx)).or_default()
    }

    // ---- Projects ----

    fn render_projects(&self, ctx: &Invocation) -> View {
        let root = root_of(ctx);
        let Some(state) = &self.state else {
            if self.link.is_some() {
                return View::message("Connecting to ASPM...");
            }
            return View::message(
                "ASPM isn't running. This tool window controls the ASPM desktop app, which holds the project list.",
            )
            .button(Button::new("open-aspm", "Open ASPM"))
            .button(Button::new("reconnect", "Reconnect"))
            .button(Button::new("set-path", "Set Path..."))
            .button(Button::new("get-aspm", "Get ASPM..."))
            .status("ASPM: Not running");
        };
        let mut rows = Vec::new();
        let mut warn = |key: &str, label: &str, text: &str| {
            rows.push(TreeItem::new(key, label).icon("warning").detail(text))
        };
        if let Some(p) = &self.sync {
            warn(
                "question:sync",
                &format!("{} - {}", p.title, p.name),
                &p.question,
            );
        }
        if let Some(p) = &self.push {
            warn(
                "question:push",
                &format!("{} - {}", p.title, p.name),
                &p.question,
            );
        }
        if let Some(text) = compat::app_warning(state) {
            warn("update", "Update ASPM...", &text);
        }
        if let Some(text) = compat::plugin_warning(state) {
            warn("outdated", "Update this plugin", &text);
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let current = state.at(&root).or_else(|| state.containing(&root));
        // The current project appears once, on top
        let others = || state.projects.iter().filter(|p| current != Some(*p));
        let groups: [(&str, &str, Vec<&ProjectItem>); 4] = [
            (
                "group:current",
                "Current Project",
                current.into_iter().collect(),
            ),
            (
                "group:pinned",
                "Pinned",
                others().filter(|p| p.pinned && !p.archived).collect(),
            ),
            (
                "group:projects",
                "Projects",
                others().filter(|p| !p.pinned && !p.archived).collect(),
            ),
            (
                "group:archived",
                "Archived",
                others().filter(|p| p.archived).collect(),
            ),
        ];
        for (key, title, projects) in groups
            .iter()
            .filter(|(_, _, projects)| !projects.is_empty())
        {
            let group = TreeItem::new(key, title).detail(&projects.len().to_string());
            rows.push(group.expandable(*key != "group:archived"));
            rows.extend(
                projects
                    .iter()
                    .map(|p| project_row(state, p, now).parent(key)),
            );
        }
        let selected = self
            .selected(&root)
            .and_then(|key| state.at(key.split_once(':')?.1))
            .or(current);
        let idle = selected.is_some_and(|p| !p.archived && !state.is_busy(p));
        let stopping = selected.is_some_and(|p| state.stopping.contains(&p.id));
        let run = if stopping || selected.is_some_and(|p| state.running.contains(&p.id)) {
            Button::new("stop", "Stop").icon("stop").enabled(!stopping)
        } else {
            Button::new("run", "Run Function in Chrome...")
                .icon("run")
                .enabled(idle)
        };
        let name = selected
            .map(|p| format!(" • {}", p.name()))
            .unwrap_or_default();
        let body = if rows.is_empty() {
            Body::Message("ASPM has no projects yet. Add one with the + button.".into())
        } else {
            Body::Tree(rows)
        };
        View::new(body)
            .button(Button::new("pull", "Pull").icon("git-pull").enabled(idle))
            .button(
                Button::new("diff", "Diff / Merge / Stash...")
                    .icon("diff")
                    .enabled(idle),
            )
            .button(Button::new("push", "Push").icon("git-push").enabled(idle))
            .button(run)
            .button(
                Button::new("claspignore", ".claspignore...")
                    .icon("filter")
                    .enabled(idle),
            )
            .button(Button::new("add", "Add Project...").icon("plus"))
            .button(Button::new("refresh", "Refresh").icon("refresh"))
            .button(Button::new("log", "Show Log").icon("list"))
            .button(Button::new("settings", "Settings...").icon("settings"))
            .status(&format!("ASPM: Connected • {}{name}", state.bridge_status))
    }

    /// The key of the project selected in the window at `root`, if ASPM still has it.
    fn selected(&self, root: &str) -> Option<&str> {
        let key = self.panels.get(root)?.selected.as_deref()?;
        self.state.as_ref()?.at(key.split_once(':')?.1)?;
        Some(key)
    }

    fn handle_projects(&mut self, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        match event {
            ViewEvent::Select(key) => {
                self.panel(ctx).selected = Some(key);
                host::refresh_view("projects");
                Ok(())
            }
            ViewEvent::Activate(key) => match key.split(':').next().unwrap_or_default() {
                "question" => self.answer(ctx, key == "question:push"),
                "update" => self.command("get-aspm", ctx, None),
                "project" | "pinned" | "archived" => self.pick_action(&key, ctx),
                _ => Ok(()),
            },
            ViewEvent::Button(id) if id == "reconnect" => {
                self.connect();
                host::refresh_view("projects");
                Ok(())
            }
            ViewEvent::Button(id) => {
                let selected = self.selected(&root_of(ctx)).map(str::to_owned);
                self.command(&id, ctx, selected.as_deref())
            }
            _ => Ok(()),
        }
    }

    /// Everything a project's row offers, for a double click.
    fn pick_action(&mut self, key: &str, ctx: &Invocation) -> Result<(), Error> {
        let p = self.target(ctx, Some(key))?;
        let mut actions = Vec::new();
        if p.archived {
            actions.push(("restore", "Restore"));
        } else {
            actions.extend([
                ("pull", "Pull"),
                ("diff", "Diff / Merge / Stash..."),
                ("push", "Push"),
            ]);
            let running = self
                .state
                .as_ref()
                .is_some_and(|s| s.running.contains(&p.id));
            actions.push(if running {
                ("stop", "Stop")
            } else {
                ("run", "Run Function in Chrome...")
            });
            actions.push(("toggle-pin", if p.pinned { "Unpin" } else { "Pin" }));
            actions.extend([("claspignore", "Edit .claspignore..."), ("edit", "Edit...")]);
            if !p.pinned {
                actions.push(("archive", "Archive"));
            }
        }
        actions.push(("delete", "Delete from ASPM..."));
        let items: Vec<PickItem> = actions
            .iter()
            .map(|(id, label)| PickItem::new(id, label))
            .collect();
        match host::pick(&p.name(), &items)? {
            Some(id) => self.command(&id, ctx, Some(key)),
            None => Ok(()),
        }
    }

    // ---- Diff ----

    fn render_diff(&self, ctx: &Invocation) -> View {
        let refresh = |on: bool| {
            Button::new("refresh", "Refresh")
                .icon("refresh")
                .enabled(on)
        };
        let close = Button::new("close", "Close").icon("close");
        let Some(panel) = self.panels.get(&root_of(ctx)).and_then(|p| p.diff.as_ref()) else {
            return View::message("Choose Diff on a project in the ASPM tab.").button(close);
        };
        let name = panel.project.name();
        let Some(d) = &panel.diff else {
            let text = panel
                .busy
                .as_deref()
                .or(panel.error.as_deref())
                .unwrap_or_default();
            return View::message(text)
                .button(refresh(panel.busy.is_none()))
                .button(close)
                .status(&name);
        };
        let mut rows = Vec::new();
        if let Some(merge) = d.merge.as_ref().filter(|m| !m.files.is_empty()) {
            let title = format!(
                "Merge in progress: {} file(s) still in conflict",
                merge.files.len()
            );
            rows.push(
                TreeItem::new("group:conflicts", &title)
                    .icon("warning")
                    .detail("Resolve each one, then Push. Abort Merge undoes the whole merge.")
                    .expandable(true),
            );
            rows.extend(merge.files.iter().map(|f| {
                TreeItem::new(&format!("conflict:{}", f.path), &f.path)
                    .parent("group:conflicts")
                    .icon("git-merge")
                    .detail(&format!("changed locally and in {}", merge.theirs()))
            }));
        }
        rows.push(
            TreeItem::new("group:files", "Differences")
                .detail(&d.files.len().to_string())
                .expandable(true),
        );
        rows.extend(d.files.iter().map(|f| {
            let mut detail = f.summary.clone();
            for (side, change) in [("local", &f.local), ("Google", &f.remote)] {
                if let Some(change) = change {
                    detail.push_str(&format!(" · {side}: {change}"));
                }
            }
            TreeItem::new(&format!("file:{}", f.path), &f.path)
                .parent("group:files")
                .icon("file-code")
                .detail(&detail)
        }));

        let mut status = match (&panel.busy, &panel.error) {
            (Some(busy), _) => busy.clone(),
            (_, Some(error)) => error.clone(),
            _ if d.files.is_empty() => "Local files match Google.".into(),
            _ => {
                let n = d.files.len();
                format!(
                    "{n} file(s) differ between local and Google. Double-click a file to see the diff."
                )
            }
        };
        if !d.has_base {
            status.push_str(
                " No sync base yet: Pull or Push once to enable Merge, Stash and Discard.",
            );
        }
        if let Some(s) = self
            .state
            .as_ref()
            .filter(|s| !compat::has(s, compat::MERGE_TOOL))
        {
            let min = compat::since_text(s, compat::MERGE_TOOL);
            status.push_str(&format!(
                " Update ASPM to {min} or newer for conflict actions and Abort Merge."
            ));
        }
        let idle = panel.busy.is_none() && self.state.is_some();
        let local = d.has_base && d.files.iter().any(|f| f.local.is_some());
        let remote = d.has_base && d.files.iter().any(|f| f.remote.is_some());
        let stashed = d.stash_count > 0;
        let pop = if stashed {
            format!("Stash Pop ({})", d.stash_count)
        } else {
            "Stash Pop".into()
        };
        let mut view = View::new(Body::Tree(rows))
            .button(refresh(idle))
            .button(Button::new("pull", "Pull").icon("git-pull").enabled(idle))
            .button(Button::new("push", "Push").icon("git-push").enabled(idle))
            .button(Button::new("merge", "Merge").enabled(idle && remote))
            .button(Button::new("stash", "Stash").enabled(idle && local))
            .button(Button::new("stash_pop", &pop).enabled(idle && stashed))
            .button(Button::new("stash_drop", "Drop Stash").enabled(idle && stashed))
            .button(Button::new("discard", "Discard").enabled(idle && local));
        if d.merge.is_some() {
            let chosen = panel
                .selected
                .as_deref()
                .is_some_and(|k| k.starts_with("conflict:"));
            view = view
                .button(Button::new("resolve", "Resolve...").enabled(idle && chosen))
                .button(Button::new("abort_merge", "Abort Merge").enabled(idle));
        }
        view.button(close).status(&format!("{name}: {status}"))
    }

    fn handle_diff(&mut self, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if event == ViewEvent::Button("close".into()) {
            self.panel(ctx).diff = None;
            host::set_context("diff", false)?;
            return host::reveal_view("projects");
        }
        let Some(panel) = self.panel(ctx).diff.as_mut() else {
            return Ok(());
        };
        let project = panel.project.clone();
        let stash = panel
            .diff
            .as_ref()
            .and_then(|d| d.stash_label.as_ref())
            .map(|l| format!("\n{l}"));
        let ask = |title: &str, body: &str| match host::confirm(title, body) {
            Ok(false) => Err(Error::Cancelled),
            other => other,
        };
        let id = match event {
            ViewEvent::Button(id) => id,
            ViewEvent::Select(key) => {
                panel.selected = Some(key);
                host::refresh_view("diff");
                return Ok(());
            }
            ViewEvent::Activate(key) => return self.open_changed_file(&key, ctx),
            _ => return Ok(()),
        };
        match id.as_str() {
            "refresh" => {
                save_all()?;
                self.compare(&root_of(ctx));
                Ok(())
            }
            "pull" | "push" => self.command(&id, ctx, Some(&format!("project:{}", project.path))),
            "resolve" => {
                let chosen = panel.selected.clone().unwrap_or_default();
                self.open_changed_file(&chosen, ctx)
            }
            "merge" => self.sync_op(ctx, &project, "merge", "Merge", None),
            "stash" => self.sync_op(ctx, &project, "stash", "Stash", None),
            "stash_pop" => self.sync_op(ctx, &project, "stash_pop", "Stash Pop", None),
            "stash_drop" => {
                ask(
                    "Drop Stash",
                    &format!("Delete the newest stash?{}", stash.unwrap_or_default()),
                )?;
                self.sync_op(ctx, &project, "stash_drop", "Drop Stash", None)
            }
            "discard" => {
                ask(
                    "Discard Local Changes",
                    "Restore every changed file to the last sync?\nLocal changes are lost (Stash keeps them instead).",
                )?;
                self.sync_op(ctx, &project, "discard", "Discard", None)
            }
            "abort_merge" => {
                self.require(compat::MERGE_TOOL, "Abort Merge")?;
                ask(
                    "Abort Merge",
                    "Undo the merge? Every file it changed goes back to how it was before,\nincluding your conflict fixes so far.",
                )?;
                self.sync_op(ctx, &project, "abort_merge", "Abort Merge", None)
            }
            _ => Ok(()),
        }
    }

    /// A changed file opens in the diff viewer. A conflicted one asks how to resolve it, as the
    /// IDE's three-way merge is not open to plugins.
    fn open_changed_file(&mut self, key: &str, ctx: &Invocation) -> Result<(), Error> {
        let Some(panel) = self.panel(ctx).diff.as_ref() else {
            return Ok(());
        };
        let Some(d) = &panel.diff else { return Ok(()) };
        if let Some(f) = key
            .strip_prefix("file:")
            .and_then(|path| d.files.iter().find(|f| f.path == path))
        {
            return compare_texts(
                &f.path,
                (f.remote_text.as_deref(), "Google"),
                (f.local_text.as_deref(), "Local"),
            );
        }
        let Some(f) = key
            .strip_prefix("conflict:")
            .and_then(|path| d.conflict(path))
            .cloned()
        else {
            return Ok(());
        };
        let theirs = d.merge.as_ref().map_or("Google", |m| m.theirs());
        let project = panel.project.clone();
        let items = [
            PickItem::new("open", "Open the file")
                .description("Edit it between the conflict markers, then save"),
            PickItem::new("sides", &format!("Compare {theirs} with Local")),
            PickItem::new(
                "their-change",
                &format!("Show {theirs}'s change since the last sync"),
            ),
            PickItem::new("local-change", "Show your change since the last sync"),
            PickItem::new("local", "Use Local")
                .description(&format!("Drops {theirs}'s change to this file")),
            PickItem::new("theirs", &format!("Use {theirs}"))
                .description("Drops your change to this file"),
        ];
        let base = (Some(f.base.as_str()), "Last sync");
        let local = (Some(f.local.as_str()), "Local");
        let other = (Some(f.theirs.as_str()), theirs);
        match host::pick(&format!("Resolve {}", f.path), &items)?.as_deref() {
            Some("open") => {
                host::open_editor(&format!("{}/{}", slashes(&project.path), f.path), None)
            }
            Some("sides") => compare_texts(&f.path, other, local),
            Some("their-change") => compare_texts(&f.path, base, other),
            Some("local-change") => compare_texts(&f.path, base, local),
            Some("local") => self.take_side(ctx, &project, &f.path, None),
            Some("theirs") => self.take_side(ctx, &project, &f.path, Some(theirs)),
            _ => Ok(()),
        }
    }

    // ---- Forms ----

    pub fn open_form(&mut self, ctx: &Invocation, form: Form) -> Result<(), Error> {
        let id = self.new_id();
        self.panel(ctx).form = Some(Form { id, ..form });
        host::set_context("form", true)?;
        host::refresh_view("form");
        host::reveal_view("form")
    }

    fn close_form(&mut self, ctx: &Invocation) {
        self.panel(ctx).form = None;
        let _ = host::set_context("form", false);
        host::refresh_view("form");
        let _ = host::reveal_view("projects");
    }

    /// Sends a request of the open form, which waits for the answer.
    fn form_call(
        &mut self,
        ctx: &Invocation,
        message: Value,
        kind: FormReply,
        busy: &'static str,
    ) -> Result<(), Error> {
        let form = self.panel(ctx).form.as_ref().map_or(0, |f| f.id);
        self.call(
            ctx,
            message,
            Then::Form {
                root: root_of(ctx),
                form,
                kind,
            },
        )?;
        if let Some(form) = &mut self.panel(ctx).form {
            form.busy = Some(busy);
        }
        host::refresh_view("form");
        Ok(())
    }

    fn fetch(&mut self, ctx: &Invocation, input: &str) -> Result<(), Error> {
        self.form_call(
            ctx,
            json!({ "cmd": "fetch_info", "input": input }),
            FormReply::Fetch,
            "Fetching...",
        )
    }

    pub fn edit_project(&mut self, ctx: &Invocation, p: ProjectItem) -> Result<(), Error> {
        let id = p.id.clone();
        self.open_form(ctx, Form::project(Some(p)))?;
        self.fetch(ctx, &id)
    }

    pub fn edit_claspignore(&mut self, ctx: &Invocation, p: ProjectItem) -> Result<(), Error> {
        self.require("claspignore", ".claspignore")?;
        save_all()?;
        let message = json!({ "cmd": "get_claspignore", "id": p.id, "path": p.path });
        let kind = Kind::ClaspIgnore {
            project: p,
            data: None,
            entries: String::new(),
            keep: false,
        };
        self.open_form(ctx, Form::new(kind))?;
        self.form_call(
            ctx,
            message,
            FormReply::ClaspIgnore,
            "Reading .claspignore...",
        )
    }

    pub(crate) fn form_answered(
        &mut self,
        root: &str,
        form: u64,
        reply: FormReply,
        answer: Result<Value, String>,
        ctx: &Invocation,
    ) {
        let form = self
            .panels
            .get_mut(root)
            .and_then(|p| p.form.as_mut())
            .filter(|f| f.id == form);
        let answer = match answer {
            Ok(answer) => answer,
            Err(e) => {
                let title = match reply {
                    FormReply::ClaspIgnore => ".claspignore Error",
                    FormReply::Fetch => "Fetch Error",
                    FormReply::Path => return,
                    FormReply::Saved => "Save Error",
                };
                // A failed save matters even after its form was closed
                if form.is_some() || reply == FormReply::Saved {
                    if let Some(form) = form {
                        form.busy = None;
                    }
                    host::refresh_view("form");
                    fail(title, &e);
                }
                return;
            }
        };
        let Some(form) = form else { return };
        if reply != FormReply::Path {
            form.busy = None;
        }
        host::refresh_view("form");
        match (reply, &mut form.kind) {
            (FormReply::Saved, _) => self.close_form(ctx),
            (
                FormReply::ClaspIgnore,
                Kind::ClaspIgnore {
                    data,
                    entries,
                    keep,
                    ..
                },
            ) => {
                let read: ClaspIgnore = serde_json::from_value(answer).unwrap_or_default();
                *entries = read.entries.join("\n");
                *keep = read.kept_on_clone;
                *data = Some(read);
            }
            (FormReply::Fetch, Kind::Project(_)) if answer["type"] == "searched" => {
                if let Err(e) = self.pick_match(&answer, ctx)
                    && e != Error::Cancelled
                {
                    fail("Fetch Error", &e.to_string());
                }
            }
            (FormReply::Fetch, Kind::Project(p)) => {
                let mut fetched: Fetched = serde_json::from_value(answer).unwrap_or_default();
                if fetched.versions.is_empty() {
                    fetched.versions.push("latest".into());
                }
                if !fetched.versions.contains(&p.version) {
                    p.version = "latest".into();
                }
                if p.editing.is_none() {
                    p.path = fetched.suggested_path.clone();
                }
                p.title = fetched.title.clone();
                p.input = fetched.script_id.clone();
                p.fetched = Some(fetched);
            }
            (FormReply::Path, Kind::Project(p)) => {
                if let Some(path) = answer["path"].as_str() {
                    p.path = path.into();
                }
            }
            _ => {}
        }
    }

    /// Scripts found by title: adding takes one as it is, editing fetches its details.
    fn pick_match(&mut self, answer: &Value, ctx: &Invocation) -> Result<(), Error> {
        let matches: Vec<ScriptMatch> =
            serde_json::from_value(answer["matches"].clone()).unwrap_or_default();
        let Some(Form {
            kind: Kind::Project(p),
            ..
        }) = &self.panel(ctx).form
        else {
            return Ok(());
        };
        let adding = p.editing.is_none();
        let chosen = match &matches[..] {
            [] => return Err(format!("No script found with the title \"{}\".", p.input).into()),
            [one] => {
                let question = if adding {
                    "Add this project?"
                } else {
                    "Use this script?"
                };
                if !host::confirm(
                    "Script Found",
                    &format!("{}\n{}\n\n{question}", one.name, one.id),
                )? {
                    return Err(Error::Cancelled);
                }
                one
            }
            many => {
                let items: Vec<PickItem> = many
                    .iter()
                    .map(|m| PickItem::new(&m.id, &m.name).description(&m.id))
                    .collect();
                let id = host::pick("Several scripts match", &items)?.ok_or(Error::Cancelled)?;
                many.iter().find(|m| m.id == id).ok_or(Error::Cancelled)?
            }
        };
        if !adding {
            return self.fetch(ctx, &chosen.id);
        }
        // ASPM picks the folder
        let message = json!({ "cmd": "add_project", "id": chosen.id, "path": "", "version": "latest", "title": chosen.name });
        self.form_call(ctx, message, FormReply::Saved, "Adding...")
    }

    fn render_form(&self, ctx: &Invocation) -> View {
        let Some(form) = self.panels.get(&root_of(ctx)).and_then(|p| p.form.as_ref()) else {
            return View::message("Nothing is being edited.")
                .button(Button::new("cancel", "Close"));
        };
        let idle = form.busy.is_none();
        let text = |key: &str, label: &str, value: &str| {
            Field::new(key, label, FieldValue::Text(value.into()))
        };
        let many = |key: &str, label: &str, value: &str| {
            Field::new(key, label, FieldValue::Multiline(value.into()))
        };
        let check =
            |key: &str, label: &str, on: bool| Field::new(key, label, FieldValue::Checkbox(on));
        let mut buttons = Vec::new();
        let mut ready = true;
        let (title, fields) = match &form.kind {
            Kind::Settings(s) => {
                buttons.push(("reset", "Reset Default"));
                let fields = vec![
                    many(
                        "preserved",
                        "Files and folders kept on Pull (one per line)",
                        &s.preserved,
                    ),
                    check("archive", "Archive untouched scripts", s.archive),
                    text("archive_days", "Archive after (days)", &s.archive_days),
                    check("delete", "Delete from archive list", s.delete),
                    text("delete_days", "Delete after (days)", &s.delete_days),
                ];
                ("ASPM Settings".to_owned(), fields)
            }
            Kind::ClaspIgnore {
                project,
                data,
                entries,
                keep,
            } => {
                let title = format!(".claspignore - {}", project.name());
                let Some(data) = data else {
                    return View::message(form.busy.unwrap_or("Could not read .claspignore."))
                        .button(Button::new("cancel", "Close"))
                        .status(&title);
                };
                buttons.push(("reset", "Reset Default"));
                let mut fields = Vec::new();
                if !data.exists {
                    let note = "This project has no .claspignore yet: these are clasp's defaults. Saving creates it.";
                    fields.push(Field::new("note", "Note", FieldValue::label(note)));
                }
                fields.push(many("entries", "Rules (one per line)", entries));
                fields.push(check(
                    "keep",
                    "Keep .claspignore on Pull (applies to all projects)",
                    *keep,
                ));
                (title, fields)
            }
            Kind::Project(p) => {
                buttons.push(("fetch", "Fetch"));
                ready = p.fetched.is_some();
                let mut fields = vec![text("input", "Script ID, editor URL or title", &p.input)];
                if let Some(f) = &p.fetched {
                    buttons.push(("browse", "Browse..."));
                    fields.push(if p.editing.is_some() {
                        Field::new("name", "Title", FieldValue::readonly_text(&p.title, false))
                    } else {
                        text("title", "Title", &p.title)
                    });
                    let versions = FieldValue::Choice(f.versions.clone(), p.version.clone());
                    fields.push(Field::new("version", "Version", versions));
                    if let Some(d) = f.descriptions.get(&p.version).filter(|d| !d.is_empty()) {
                        fields.push(Field::new(
                            "description",
                            "Description",
                            FieldValue::readonly_text(d, true),
                        ));
                    }
                    fields.push(text("path", "Local folder", &p.path));
                }
                (
                    p.editing
                        .as_ref()
                        .map_or("Add Project".into(), |e| format!("Edit {}", e.name())),
                    fields,
                )
            }
        };
        let mut view = View::new(Body::Form(fields))
            .button(Button::new("save", "Save").enabled(idle && ready));
        for (id, label) in buttons {
            view = view.button(Button::new(id, label).enabled(idle));
        }
        let status = form
            .busy
            .map_or(title.clone(), |busy| format!("{title}: {busy}"));
        view.button(Button::new("cancel", "Cancel")).status(&status)
    }

    fn handle_form(&mut self, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        let id = match event {
            ViewEvent::Field(key, value) => return self.form_edited(&key, value, ctx),
            ViewEvent::Button(id) => id,
            _ => return Ok(()),
        };
        match (id.as_str(), &mut self.panel(ctx).form) {
            ("cancel", _) => self.close_form(ctx),
            ("save", _) => self.save_form(ctx)?,
            ("reset", _) => self.reset_form(ctx),
            (
                "fetch",
                Some(Form {
                    kind: Kind::Project(p),
                    ..
                }),
            ) => {
                let input = p.input.trim().to_owned();
                if input.is_empty() {
                    return Err("Please enter a Script ID, editor URL or title first.".into());
                }
                self.fetch(ctx, &input)?;
            }
            (
                "browse",
                Some(Form {
                    kind: Kind::Project(p),
                    ..
                }),
            ) => {
                if let Some(dir) = host::pick_directory("Local folder of the project", None)? {
                    p.path = dir.replace('/', "\\");
                    host::refresh_view("form");
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn form_edited(&mut self, key: &str, value: String, ctx: &Invocation) -> Result<(), Error> {
        let Some(form) = &mut self.panel(ctx).form else {
            return Ok(());
        };
        let id = form.id;
        let on = value == "true";
        let mut suggest = None;
        match (&mut form.kind, key) {
            (Kind::Settings(s), "preserved") => s.preserved = value,
            (Kind::Settings(s), "archive") => s.archive = on,
            (Kind::Settings(s), "archive_days") => s.archive_days = value,
            (Kind::Settings(s), "delete") => s.delete = on,
            (Kind::Settings(s), "delete_days") => s.delete_days = value,
            (Kind::ClaspIgnore { entries, .. }, "entries") => *entries = value,
            (Kind::ClaspIgnore { keep, .. }, "keep") => *keep = on,
            (Kind::Project(p), "input") => {
                // Details of another script no longer apply
                if p.input != value {
                    p.fetched = None;
                }
                p.input = value;
            }
            (Kind::Project(p), "path") => p.path = value,
            (Kind::Project(p), "title" | "version") => {
                if key == "title" {
                    p.title = value;
                } else {
                    p.version = value;
                }
                suggest =
                    Some(json!({ "cmd": "suggest_path", "title": p.title, "version": p.version }));
            }
            _ => return Ok(()),
        }
        host::refresh_view("form");
        match suggest {
            Some(message) => self.call(
                ctx,
                message,
                Then::Form {
                    root: root_of(ctx),
                    form: id,
                    kind: FormReply::Path,
                },
            ),
            None => Ok(()),
        }
    }

    fn reset_form(&mut self, ctx: &Invocation) {
        let defaults = self.state.as_ref().map(|s| Settings {
            preserved: s.default_preserved.clone(),
            auto_archive_days: s.default_auto_archive_days,
            auto_delete_archived_days: s.default_archive_delete_days,
            ..Settings::default()
        });
        match (self.panel(ctx).form.as_mut().map(|f| &mut f.kind), defaults) {
            (
                Some(Kind::ClaspIgnore {
                    data: Some(data),
                    entries,
                    ..
                }),
                _,
            ) => *entries = data.defaults.join("\n"),
            (Some(kind @ Kind::Settings(_)), Some(defaults)) => {
                *kind = Form::settings(&defaults).kind
            }
            _ => {}
        }
        host::refresh_view("form");
    }

    fn save_form(&mut self, ctx: &Invocation) -> Result<(), Error> {
        let days = |on: bool, text: &str, saved: u32, what: &str| -> Result<u32, Error> {
            match text.trim().parse::<u32>() {
                Ok(days) if days >= 1 => Ok(days),
                // Not used while its box is off
                _ if !on => Ok(saved.max(1)),
                _ => {
                    Err(format!("{what} duration must be a whole number of at least 1 day.").into())
                }
            }
        };
        let saved = self.connected(ctx)?.settings.clone();
        let Some(form) = self.panel(ctx).form.as_ref().filter(|f| f.busy.is_none()) else {
            return Ok(());
        };
        let message = match &form.kind {
            Kind::Settings(s) => {
                let settings = Settings {
                    preserved: lines(&s.preserved),
                    auto_archive_enabled: s.archive,
                    auto_archive_days: days(
                        s.archive,
                        &s.archive_days,
                        saved.auto_archive_days,
                        "Auto-archive",
                    )?,
                    auto_delete_archived_enabled: s.delete,
                    auto_delete_archived_days: days(
                        s.delete,
                        &s.delete_days,
                        saved.auto_delete_archived_days,
                        "Auto-delete archive",
                    )?,
                };
                json!({ "cmd": "save_settings", "settings": settings })
            }
            Kind::ClaspIgnore {
                project,
                data: Some(_),
                entries,
                keep,
            } => json!({
                "cmd": "save_claspignore", "id": project.id, "path": project.path,
                "entries": lines(entries), "keepOnClone": keep,
            }),
            Kind::Project(p) if p.fetched.is_some() => {
                let (id, path) = (p.input.trim(), p.path.trim());
                if path.is_empty() {
                    return Err("Choose a local folder.".into());
                }
                match &p.editing {
                    Some(old) => json!({
                        "cmd": "edit_project", "oldId": old.id, "oldPath": old.path,
                        "id": id, "path": path, "version": p.version,
                    }),
                    None => json!({
                        "cmd": "add_project", "id": id, "path": path, "version": p.version, "title": p.title,
                    }),
                }
            }
            _ => return Ok(()),
        };
        self.form_call(ctx, message, FormReply::Saved, "Saving...")
    }
}

impl Views for Main {
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        ctx: &Invocation,
    ) -> Result<View, Error> {
        match view {
            "projects" => Ok(self.render_projects(ctx)),
            "diff" => Ok(self.render_diff(ctx)),
            "form" => Ok(self.render_form(ctx)),
            _ => Err(Error::NotFound(view.into())),
        }
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        let handled = match view {
            "projects" => self.handle_projects(event, ctx),
            "diff" => self.handle_diff(event, ctx),
            "form" => self.handle_form(event, ctx),
            _ => Err(Error::NotFound(view.into())),
        };
        match handled {
            // The view would show it as an error
            Err(Error::Cancelled) => Ok(()),
            other => other,
        }
    }
}

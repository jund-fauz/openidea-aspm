//! The tool window: a page (`web/index.html`) with this window's project and its log.

use crate::model::{ProjectItem, State, age, name_from_path};
use crate::{Main, compat, fail, post, root_of};
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{Error, Invocation};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

fn button(id: &str, label: &str) -> Value {
    json!({ "id": id, "label": label })
}

/// The card of this window's project, with the buttons of the WebStorm plugin's card.
fn project_card(s: &State, p: &ProjectItem) -> Value {
    let key = format!("project:{}", p.path);
    if p.archived {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let archived = p
            .archived_at
            .or(p.last_touched)
            .map(|at| format!("  [archived {}]", age(at, now)))
            .unwrap_or_default();
        return json!({
            "key": key, "title": format!("{}{archived}", p.name()), "tip": p.path, "style": "plain archived",
            "buttons": [button("restore", "Restore"), button("delete", "Del")],
        });
    }
    let busy = s.is_busy(p);
    let running = s.running.contains(&p.id);
    let stopping = s.stopping.contains(&p.id);
    let no_versions = compat::missing(s, compat::VERSION_DIFF, "Comparing versions");
    let no_diff = compat::missing(s, compat::DIFF, "Diff");
    json!({
        "key": key, "title": p.name(), "tip": p.path,
        "buttons": [
            {
                "id": "toggle-pin",
                "label": if p.pinned { "Pinned" } else { "Pin" },
                "style": if p.pinned { "pinned" } else { "" },
                "tip": if p.pinned {
                    "Pinned to top & excluded from archive. Click to unpin."
                } else {
                    "Pin script to top & exclude from archive"
                },
            },
            {
                "id": "pull", "label": if busy { "Busy..." } else { "Pull" }, "enabled": !busy,
                "tip": "Replace local files with the code on Google (keeps the files listed in Settings)",
            },
            {
                "id": "diff", "label": "Diff", "enabled": no_diff.is_none(),
                "tip": no_diff.as_deref().unwrap_or(
                    "Compare local files with Google; Merge, Stash, Pull or Push from there",
                ),
            },
            {
                "id": "compare-versions", "label": "Versions", "enabled": no_versions.is_none(),
                "tip": no_versions.as_deref().unwrap_or(
                    "See what changed between two versions of a library, or of this project",
                ),
            },
            button("push", "Push"),
            button("run", if running { "Running..." } else { "Run" }),
            {
                "id": "stop", "label": if stopping { "Stopping..." } else { "Stop" }, "enabled": !stopping,
                "tip": if running {
                    "Stop the running function"
                } else {
                    "Stop a function running in this project's editor tab in Chrome"
                },
            },
            button("edit", "Edit"),
            {
                "id": "claspignore", "label": ".claspignore", "enabled": !busy,
                "tip": "Edit which files clasp push ignores",
            },
            {
                "id": "archive", "label": "Archive", "enabled": !busy && !p.pinned,
                "tip": if p.pinned { "Pinned scripts cannot be archived" } else { "Move to Archived section" },
            },
            button("delete", "Del"),
        ],
    })
}

impl Main {
    // ---- Projects ----

    /// ASPM's project of the window of `ctx`.
    fn shown(&self, ctx: &Invocation) -> Option<&ProjectItem> {
        let root = root_of(ctx);
        let state = self.state.as_ref()?;
        state.at(&root).or_else(|| state.containing(&root))
    }

    /// Sends the page its content and the log of `project` from line `seen` on, or all of it.
    fn show_page(&self, ctx: &Invocation, seen: Option<u64>, project: Option<&str>) {
        let news = self.log.since(seen.unwrap_or(0), project);
        let message = json!({
            "op": "page", "page": self.page(ctx),
            "log": {
                "from": seen, "reset": news.reset || seen.is_none(), "text": news.text,
                "seen": news.seen, "project": project,
            },
        });
        post("projects", &message);
    }

    /// What the tool window's page (`web/app.js`) shows in the window of `ctx`.
    fn page(&self, ctx: &Invocation) -> Value {
        let on = self.state.is_some();
        let actions: Vec<Value> = [
            ("add", "Add Project"),
            ("settings", "Settings"),
            ("refresh", "Refresh"),
        ]
        .iter()
        .map(|(id, label)| json!({ "id": id, "label": label, "enabled": on }))
        .collect();
        let Some(state) = &self.state else {
            let connecting = self.link.is_some();
            return json!({
                "status": if connecting { "ASPM: Connecting..." } else { "ASPM: Not running" },
                "tone": if connecting { "" } else { "error" },
                "launch": if connecting {
                    vec![]
                } else {
                    vec![button("open-aspm", "Open ASPM"), button("set-path", "Set Path...")]
                },
                "actions": actions,
                "banners": [],
                "card": if connecting {
                    json!({ "title": "Connecting to ASPM...", "style": "plain", "buttons": [] })
                } else {
                    json!({
                        "title": "ASPM Windows app is not running.", "style": "plain",
                        "note": "This plugin delegates all actions to the single ASPM Windows service.\nClick Open ASPM above to launch it. The connection resumes automatically.",
                        "buttons": [{
                            "id": "get-aspm", "style": "link",
                            "label": "Don't have ASPM yet? Get it from the Microsoft Store",
                        }],
                    })
                },
            });
        };
        let chrome = match (state.bridge_status.trim(), state.chrome_count) {
            ("", 0) => "Chrome: not connected".to_owned(),
            ("", n) => format!("Chrome: connected ({n})"),
            (status, _) => status.to_owned(),
        };
        let mut banners = Vec::new();
        let question = match (&self.sync, &self.push) {
            (Some(p), _) => Some((&p.title, &p.name)),
            (_, Some(p)) => Some((&p.title, &p.name)),
            _ => None,
        };
        if let Some((title, name)) = question {
            banners.push(json!({
                "text": format!("Waiting for answer: {title} ({name})"),
                "buttons": [button("answer", "Answer Prompt...")],
            }));
        }
        if let Some(text) = compat::plugin_warning(state) {
            banners.push(json!({ "text": text, "buttons": [] }));
        }
        if let Some(text) = compat::app_warning(state) {
            banners
                .push(json!({ "text": text, "buttons": [button("get-aspm", "Update ASPM...")] }));
        }
        let root = root_of(ctx);
        let card = match self.shown(ctx) {
            Some(p) => project_card(state, p),
            None => json!({
                "title": "Project ini tidak ada di list ASPM.", "style": "plain",
                "note": format!(
                    "{}\nKlik Add Project di atas untuk mendaftarkannya ke ASPM.",
                    root.replace('/', "\\")
                ),
                "buttons": [],
            }),
        };
        json!({
            "status": format!("ASPM: Connected  •  {chrome}"),
            "tone": if state.chrome_count > 0 { "ok" } else { "" },
            "launch": [],
            "actions": actions,
            "banners": banners,
            "card": card,
        })
    }

    /// A message of the tool window's page.
    fn handle_projects(&mut self, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        let ViewEvent::Message(text) = event else {
            return Ok(());
        };
        let message: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        match message["op"].as_str().unwrap_or_default() {
            "get" => {
                // The part of the log this page has, if it showed the same project
                let project = self.shown(ctx).map(|p| name_from_path(&p.path));
                let same = message["project"] == json!(project);
                let seen = message["seen"].as_u64().filter(|_| same);
                self.show_page(ctx, seen, project.as_deref());
            }
            "clear-log" => {
                let project = self.shown(ctx).map(|p| name_from_path(&p.path));
                self.log.clear(project.as_deref());
                self.show_page(ctx, None, project.as_deref());
            }
            "command" => {
                let id = message["id"].as_str().unwrap_or_default();
                match self.command(id, ctx, message["key"].as_str()) {
                    Err(e) if e != Error::Cancelled => fail("ASPM", &e.to_string()),
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl Views for Main {
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        _ctx: &Invocation,
    ) -> Result<View, Error> {
        // Every view is a web page
        Err(Error::NotFound(view.into()))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        match view {
            "projects" => self.handle_projects(event, ctx),
            _ => self.handle_dialog(view, event, ctx),
        }
    }
}

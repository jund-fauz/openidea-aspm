//! The plugin against the SDK's mock IDE, with messages shaped like those of ASPM's `app.rs`.
//! Answers are handed to the plugin directly; `tests_link` covers how they travel.

use crate::model::{ProjectItem, State, age, name_from_path};
use crate::script::{conflict, global_functions};
use crate::{Main, compat};
use openidea_plugin::language_features::LanguageFeatures;
use openidea_plugin::mock::MockHost;
use openidea_plugin::providers::Document;
use openidea_plugin::views::{ViewEvent, Views};
use openidea_plugin::{Error, Event, Plugin, ProcessOutput, WebSocketReady};
use serde_json::{Value, json};

const CAPS: [&str; 7] = [
    "project.read",
    "project.write",
    "editor.read",
    "events",
    "storage",
    "net:127.0.0.1",
    "process:powershell",
];

const COMMANDS: [&str; 2] = ["get-aspm", "push"];

struct Ide {
    /// Before the host: dropping its socket needs one.
    main: Main,
    host: MockHost,
    socket: u64,
}

fn state() -> Value {
    json!({
        "type": "state",
        "projects": [
            { "id": "S1", "path": "D:\\work\\my-app", "version": "latest", "archived": false, "archived_at": null,
              "pinned": false, "last_touched": 1 },
            { "id": "S2", "path": "D:\\work\\pinned_one", "version": "7", "archived": false, "archived_at": null,
              "pinned": true, "last_touched": null },
            { "id": "S3", "path": "D:\\work\\old", "version": "latest", "archived": true, "archived_at": 1,
              "pinned": false, "last_touched": null },
        ],
        "settings": { "preserved": [".git"], "auto_archive_enabled": true, "auto_archive_days": 14,
            "auto_delete_archived_enabled": false, "auto_delete_archived_days": 30, "project_dir": "D:\\work" },
        "cloning": [], "running": [], "stopping": [], "chromeCount": 1, "bridgeStatus": "Chrome connected",
        "defaultDir": "D:\\work", "defaultPreserved": [".git", ".idea"], "defaultAutoArchiveDays": 14,
        "defaultArchiveDeleteDays": 30, "appVersion": "2.14.0", "appPublicVersion": null,
        "features": ["pull", "diff", "sync_prompt", "stop", "claspignore", "compat", "openidea", "merge_tool", "manifest_diff",
            "version_diff"],
        "minPluginVersion": "1.9.0", "minPluginPublicVersion": "1.6.0",
        "minOpenideaPluginVersion": "0.2.0",
    })
}

impl Ide {
    fn offline(caps: &[&str]) -> Self {
        let host = MockHost::install().with_capabilities(caps);
        host.set_project_root(Some("D:/work/my-app"));
        host.set_declared_commands(&COMMANDS);
        Self {
            host,
            main: Main::default(),
            socket: 0,
        }
    }

    fn connected() -> Self {
        let mut ide = Self::offline(&CAPS);
        ide.main.connect();
        ide.socket = ide.host.websockets()[0].id;
        ide.receive(state());
        ide
    }

    fn receive(&mut self, message: Value) {
        self.host
            .push_websocket_message(self.socket, message.to_string().as_bytes())
            .unwrap();
        self.ready();
    }

    fn ready(&mut self) {
        let event = Event::WebSocketReady(WebSocketReady {
            plugin_id: "jund-fauz.aspm".into(),
            connection: self.socket,
        });
        self.main.handle_events(&[event], &self.host.invocation());
    }

    fn run(&mut self, id: &str, arg: Option<&str>) -> Result<(), Error> {
        self.main
            .run_command(id, &self.host.invocation(), arg)
            .map(|text| assert_eq!(text, None))
    }

    fn event(&mut self, view: &str, event: ViewEvent) {
        self.main
            .handle(view, event, &self.host.invocation())
            .unwrap();
    }

    fn sends(&mut self, view: &str, message: Value) {
        self.event(view, ViewEvent::Message(message.to_string()));
    }

    /// What the dialog's page draws, `null` when it is told to close.
    fn dialog(&mut self, view: &str) -> Value {
        self.sends(view, json!({ "op": "get" }));
        let (last, text) = self.host.view_messages().pop().unwrap();
        assert_eq!(last, view);
        serde_json::from_str::<Value>(&text).unwrap()["dialog"].clone()
    }

    fn act(&mut self, view: &str, id: &str, mut values: Value) {
        values["op"] = json!("act");
        values["id"] = json!(id);
        self.sends(view, values);
    }

    /// The page closed, because it was told to or because the user closed it.
    fn closed(&mut self, view: &str) {
        let event = ViewEvent::Other {
            kind: "closed".into(),
            data: "null".into(),
        };
        self.event(view, event);
    }

    fn told_to_close(&self, view: &str) -> bool {
        self.posted_to(view, "close")["op"] == "close"
    }

    /// Switches to the window of another project, which gets the event about news too.
    fn window(&mut self, root: &str) {
        self.host.set_project_root(Some(root));
        self.ready();
    }

    /// The one command on its way, without its `reqId`.
    fn sent(&self) -> Value {
        assert_eq!(self.main.calls.len(), 1);
        let mut message = self.main.calls[0].message.clone();
        assert_eq!(
            message.as_object_mut().unwrap().remove("reqId"),
            Some(json!(self.main.calls[0].id))
        );
        assert!(
            self.host.timers().contains_key(&self.main.calls[0].id),
            "nothing looks for the answer"
        );
        message
    }

    /// Answers the one command on its way.
    fn reply(&mut self, answer: Result<Value, &str>) {
        assert_eq!(self.main.calls.len(), 1);
        let then = self.main.calls.remove(0).then;
        self.main
            .answered(then, answer.map_err(Into::into), &self.host.invocation());
    }

    fn ok(&mut self) {
        self.reply(Ok(
            json!({ "type": "cmd_result", "ok": true, "error": null }),
        ));
    }

    /// What the page of `view` last got with `op`.
    fn posted_to(&self, view: &str, op: &str) -> Value {
        self.host
            .view_messages()
            .iter()
            .rev()
            .filter(|(v, _)| v == view)
            .map(|(_, text)| serde_json::from_str::<Value>(text).unwrap())
            .find(|m| m["op"] == op)
            .unwrap_or_default()
    }

    fn posted(&self, op: &str) -> Value {
        self.posted_to("projects", op)
    }

    fn page_sends(&mut self, message: Value) {
        self.sends("projects", message);
    }

    /// The log a page gets that has shown `seen` of `project`.
    fn log(&mut self, seen: Value, project: &str) -> Value {
        self.page_sends(json!({ "op": "get", "seen": seen, "project": project }));
        self.posted("page")["log"].clone()
    }

    fn page(&mut self) -> Value {
        self.page_sends(json!({ "op": "get" }));
        self.posted("page")["page"].clone()
    }

    /// The labels of the project card's buttons, those that can't be clicked in brackets.
    fn card(&mut self) -> Vec<String> {
        let page = self.page();
        let label = |b: &Value| {
            let label = b["label"].as_str().unwrap();
            if b["enabled"] == false {
                format!("[{label}]")
            } else {
                label.to_owned()
            }
        };
        page["card"]["buttons"]
            .as_array()
            .unwrap()
            .iter()
            .map(label)
            .collect()
    }

    fn errors(&self) -> Vec<String> {
        self.host
            .message_calls()
            .into_iter()
            .map(|m| format!("{m:?}"))
            .collect()
    }
}

fn text(e: Result<(), Error>) -> String {
    e.unwrap_err().to_string()
}

const MINE: &str = "project:D:\\work\\my-app";

// ---- Model, versions, scripts ----

#[test]
fn names_paths_and_ages_match_aspm() {
    assert_eq!(name_from_path("D:\\work\\my-app_v2x\\"), "My App V2X");
    assert_eq!(age(0, 86_399), "<1d ago");
    assert_eq!(age(0, 86_400 * 3), "3d ago");
    let p = ProjectItem {
        path: "D:\\Work\\App".into(),
        version: "3".into(),
        ..Default::default()
    };
    assert_eq!(p.name(), "App (v3)");
    assert_eq!(
        p.relative("d:/work/app/src/Main.js").as_deref(),
        Some("src/Main.js")
    );
    assert_eq!(p.relative("D:/work/app2/Main.js"), None);
    let nested = ProjectItem {
        path: "D:\\Work\\App\\sub".into(),
        ..Default::default()
    };
    let s = State {
        projects: vec![p, nested.clone()],
        ..Default::default()
    };
    assert_eq!(s.containing("D:/work/app/sub/a.js"), Some(&nested));
}

#[test]
fn versions_compare_like_the_webstorm_plugin() {
    assert!(compat::is_older(None, "2.8.0"));
    assert!(compat::is_older(Some("2.8"), "2.8.1"));
    assert!(!compat::is_older(Some("v2.10.0"), "2.9.0"));
    let mut s: State = serde_json::from_value(state()).unwrap();
    assert_eq!(compat::app_warning(&s), None);
    assert_eq!(compat::plugin_warning(&s), None);
    s.min_openidea_plugin_version = Some("99.0.0".into());
    assert!(compat::plugin_warning(&s).is_some());
    // An app from before the handshake
    let old = State::default();
    assert!(compat::app_warning(&old).unwrap().contains("(2.5.0)"));
    assert_eq!(
        compat::missing(&old, compat::DIFF, "Diff").unwrap(),
        "Diff needs ASPM desktop app 2.5.0 or newer. Update ASPM from the Microsoft Store."
    );
}

#[test]
fn only_runnable_global_functions_are_found() {
    let source = r#"
// function comment() {}
/* function block() {} */
const text = "function string() {}", re = /function regex\(\) {/;
const tpl = `function template() { ${ { a: "}" }.a } }`;
function onOpen(e) { function inner() {} }
async function load() {}
function* walk() {}
function private_() {}
const expr = function named() {};
class A { function() {} }
if (x) { function nested() {} }
let ratio = a / b; function afterDivision() {}
let last = 1
function noSemicolon({ a, b } = {}) {}
export function exported(): void {}
declare function declared(): void;
function overload(a: string): void
function overload(a: any) {}
"#;
    let names: Vec<&str> = global_functions(source)
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    assert_eq!(
        names,
        [
            "onOpen",
            "load",
            "walk",
            "afterDivision",
            "noSemicolon",
            "exported",
            "overload"
        ]
    );
    // Unfinished code while typing
    for broken in [
        "function",
        "function f(",
        "function f() {",
        "`${",
        "'",
        "/",
        "/*",
        "function é() {}",
    ] {
        global_functions(broken);
    }
}

#[test]
fn conflict_markers_need_their_order() {
    let text = "a\r\n<<<<<<< LOCAL\r\nb\r\n=======\r\nc\r\n>>>>>>> STASH\r\n";
    assert_eq!(conflict(text), Some((1, "Stash")));
    assert_eq!(
        conflict(&text.replace("STASH", "REMOTE")),
        Some((1, "Google"))
    );
    assert_eq!(conflict("=======\n<<<<<<< a\n>>>>>>> b\n"), None);
}

// ---- Connection ----

#[test]
fn it_introduces_itself_as_openidea() {
    let ide = Ide::connected();
    let socket = &ide.host.websockets()[0];
    assert_eq!(socket.request.url, "wss://127.0.0.1:47821");
    assert_eq!(
        socket.request.headers,
        [
            ("X-ASPM-Client".to_owned(), "openidea".to_owned()),
            (
                "X-ASPM-Client-Version".into(),
                env!("CARGO_PKG_VERSION").into()
            ),
        ]
    );
}

#[test]
fn an_app_without_openidea_support_is_named_and_gets_no_commands() {
    let mut ide = Ide::offline(&CAPS);
    // As after two refused attempts
    ide.main.failures = 2;
    ide.main.connect();
    let first = ide.host.websockets().remove(0);
    assert_eq!(first.request.headers[0].1, "webstorm");
    ide.socket = first.id;
    let mut old = state();
    old["appVersion"] = json!("2.12.1");
    old["features"] = json!(["pull", "diff"]);
    ide.receive(old);
    assert_eq!(ide.page()["banners"][0]["buttons"][0]["id"], "get-aspm");
    let refused = text(ide.run("push", None));
    assert!(
        refused.contains("2.13.0 or newer (running 2.12.1)"),
        "{refused}"
    );
    assert!(ide.main.calls.is_empty());

    // Updated meanwhile: it connects again as itself
    ide.receive(state());
    let sockets = ide.host.websockets();
    assert_eq!(sockets.last().unwrap().request.headers[0].1, "openidea");
}

#[test]
fn a_command_travels_over_the_socket_and_its_answer_finds_it() {
    let mut ide = Ide::connected();
    ide.run("push", None).unwrap();
    let id = ide.main.calls[0].id.clone();
    let sent: Value = serde_json::from_slice(&ide.host.websockets()[0].sent[0]).unwrap();
    assert_eq!((&sent["cmd"], &sent["reqId"]), (&json!("push"), &json!(id)));

    let tick = |ide: &mut Ide| {
        let event = ide
            .host
            .fire_timer(&id)
            .expect("nothing looks for the answer");
        ide.main.handle_events(&[event], &ide.host.invocation());
    };
    ide.receive(json!({ "type": "cmd_result", "reqId": "call-99", "ok": true }));
    tick(&mut ide);
    assert_eq!(ide.main.calls.len(), 1);
    ide.receive(json!({ "type": "cmd_result", "reqId": id, "ok": false, "error": "Busy" }));
    tick(&mut ide);
    assert!(ide.main.calls.is_empty());
    assert!(ide.errors()[0].contains("Busy"));
}

#[test]
fn a_command_ends_when_the_connection_or_the_time_does() {
    for lost in [true, false] {
        let mut ide = Ide::connected();
        ide.run("push", None).unwrap();
        let id = ide.main.calls[0].id.clone();
        if lost {
            ide.host.close_websocket(ide.socket).unwrap();
            ide.ready();
        }
        let mut ticks = 0;
        while let Some(event) = ide.host.fire_timer(&id) {
            ide.main.handle_events(&[event], &ide.host.invocation());
            ticks += 1;
        }
        assert_eq!(ticks, if lost { 1 } else { 120 });
        let why = if lost { "was lost" } else { "in time" };
        assert!(ide.errors()[0].contains(why));
    }
}

#[test]
fn a_lost_connection_is_shown_and_tried_again() {
    let mut ide = Ide::connected();
    ide.host.close_websocket(ide.socket).unwrap();
    ide.ready();
    let page = ide.page();
    assert_eq!(page["status"], "ASPM: Not running");
    assert_eq!(page["launch"][0]["id"], "open-aspm");
    assert_eq!(page["actions"][0]["enabled"], false);
    let event = ide.host.fire_timer("reconnect").expect("no retry");
    ide.main.handle_events(&[event], &ide.host.invocation());
    ide.socket = ide.host.websockets().last().unwrap().id;
    ide.receive(state());
    assert_eq!(
        ide.posted("changed")["op"],
        "changed",
        "the page isn't told"
    );
    let page = ide.page();
    assert_eq!(page["status"], "ASPM: Connected  •  Chrome connected");
    assert_eq!(page["tone"], "ok");
}

#[test]
fn every_window_gets_the_log_of_its_project() {
    let mut ide = Ide::connected();
    ide.receive(json!({ "type": "log_snapshot",
        "text": "[2026-12-23 14:00:01] > Pushing My App...\n[2026-12-23 14:00:02] > Pushing Pinned One...\n" }));
    let first = ide.log(Value::Null, "");
    assert_eq!(first["reset"], true);
    assert_eq!(first["text"], "[2026-12-23 14:00:01] > Pushing My App...\n");
    assert_eq!(first["project"], "My App");

    // The window of the other project reads the message first
    ide.host.set_project_root(Some("D:/work/pinned_one"));
    ide.receive(
        json!({ "type": "log", "line": "[2026-12-23 14:00:03] SUCCESS: My App pushed.\n" }),
    );
    let other = ide.log(Value::Null, "");
    assert_eq!(
        other["text"],
        "[2026-12-23 14:00:02] > Pushing Pinned One...\n"
    );
    let told = |ide: &Ide| {
        let all = ide.host.view_messages();
        all.iter()
            .filter(|(v, m)| v == "projects" && m.contains("changed"))
            .count()
    };
    let before = told(&ide);
    ide.window("D:/work/my-app");
    assert_eq!(told(&ide), before + 1, "this window's page isn't told");
    let news = ide.log(first["seen"].clone(), "My App");
    assert_eq!(news["reset"], false);
    assert_eq!(news["from"], first["seen"]);
    assert_eq!(
        news["text"],
        "[2026-12-23 14:00:03] SUCCESS: My App pushed.\n"
    );

    ide.page_sends(json!({ "op": "clear-log" }));
    assert_eq!(ide.posted("page")["log"]["text"], "");
    ide.host.set_project_root(Some("D:/work/pinned_one"));
    assert_ne!(ide.log(Value::Null, "")["text"], "");
    ide.host.set_project_root(Some("D:/elsewhere"));
    assert_eq!(ide.log(Value::Null, "")["text"], "");
}

#[test]
fn an_old_app_is_reported_once() {
    let mut ide = Ide::connected();
    let mut old = state();
    old["appVersion"] = json!("2.7.0");
    ide.receive(old.clone());
    ide.receive(old);
    assert_eq!(ide.host.notifications_with_actions().len(), 1);
    assert_eq!(ide.page()["banners"][0]["buttons"][0]["id"], "get-aspm");
}

// ---- Projects ----

#[test]
fn the_page_shows_the_card_of_this_window() {
    let mut ide = Ide::connected();
    assert_eq!(ide.page()["card"]["title"], "My App");
    let all = [
        "Pin",
        "Pull",
        "Diff",
        "Versions",
        "Push",
        "Run",
        "Stop",
        "Edit",
        ".claspignore",
        "Archive",
        "Del",
    ];
    assert_eq!(ide.card(), all);

    let mut busy = state();
    busy["cloning"] = json!(["D:\\work\\my-app"]);
    busy["running"] = json!(["S1"]);
    busy["stopping"] = json!(["S1"]);
    busy["features"] = json!(["openidea"]);
    ide.receive(busy);
    assert_eq!(
        ide.card(),
        [
            "Pin",
            "[Busy...]",
            "[Diff]",
            "[Versions]",
            "Push",
            "Running...",
            "[Stopping...]",
            "Edit",
            "[.claspignore]",
            "[Archive]",
            "Del"
        ]
    );
    ide.receive(state());

    ide.host.set_project_root(Some("D:/work/pinned_one"));
    assert_eq!(ide.page()["card"]["title"], "Pinned One (v7)");
    assert_eq!(ide.card()[0], "Pinned");
    assert_eq!(ide.card()[9], "[Archive]");
    ide.host.set_project_root(Some("D:/work/old"));
    assert_eq!(ide.card(), ["Restore", "Del"]);
    ide.host.set_project_root(Some("D:/elsewhere"));
    assert!(
        ide.page()["card"]["note"]
            .as_str()
            .unwrap()
            .starts_with("D:\\elsewhere\n")
    );
}

#[test]
fn commands_act_on_the_current_or_the_given_project() {
    let mut ide = Ide::connected();
    ide.run("push", None).unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "push", "id": "S1", "path": "D:\\work\\my-app" })
    );
    ide.ok();
    assert_eq!(ide.errors().len(), 0);
    ide.run("toggle-pin", Some("pinned:D:\\work\\pinned_one"))
        .unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "toggle_pin", "id": "S2", "path": "D:\\work\\pinned_one" })
    );
    ide.reply(Err("Nope."));
    assert!(ide.errors()[0].contains("Pin Error") && ide.errors()[0].contains("Nope."));
    assert!(
        text(ide.run("archive", Some("pinned:D:\\work\\pinned_one"))).contains("can't be archived")
    );
}

#[test]
fn the_buttons_of_the_page_run_commands() {
    let mut ide = Ide::connected();
    let key = ide.page()["card"]["key"].clone();
    assert_eq!(key, MINE);
    ide.page_sends(json!({ "op": "command", "id": "push", "key": key }));
    assert_eq!(ide.sent()["id"], "S1");
    ide.ok();
    ide.page_sends(json!({ "op": "command", "id": "push", "key": "project:D:\\gone" }));
    assert!(ide.errors()[0].contains("Project Not Found"));
}

#[test]
fn deleting_asks_first() {
    let mut ide = Ide::connected();
    ide.host.answer_next_prompt(None);
    assert_eq!(ide.run("delete", None), Err(Error::Cancelled));
    assert!(ide.main.calls.is_empty());
    ide.host.answer_next_prompt(Some(&["true"]));
    ide.run("delete", None).unwrap();
    assert_eq!(ide.sent()["cmd"], "delete");
}

#[test]
fn an_unknown_folder_and_a_missing_app_are_explained() {
    let mut ide = Ide::connected();
    ide.host.set_project_root(Some("D:/elsewhere"));
    assert!(text(ide.run("push", None)).contains("Project Not Found in ASPM"));
    drop(ide);

    let mut ide = Ide::offline(&CAPS);
    ide.main.connect();
    assert!(text(ide.run("push", None)).contains("Connecting to ASPM"));
}

#[test]
fn a_missing_app_is_opened_or_located() {
    // The mock connects to anything it may: without the permission it stands for a closed app
    let mut ide = Ide::offline(&[
        "project.read",
        "editor.read",
        "events",
        "storage",
        "process:powershell",
    ]);
    ide.host.answer_next_prompt(None);
    assert_eq!(ide.run("push", None), Err(Error::Cancelled));
    assert!(ide.host.process_runs().is_empty());

    ide.host.on_process("powershell", |_, _| {
        Ok(ProcessOutput {
            status: Some(3),
            ..Default::default()
        })
    });
    ide.run("open-aspm", None).unwrap();
    assert_eq!(ide.dialog("launcher")["buttons"][1]["id"], "locate");
    ide.act("launcher", "store", json!({}));
    assert_eq!(ide.host.opened_urls(), [crate::STORE_URL]);

    ide.host.answer_next_prompt(Some(&["D:/apps/aspm.exe"]));
    ide.run("set-path", None).unwrap();
    ide.host.on_process("powershell", |_, _| {
        Ok(ProcessOutput {
            status: Some(0),
            ..Default::default()
        })
    });
    ide.run("open-aspm", None).unwrap();
    assert_eq!(ide.host.storage()["exe"], "D:/apps/aspm.exe");
    assert_eq!(ide.host.timers()["reconnect"], 2_000);
}

#[test]
fn unsaved_files_stop_a_push_unless_the_ide_may_save_them() {
    let mut ide = Ide::connected();
    ide.host
        .open_editor("D:/work/my-app/a.js", "javascript", "a", &[]);
    ide.host.type_in_editor("b");
    assert!(text(ide.run("push", None)).contains("Save your files first"));
    assert!(ide.main.calls.is_empty());
}

#[test]
fn pull_falls_back_to_its_old_name() {
    let mut ide = Ide::connected();
    ide.run("pull", None).unwrap();
    assert_eq!(ide.sent()["cmd"], "pull");
    ide.reply(Ok(
        json!({ "type": "cmd_result", "ok": false, "error": "Unknown command." }),
    ));
    assert_eq!(ide.sent()["cmd"], "clone");
}

// ---- Questions ----

fn sync_prompt() -> Value {
    json!({ "type": "sync_prompt", "kind": "remote_changed", "name": "My App", "title": "Newer Code on Google",
        "question": "Merge first?", "primary": "Merge", "secondary": "Force Push", "files": ["a.js"] })
}

fn manifest_prompt() -> Value {
    json!({ "type": "push_prompt", "name": "My App", "projectPath": "D:\\work\\my-app",
        "kind": "manifest_overwrite", "title": "Overwrite", "question": "timeZone differs.", "url": null,
        "manifest": { "path": "appsscript.json", "localText": "{\r\n}\r\n", "remoteText": "{1\n}\n", "baseText": null } })
}

#[test]
fn a_question_opens_by_itself_in_the_window_of_its_project() {
    let mut ide = Ide::connected();
    ide.host.add_project("D:/work/my-app");
    // Another window reads the message
    ide.host.set_project_root(Some("D:/work/pinned_one"));
    ide.receive(sync_prompt());
    assert!(ide.host.revealed_views().is_empty());
    ide.window("D:/work/my-app");
    ide.window("D:/work/my-app");
    assert_eq!(ide.host.revealed_views(), ["question"], "once");
    let shown = ide.dialog("question");
    assert_eq!(shown["title"], "Newer Code on Google");
    assert_eq!(
        (&shown["buttons"][0]["label"], &shown["cancel"]),
        (&json!("Merge"), &json!("Cancel"))
    );
    let banner = ide.page()["banners"][0].clone();
    assert_eq!(
        banner["text"],
        "Waiting for answer: Newer Code on Google (My App)"
    );

    ide.act("question", "secondary", json!({}));
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "sync_prompt_answer", "answer": "secondary" })
    );
    assert!(ide.told_to_close("question"));
    ide.closed("question");
    assert_eq!(ide.main.calls.len(), 1, "closing answered again");
}

#[test]
fn a_question_without_a_window_opens_in_this_one_and_closing_cancels() {
    let mut ide = Ide::connected();
    ide.host.set_project_root(Some("D:/elsewhere"));
    ide.receive(sync_prompt());
    assert_eq!(ide.host.revealed_views(), ["question"]);
    ide.closed("question");
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "sync_prompt_answer", "answer": "cancel" })
    );
}

#[test]
fn a_question_answered_elsewhere_closes_and_a_newer_one_still_shows() {
    let mut ide = Ide::connected();
    ide.receive(sync_prompt());
    ide.receive(json!({ "type": "sync_prompt_cleared" }));
    assert!(ide.told_to_close("question"));
    // It arrives before the page is gone
    let mut next = sync_prompt();
    next["question"] = json!("Another one?");
    ide.receive(next);
    assert_eq!(ide.host.revealed_views().len(), 1);
    ide.closed("question");
    assert_eq!(
        ide.host.revealed_views().len(),
        2,
        "the newer question is lost"
    );
    assert!(ide.main.calls.is_empty(), "nobody answered it");
    assert_eq!(ide.dialog("question")["question"], "Another one?");
}

#[test]
fn a_push_question_offers_its_page() {
    let mut ide = Ide::connected();
    let url = "https://script.google.com/home/usersettings";
    ide.receive(json!({ "type": "push_prompt", "name": "My App", "kind": "enable_api", "title": "Enable API",
        "question": "Turn it on?", "url": url }));
    let shown = ide.dialog("question");
    assert_eq!(shown["buttons"][0]["label"], "Retry Push");
    assert_eq!(
        shown["link"]["label"],
        format!("Open Apps Script Settings ({url})")
    );
    ide.act("question", "url", json!({}));
    assert_eq!(ide.host.opened_urls(), [url]);
    assert!(!ide.told_to_close("question"));
    ide.act("question", "yes", json!({}));
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "push_prompt_answer", "answer": true })
    );
}

#[test]
fn a_manifest_question_shows_both_sides_and_sends_the_edited_one() {
    let mut ide = Ide::connected();
    ide.host.add_file("appsscript.json", "{\r\n}\r\n");
    ide.receive(manifest_prompt());
    assert_eq!(ide.host.revealed_views(), ["manifest"]);
    let shown = ide.dialog("manifest");
    assert_eq!(shown["diff"]["editable"], true);
    assert_eq!(
        shown["diff"]["blocks"][0],
        json!({ "kind": "right", "left": "{1\n", "base": "{1\n", "right": "{\n" })
    );
    ide.act("manifest", "yes", json!({ "text": "{2\n}\n" }));
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "push_prompt_answer", "answer": true })
    );
    let project = ide.host.invocation().project().unwrap();
    assert_eq!(project.read_file("appsscript.json").unwrap(), "{2\r\n}\r\n");
    drop(project);
    ide.ok();
    ide.closed("manifest");

    ide.receive(json!({ "type": "push_prompt_cleared" }));
    ide.receive(manifest_prompt());
    ide.act("manifest", "use_remote", json!({ "text": "{3\n}\n" }));
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "push_prompt_answer", "answer": false, "choice": "use_remote" })
    );
    ide.ok();
    ide.closed("manifest");

    // An ASPM that can't compare yet
    let mut old = state();
    old["features"] = json!(["openidea"]);
    ide.receive(old);
    let mut prompt = manifest_prompt();
    prompt["manifest"] = Value::Null;
    ide.receive(prompt);
    let hint = ide.dialog("question")["hint"].to_string();
    assert!(hint.contains("2.14.0 or newer"), "{hint}");
}

// ---- Run ----

#[test]
fn the_run_dialog_lists_functions_and_checks_the_name() {
    let mut ide = Ide::connected();
    ide.run("run", None).unwrap();
    assert_eq!(ide.sent()["cmd"], "list_functions");
    ide.reply(Ok(
        json!({ "type": "functions", "functions": [["main", "src/Code"], ["other", "B"]] }),
    ));
    assert_eq!(ide.host.revealed_views(), ["run"]);
    assert_eq!(ide.dialog("run")["functions"][1], json!(["other", "B"]));
    ide.act(
        "run",
        "run",
        json!({ "name": "1x", "push": false, "reload": true }),
    );
    assert!(ide.errors()[0].contains("Enter a valid function name."));
    assert!(!ide.told_to_close("run"));
    ide.act(
        "run",
        "run",
        json!({ "name": " main ", "push": false, "reload": true }),
    );
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "run", "id": "S1", "path": "D:\\work\\my-app", "functionName": "main",
            "fileHint": "src/Code", "reload": true, "pushFirst": false })
    );
    assert!(ide.told_to_close("run"));
}

#[test]
fn the_gutter_pushes_and_runs() {
    let mut ide = Ide::connected();
    let doc = |path: &str| Document {
        path: path.into(),
        language: "javascript".into(),
        version: 1,
        text: "\nfunction main() {}\n".into(),
    };
    assert!(
        ide.main
            .gutter_actions(&doc("D:/work/my-app/src/Code.js"))
            .is_empty(),
        "no .clasp.json"
    );
    ide.host.add_file(".clasp.json", "{}");
    assert!(
        ide.main
            .gutter_actions(&doc("D:/work/my-app/node_modules/x/a.js"))
            .is_empty()
    );
    assert!(
        ide.main
            .gutter_actions(&doc("D:/work/my-app/types.d.ts"))
            .is_empty()
    );
    let actions = ide.main.gutter_actions(&doc("D:/work/my-app/src/Code.js"));
    assert_eq!(actions.len(), 1);
    assert_eq!(
        (actions[0].line, actions[0].tooltip.as_str()),
        (1, "Push & Run 'main' in Apps Script")
    );
    ide.run(&actions[0].command, actions[0].argument.as_deref())
        .unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "run", "id": "S1", "path": "D:\\work\\my-app", "functionName": "main",
            "fileHint": "src/Code", "reload": true, "pushFirst": true })
    );
}

// ---- Diff ----

fn diff() -> Value {
    json!({ "type": "diff", "hasBase": true, "stashCount": 1, "stashLabel": "yesterday",
        "merge": null, "files": [
            { "path": "a.js", "summary": "modified", "local": "modified", "remote": null,
              "localText": "mine", "remoteText": "theirs", "baseText": "theirs" },
            { "path": "new.js", "summary": "only local", "local": "added", "remote": null,
              "localText": "new", "remoteText": null, "baseText": null } ] })
}

fn merging() -> Value {
    let mut merging = diff();
    merging["merge"] = json!({ "theirsLabel": "REMOTE", "files": [
        { "path": "a.js", "base": "a\nb\n", "local": "a\nl\n", "theirs": "a\nt\n" }] });
    merging
}

const CONFLICTED: &str = "a\r\n<<<<<<< LOCAL\r\nl\r\n=======\r\nt\r\n>>>>>>> REMOTE\r\n";

#[test]
fn a_comparison_offers_what_aspm_can_do_and_opens_files() {
    let mut ide = Ide::connected();
    ide.run("diff", None).unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "diff", "id": "S1", "path": "D:\\work\\my-app" })
    );
    assert_eq!(ide.host.revealed_views(), ["diff"]);
    assert_eq!(ide.dialog("diff")["empty"], "Loading...");
    ide.reply(Ok(diff()));
    let shown = ide.dialog("diff");
    assert_eq!(shown["title"], "Diff - My App");
    let on = ["ready", "merge_on", "local_on", "stashes"].map(|k| shown[k].clone());
    assert_eq!(on, [json!(true), json!(false), json!(true), json!(1)]);
    ide.act("diff", "show", json!({ "file": "new.js" }));
    let (opened, name) = ide.host.opened_diffs().remove(0);
    assert_eq!(
        (opened.left, opened.right.as_deref(), name.as_deref()),
        (None, Some("new"), Some("new.js"))
    );

    ide.host.answer_next_prompt(None);
    ide.act("diff", "discard", json!({}));
    assert!(ide.main.calls.is_empty(), "not confirmed");
    ide.act("diff", "stash", json!({}));
    assert_eq!(ide.sent()["cmd"], "stash");
    assert_eq!(ide.dialog("diff")["ready"], false);
    ide.ok();
    assert!(ide.main.calls.is_empty(), "it only started");

    // Another window reads that it is done
    ide.host.set_project_root(Some("D:/work/old"));
    ide.receive(json!({ "type": "sync_changed", "path": "d:/work/my-app" }));
    assert!(ide.main.calls.is_empty());
    ide.window("D:/work/my-app");
    assert_eq!(ide.sent()["cmd"], "diff");
    let shown = ide.dialog("diff");
    assert_eq!(
        (&shown["files"], &shown["empty"]),
        (&json!([]), &json!("Loading...")),
        "not the files of the last comparison"
    );
    ide.reply(Ok(
        json!({ "type": "diff", "error": "clasp isn't logged in" }),
    ));
    let shown = ide.dialog("diff");
    assert_eq!(
        (&shown["status"], &shown["error"]),
        (&json!("clasp isn't logged in"), &json!(true))
    );
}

#[test]
fn a_merge_with_conflicts_opens_the_merge_dialog() {
    let mut ide = Ide::connected();
    ide.host.add_file("a.js", CONFLICTED);
    ide.run("diff", None).unwrap();
    ide.reply(Ok(merging()));
    assert_eq!(ide.host.revealed_views(), ["diff"], "it was there before");
    ide.act("diff", "merge", json!({}));
    ide.ok();
    ide.receive(json!({ "type": "sync_changed", "path": "D:\\work\\my-app" }));
    ide.reply(Ok(merging()));
    assert_eq!(ide.host.revealed_views(), ["diff", "merge"]);
    let shown = ide.dialog("merge");
    assert_eq!(shown["title"], "Merge a.js");
    assert_eq!(
        shown["blocks"][1],
        json!({ "kind": "conflict", "left": "l\n", "base": "b\n", "right": "t\n" })
    );
    ide.act("merge", "apply", json!({ "text": "a\nl\nt\n" }));
    let project = ide.host.invocation().project().unwrap();
    assert_eq!(project.read_file("a.js").unwrap(), "a\r\nl\r\nt\r\n");
    drop(project);
    assert!(ide.told_to_close("merge"));
    assert_eq!(ide.sent()["cmd"], "diff", "compares again");
}

#[test]
fn conflicts_left_by_a_push_open_the_dialogs_too() {
    let mut ide = Ide::connected();
    ide.host.add_file("a.js", CONFLICTED);
    let line = "[2026-12-23 15:10:42] CONFLICT: My App: a.js\n";
    ide.receive(json!({ "type": "log_snapshot", "text": line }));
    assert!(ide.host.revealed_views().is_empty(), "an old conflict");
    ide.host.set_project_root(Some("D:/work/old"));
    ide.receive(json!({ "type": "log", "line": line }));
    assert!(ide.host.revealed_views().is_empty(), "another project");
    ide.window("D:/work/my-app");
    ide.reply(Ok(merging()));
    assert_eq!(ide.host.revealed_views(), ["diff", "merge"]);
}

#[test]
fn a_conflict_is_resolved_from_the_editor() {
    let mut ide = Ide::connected();
    ide.host.add_file("a.js", CONFLICTED);
    let doc = Document {
        path: "D:/work/my-app/a.js".into(),
        language: "javascript".into(),
        version: 1,
        text: CONFLICTED.into(),
    };
    let lenses = ide.main.code_lenses(&doc);
    let commands: Vec<_> = lenses.iter().map(|l| l.command.as_str()).collect();
    assert_eq!(
        commands,
        [
            "resolve",
            "use-local",
            "use-theirs",
            "abort-merge",
            "file-diff"
        ]
    );
    assert_eq!(lenses[2].title, "Use Google");
    let arg = lenses[0].argument.clone();

    ide.run("resolve", arg.as_deref()).unwrap();
    ide.reply(Ok(merging()));
    assert_eq!(ide.host.revealed_views(), ["merge"]);
    ide.run("resolve", arg.as_deref()).unwrap();
    ide.reply(Ok(diff()));
    assert!(ide.errors()[0].contains("no unfinished merge for a.js"));

    ide.host.answer_next_prompt(Some(&["true"]));
    ide.run("use-theirs", arg.as_deref()).unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "use_remote", "id": "S1", "path": "D:\\work\\my-app", "file": "a.js" })
    );
    ide.ok();
    ide.host.answer_next_prompt(Some(&["true"]));
    ide.run("abort-merge", arg.as_deref()).unwrap();
    assert_eq!(ide.sent()["cmd"], "abort_merge");
    ide.ok();

    // Saving the conflicted file, and only that one, compares again
    ide.run("diff", None).unwrap();
    ide.reply(Ok(merging()));
    for (file, calls) in [("other.js", 0), ("a.js", 1)] {
        let event = Event::FileSaved(format!("D:/work/my-app/{file}"));
        ide.main.handle_events(&[event], &ide.host.invocation());
        assert_eq!(ide.main.calls.len(), calls);
    }
}

// ---- Forms ----

#[test]
fn settings_are_checked_and_saved() {
    let mut ide = Ide::connected();
    ide.run("settings", None).unwrap();
    let shown = ide.dialog("settings");
    assert_eq!(shown["settings"]["preserved"], json!([".git"]));
    assert_eq!(shown["defaults"]["preserved"], json!([".git", ".idea"]));
    // The second number is unused while its box is off
    let mut values = json!({ "preserved": [".git", "notes"], "archive": true, "archive_days": "0",
        "delete": false, "delete_days": "x" });
    ide.act("settings", "save", values.clone());
    assert!(ide.errors()[0].contains("Auto-archive duration must be a whole number"));
    values["archive_days"] = json!("21");
    ide.act("settings", "save", values);
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "save_settings", "settings": { "preserved": [".git", "notes"], "auto_archive_enabled": true,
            "auto_archive_days": 21, "auto_delete_archived_enabled": false, "auto_delete_archived_days": 30 } })
    );
    ide.reply(Err("Refused."));
    assert!(ide.errors()[1].contains("Refused."));
    assert_eq!(ide.posted_to("settings", "idle")["op"], "idle");
    assert!(!ide.told_to_close("settings"), "still open");
}

#[test]
fn claspignore_is_read_edited_and_saved() {
    let mut ide = Ide::connected();
    ide.run("claspignore", None).unwrap();
    assert_eq!(ide.sent()["cmd"], "get_claspignore");
    ide.reply(Ok(
        json!({ "type": "claspignore", "exists": false, "entries": ["**/**"], "defaults": ["**/**"],
        "keptOnClone": false }),
    ));
    assert_eq!(ide.dialog("claspignore")["exists"], false);
    ide.act(
        "claspignore",
        "save",
        json!({ "entries": ["**/**", "!*.js"], "keep": true }),
    );
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "save_claspignore", "id": "S1", "path": "D:\\work\\my-app",
            "entries": ["**/**", "!*.js"], "keepOnClone": true })
    );
    ide.ok();
    assert!(ide.told_to_close("claspignore"));
}

fn fetched() -> Value {
    json!({ "type": "fetched", "scriptId": "NEW", "title": "Report", "versions": ["latest", "2", "1"],
        "descriptions": { "2": "second" }, "suggestedPath": "D:\\work\\report" })
}

#[test]
fn a_project_is_added_by_id() {
    let mut ide = Ide::connected();
    ide.run("add", None).unwrap();
    assert_eq!(ide.host.revealed_views(), ["add-project"]);
    assert_eq!(ide.dialog("add-project")["details"], Value::Null);
    ide.act(
        "add-project",
        "fetch",
        json!({ "input": " https://script.google.com/d/NEW/edit " }),
    );
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "fetch_info", "input": "https://script.google.com/d/NEW/edit" })
    );
    ide.reply(Ok(fetched()));
    let shown = ide.dialog("add-project");
    assert_eq!(
        (&shown["input"], &shown["busy"]),
        (&json!("NEW"), &json!(false))
    );
    assert_eq!(shown["details"]["path"], "D:\\work\\report");
    ide.act(
        "add-project",
        "suggest",
        json!({ "title": "Report", "version": "2" }),
    );
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "suggest_path", "title": "Report", "version": "2" })
    );
    ide.reply(Ok(
        json!({ "type": "suggested_path", "path": "D:\\work\\report-v2" }),
    ));
    assert_eq!(
        ide.posted_to("add-project", "path")["path"],
        "D:\\work\\report-v2"
    );
    let mut values = json!({ "input": "NEW", "title": "Report", "version": "2", "path": "" });
    ide.act("add-project", "save", values.clone());
    assert!(ide.errors()[0].contains("All fields are required."));
    values["path"] = json!("D:\\work\\report-v2");
    ide.act("add-project", "save", values);
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "add_project", "id": "NEW", "path": "D:\\work\\report-v2", "version": "2", "title": "Report" })
    );
}

#[test]
fn a_project_is_added_by_title() {
    let mut ide = Ide::connected();
    ide.run("add", None).unwrap();
    let find = |ide: &mut Ide, matches: Value| {
        ide.act("add-project", "fetch", json!({ "input": "rep" }));
        ide.reply(Ok(json!({ "type": "searched", "matches": matches })));
    };
    find(&mut ide, json!([]));
    assert!(
        ide.errors()[0].contains("titled \\\"rep\\\" found"),
        "{:?}",
        ide.errors()
    );
    ide.host.answer_next_prompt(None);
    find(&mut ide, json!([{ "id": "A", "name": "Rep 1" }]));
    assert!(ide.main.calls.is_empty(), "not confirmed");
    find(
        &mut ide,
        json!([{ "id": "A", "name": "Rep 1" }, { "id": "B", "name": "Rep 2" }]),
    );
    assert_eq!(ide.dialog("pick")["matches"][1]["name"], "Rep 2");
    ide.act("pick", "use", json!({ "script": "B" }));
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "add_project", "id": "B", "path": "", "version": "latest", "title": "Rep 2" })
    );
    ide.ok();
    assert!(ide.told_to_close("pick") && ide.told_to_close("add-project"));
}

#[test]
fn editing_keeps_the_folder_and_ignores_answers_for_an_earlier_dialog() {
    let mut ide = Ide::connected();
    ide.run("edit", Some("pinned:D:\\work\\pinned_one"))
        .unwrap();
    let earlier = ide.main.calls.remove(0).then;
    ide.run("edit", None).unwrap();
    ide.main
        .answered(earlier, Ok(fetched()), &ide.host.invocation());
    let shown = ide.dialog("edit-project");
    assert_eq!(
        (&shown["details"], &shown["busy"]),
        (&Value::Null, &json!(true))
    );
    ide.reply(Ok(fetched()));
    let details = ide.dialog("edit-project")["details"].clone();
    assert_eq!(details["path"], "D:\\work\\my-app");
    ide.act(
        "edit-project",
        "save",
        json!({ "input": "NEW", "title": "Report", "version": "latest", "path": details["path"] }),
    );
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "edit_project", "oldId": "S1", "oldPath": "D:\\work\\my-app", "id": "NEW",
            "path": "D:\\work\\my-app", "version": "latest" })
    );
}

/// ASPM lists the folder twice: an archived entry with an old script id, then the active one.
#[test]
fn a_folder_listed_twice_shows_the_active_entry() {
    let item = |id: &str, path: &str, archived| ProjectItem {
        id: id.into(),
        path: path.into(),
        archived,
        ..Default::default()
    };
    let mut s = State {
        projects: vec![
            item("old", "D:\\work\\app", true),
            item("new", "D:\\work\\app", false),
            item("second", "D:\\work\\app", false),
        ],
        ..Default::default()
    };
    assert_eq!(s.at("d:/work/app").unwrap().id, "new");
    assert_eq!(s.containing("D:/work/app/a.js").unwrap().id, "new");
    // The deepest folder still wins, archived or not
    s.projects.push(item("nested", "D:\\work\\app\\sub", true));
    assert_eq!(s.containing("D:/work/app/sub/a.js").unwrap().id, "nested");
    // Only archived entries: the first
    s.projects.retain(|p| p.archived);
    assert_eq!(s.at("D:/work/app").unwrap().id, "old");
}

// ---- Compare Library Versions ----

const LIBRARIES: &str = r#"{ "dependencies": { "libraries": [
    { "userSymbol": "MASTER", "libraryId": "LIB", "version": "47" }] } }"#;

fn versions(list: Value) -> Value {
    json!({ "type": "script_versions", "versions": list,
        "descriptions": { "latest": "Latest version", "60": "Invoice", "47": "" } })
}

#[test]
fn an_outdated_library_shows_what_an_update_brings() {
    let mut ide = Ide::connected();
    ide.host
        .add_file(".clasp.json", r#"{ "rootDir": "./src" }"#);
    ide.host.add_file("src/appsscript.json", LIBRARIES);
    ide.run("compare-versions", None).unwrap();
    assert_eq!(ide.host.revealed_views(), ["versions"]);
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "script_versions", "script": "LIB" })
    );
    ide.reply(Ok(versions(json!(["latest", "60", "47"]))));
    let compare = json!({ "cmd": "compare_versions", "script": "LIB", "from": "47", "to": "60" });
    assert_eq!(ide.sent(), compare, "without a click");
    let shown = ide.dialog("versions");
    assert_eq!(
        shown["sources"],
        json!(["MASTER (uses version 47)", "This project: My App"])
    );
    let labels: Vec<_> = (0..3)
        .map(|i| shown["versions"][i]["label"].clone())
        .collect();
    assert_eq!(
        labels,
        [
            "Latest code (HEAD)",
            "Version 60: Invoice",
            "Version 47 (used here)"
        ]
    );
    assert_eq!(
        (&shown["empty"], &shown["comparable"], &shown["stuck"]),
        (&json!("Loading..."), &json!(false), &json!(false))
    );
    ide.reply(Ok(json!({ "type": "version_diff", "files": [
        { "path": "a.js", "change": "modified", "fromText": "1", "toText": "2" },
        { "path": "new.js", "change": "added", "fromText": null, "toText": "n" }] })));
    let shown = ide.dialog("versions");
    assert_eq!(
        shown["status"],
        "2 files changed from version 47 to version 60."
    );
    ide.act("versions", "show", json!({ "file": "new.js" }));
    let (opened, name) = ide.host.opened_diffs().remove(0);
    assert_eq!((opened.left, opened.right.as_deref()), (None, Some("n")));
    assert_eq!(opened.left_label.as_deref(), Some("Version 47"));
    assert_eq!(name.as_deref(), Some("new.js"));

    // Another pair: the old files are gone until it is compared
    ide.act("versions", "choose", json!({ "from": "60", "to": "60" }));
    let shown = ide.dialog("versions");
    assert_eq!(
        (&shown["files"], &shown["comparable"], &shown["status"]),
        (
            &json!([]),
            &json!(false),
            &json!("Choose two different versions.")
        )
    );
    ide.act(
        "versions",
        "choose",
        json!({ "from": "60", "to": "latest" }),
    );
    assert_eq!(ide.dialog("versions")["comparable"], true);
    assert!(ide.main.calls.is_empty(), "only Compare fetches");
    ide.act("versions", "compare", json!({}));
    assert_eq!(ide.sent()["to"], "latest");

    // An answer for the library before doesn't show up under another one
    let late = ide.main.calls.remove(0).then;
    ide.act("versions", "source", json!({ "source": 1 }));
    ide.main.answered(
        late,
        Ok(json!({ "type": "version_diff", "files": [] })),
        &ide.host.invocation(),
    );
    assert_eq!(
        ide.dialog("versions")["status"],
        "Getting the versions of My App..."
    );
    assert_eq!(ide.sent()["script"], "S1");
}

#[test]
fn a_comparison_that_is_stuck_offers_a_way_on() {
    let mut ide = Ide::connected();
    ide.host.add_file("appsscript.json", LIBRARIES);
    ide.run("compare-versions", None).unwrap();
    ide.reply(Err("clasp versions failed: no permission"));
    let shown = ide.dialog("versions");
    assert_eq!(
        (&shown["error"], &shown["stuck"]),
        (&json!(true), &json!(true))
    );
    assert!(shown["status"].as_str().unwrap().contains("view access"));
    ide.act("versions", "script", json!({}));
    assert_eq!(
        ide.host.opened_urls(),
        ["https://script.google.com/home/projects/LIB/edit"]
    );
    ide.act("versions", "retry", json!({}));
    assert_eq!(ide.sent()["cmd"], "script_versions");
    ide.reply(Ok(versions(json!(["latest"]))));
    let shown = ide.dialog("versions");
    assert!(
        shown["status"]
            .as_str()
            .unwrap()
            .contains("no saved versions")
    );
    assert_eq!(
        (&shown["error"], &shown["stuck"]),
        (&json!(false), &json!(true))
    );
}

#[test]
fn without_a_manifest_the_project_itself_is_compared() {
    let mut ide = Ide::connected();
    ide.run("compare-versions", None).unwrap();
    assert_eq!(ide.sent()["script"], "S1");
    let shown = ide.dialog("versions");
    assert_eq!(shown["sources"], json!(["This project: My App"]));
    assert!(shown["note"].as_str().unwrap().contains("can't be read"));
    ide.main.calls.clear();

    let mut old = state();
    old["features"] = json!(["openidea", "diff"]);
    ide.receive(old);
    assert!(text(ide.run("compare-versions", None)).contains("2.19.0"));
}

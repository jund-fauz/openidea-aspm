//! The plugin against the SDK's mock IDE, with messages shaped like those of ASPM's `app.rs`.
//! Answers are handed to the plugin directly; `tests_link` covers how they travel.

use crate::model::{ProjectItem, State, age, name_from_path};
use crate::script::{conflict, global_functions};
use crate::{Main, compat};
use openidea_plugin::language_features::LanguageFeatures;
use openidea_plugin::mock::MockHost;
use openidea_plugin::providers::Document;
use openidea_plugin::views::{Body, FieldValue, View, ViewEvent, Views};
use openidea_plugin::{Error, Event, Plugin, ProcessOutput, WebSocketReady};
use serde_json::{Value, json};

const CAPS: [&str; 6] = [
    "project.read",
    "editor.read",
    "events",
    "storage",
    "net:127.0.0.1",
    "process:powershell",
];

const COMMANDS: [&str; 5] = [
    "answer-push",
    "answer-sync",
    "prompt-url",
    "get-aspm",
    "push",
];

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
        "features": ["pull", "diff", "sync_prompt", "stop", "claspignore", "compat", "openidea", "merge_tool", "manifest_diff"],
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

    fn view(&mut self, view: &str) -> View {
        self.main
            .render(view, None, &self.host.invocation())
            .unwrap()
    }

    fn event(&mut self, view: &str, event: ViewEvent) -> Result<(), Error> {
        self.main.handle(view, event, &self.host.invocation())
    }

    fn click(&mut self, view: &str, button: &str) -> Result<(), Error> {
        let shown = self.view(view).toolbar.into_iter().find(|b| b.id == button);
        assert!(
            shown.is_some_and(|b| b.enabled),
            "{button} can't be clicked in {view}"
        );
        self.event(view, ViewEvent::Button(button.into()))
    }

    fn edit(&mut self, field: &str, value: &str) {
        self.event("form", ViewEvent::Field(field.into(), value.into()))
            .unwrap();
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

    /// What the tool window's page last got with `op`.
    fn posted(&self, op: &str) -> Value {
        self.host
            .view_messages()
            .iter()
            .rev()
            .map(|(view, text)| {
                assert_eq!(view, "projects");
                serde_json::from_str::<Value>(text).unwrap()
            })
            .find(|m| m["op"] == op)
            .unwrap_or_default()
    }

    fn page_sends(&mut self, message: Value) {
        self.event("projects", ViewEvent::Message(message.to_string()))
            .unwrap();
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

    fn fields(&mut self) -> Vec<(String, FieldValue)> {
        let Body::Form(fields) = self.view("form").body else {
            panic!("no form")
        };
        fields.into_iter().map(|f| (f.key, f.value)).collect()
    }

    fn enabled(&mut self, view: &str) -> Vec<String> {
        self.view(view)
            .toolbar
            .into_iter()
            .filter(|b| b.enabled)
            .map(|b| b.id)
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
fn the_log_is_kept_for_the_page() {
    let mut ide = Ide::connected();
    ide.receive(json!({ "type": "log", "line": "stale" }));
    ide.receive(json!({ "type": "log_snapshot", "text": "one\n" }));
    ide.receive(json!({ "type": "log", "line": "two" }));
    assert_eq!(ide.posted("log")["text"], "two\n");
    ide.page_sends(json!({ "op": "ready" }));
    assert_eq!(ide.posted("log-reset")["text"], "one\ntwo\n");

    ide.receive(json!({ "type": "log", "line": "é".repeat(crate::MAX_LOG) }));
    assert!(ide.main.log.len() <= crate::MAX_LOG);
    ide.page_sends(json!({ "op": "clear-log" }));
    assert_eq!(ide.posted("log-reset")["text"], "");
    assert_eq!(ide.main.log, "");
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
    assert_eq!(ide.card()[8], "[Archive]");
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
    ide.host.answer_next_prompt(Some(&["store"]));
    ide.run("open-aspm", None).unwrap();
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

#[test]
fn a_push_question_is_answered_from_its_notification() {
    let mut ide = Ide::connected();
    let prompt = json!({ "type": "push_prompt", "name": "My App", "kind": "enable_api", "title": "Enable API",
        "question": "Turn it on?", "url": "https://script.google.com/home/usersettings" });
    ide.receive(prompt.clone());
    ide.receive(prompt);
    let shown = ide.host.project_notifications();
    assert_eq!(shown.len(), 1, "a repeated question is shown once");
    assert_eq!(shown[0].0, "D:/work/my-app");
    let buttons: Vec<_> = shown[0]
        .1
        .actions
        .iter()
        .map(|a| a.label.as_str())
        .collect();
    assert_eq!(buttons, ["Open Page", "Retry Push", "Cancel"]);
    let yes = shown[0].1.actions[1].clone();
    let banner = ide.page()["banners"][0].clone();
    assert_eq!(banner["text"], "Waiting for answer: Enable API (My App)");

    ide.run(&yes.command, yes.argument.as_deref()).unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "push_prompt_answer", "answer": true })
    );
    // Its buttons are still on screen
    assert!(text(ide.run(&yes.command, yes.argument.as_deref())).contains("no longer waits"));
}

#[test]
fn an_old_button_does_not_answer_a_newer_question() {
    let mut ide = Ide::connected();
    let mut prompt = json!({ "type": "sync_prompt", "kind": "local_changes", "name": "My App", "title": "Local Changes",
        "question": "Keep them?", "primary": "Stash & Pull", "secondary": "Overwrite", "files": ["a.js"] });
    ide.receive(prompt.clone());
    let old = ide.host.project_notifications()[0].1.actions[1].clone();
    ide.receive(json!({ "type": "sync_prompt_cleared" }));
    prompt["question"] = json!("Another one?");
    ide.receive(prompt);
    assert!(text(ide.run(&old.command, old.argument.as_deref())).contains("no longer waits"));

    ide.host.answer_next_prompt(Some(&["secondary"]));
    ide.page_sends(json!({ "op": "command", "id": "answer" }));
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "sync_prompt_answer", "answer": "secondary" })
    );
}

#[test]
fn a_manifest_question_shows_what_differs_and_can_take_googles() {
    let mut ide = Ide::connected();
    let mut prompt = json!({ "type": "push_prompt", "name": "My App", "projectPath": "D:\\work\\my-app",
        "kind": "manifest_overwrite", "title": "Overwrite", "question": "timeZone differs.", "url": null,
        "manifest": { "path": "appsscript.json", "localText": "{}", "remoteText": "{1}", "baseText": null } });
    ide.receive(prompt.clone());
    let actions = ide.host.project_notifications()[0].1.actions.clone();
    let labels: Vec<_> = actions.iter().map(|a| a.label.as_str()).collect();
    assert_eq!(
        labels,
        ["Show Diff", "Push & Overwrite", "Use Google's & Push"]
    );
    ide.run(&actions[0].command, actions[0].argument.as_deref())
        .unwrap();
    let shown = ide.host.opened_diffs()[0].0.clone();
    assert_eq!(
        (shown.left.as_deref(), shown.right.as_deref()),
        (Some("{1}"), Some("{}"))
    );
    assert!(ide.main.push.is_some(), "looking is not answering");
    // Unsaved edits would be lost
    ide.host
        .open_editor("D:/work/my-app/appsscript.json", "json", "{}", &[]);
    ide.host.type_in_editor("x");
    assert!(
        text(ide.run(&actions[2].command, actions[2].argument.as_deref()))
            .contains("Save your files")
    );
    drop(ide);

    let mut ide = Ide::connected();
    ide.receive(prompt.clone());
    ide.host.answer_next_prompt(Some(&["use_remote"]));
    ide.run("answer", None).unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "push_prompt_answer", "answer": false, "choice": "use_remote" })
    );
    ide.ok();

    // An ASPM that can't compare yet
    let mut old = state();
    old["features"] = json!(["openidea"]);
    ide.receive(old);
    prompt["manifest"] = Value::Null;
    ide.receive(prompt);
    let last = ide.host.project_notifications().pop().unwrap().1;
    assert_eq!(last.actions.len(), 2);
    assert!(format!("{last:?}").contains("2.14.0 or newer"));
}

// ---- Run ----

#[test]
fn running_picks_a_function_and_how() {
    let mut ide = Ide::connected();
    ide.run("run", None).unwrap();
    assert_eq!(ide.sent()["cmd"], "list_functions");
    ide.host.answer_next_prompt(Some(&["main"]));
    ide.host.answer_next_prompt(Some(&["reload"]));
    ide.reply(Ok(
        json!({ "type": "functions", "functions": [["main", "src/Code"], ["other", "B"]] }),
    ));
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "run", "id": "S1", "path": "D:\\work\\my-app", "functionName": "main",
            "fileHint": "src/Code", "reload": true, "pushFirst": false })
    );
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

#[test]
fn a_comparison_offers_what_aspm_can_do_and_opens_files() {
    let mut ide = Ide::connected();
    ide.run("diff", None).unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "diff", "id": "S1", "path": "D:\\work\\my-app" })
    );
    assert_eq!(ide.host.revealed_views(), ["diff"]);
    ide.reply(Ok(diff()));
    assert_eq!(
        ide.enabled("diff"),
        [
            "refresh",
            "pull",
            "push",
            "stash",
            "stash_pop",
            "stash_drop",
            "discard",
            "close"
        ]
    );
    ide.event("diff", ViewEvent::Activate("file:new.js".into()))
        .unwrap();
    let (opened, name) = ide.host.opened_diffs().remove(0);
    assert_eq!(
        (opened.left, opened.right.as_deref(), name.as_deref()),
        (None, Some("new"), Some("new.js"))
    );

    ide.host.answer_next_prompt(None);
    ide.click("diff", "discard").unwrap();
    assert!(ide.main.calls.is_empty(), "not confirmed");
    ide.click("diff", "stash").unwrap();
    assert_eq!(ide.sent()["cmd"], "stash");
    assert_eq!(ide.enabled("diff"), ["close"]);
    ide.ok();
    assert_eq!(ide.sent()["cmd"], "diff", "compares again");
    // ASPM's own notice asks for the same: only one stays
    ide.receive(json!({ "type": "sync_changed", "path": "d:/work/my-app" }));
    assert_eq!(ide.sent()["cmd"], "diff");
    ide.reply(Ok(
        json!({ "type": "diff", "error": "clasp isn't logged in" }),
    ));
    assert!(
        ide.view("diff")
            .status
            .unwrap()
            .contains("clasp isn't logged in")
    );
}

#[test]
fn a_conflict_is_resolved_from_the_view_or_the_editor() {
    let mut ide = Ide::connected();
    ide.run("diff", None).unwrap();
    let mut merging = diff();
    merging["merge"] = json!({ "theirsLabel": "REMOTE", "files": [{ "path": "a.js", "base": "b", "local": "l", "theirs": "t" }] });
    ide.reply(Ok(merging));
    assert!(ide.enabled("diff").contains(&"abort_merge".to_owned()));
    ide.host.answer_next_prompt(Some(&["their-change"]));
    ide.event("diff", ViewEvent::Activate("conflict:a.js".into()))
        .unwrap();
    let opened = ide.host.opened_diffs().remove(0).0;
    assert_eq!(
        (opened.left.as_deref(), opened.right.as_deref()),
        (Some("b"), Some("t"))
    );

    // Saving the conflicted file, and only that one, compares again
    ide.main.handle_events(
        &[Event::FileSaved("D:/work/my-app/other.js".into())],
        &ide.host.invocation(),
    );
    assert!(ide.main.calls.is_empty());
    ide.main.handle_events(
        &[Event::FileSaved("D:/work/my-app/a.js".into())],
        &ide.host.invocation(),
    );
    assert_eq!(ide.sent()["cmd"], "diff");
    ide.main.calls.clear();

    let text = "<<<<<<< LOCAL\nl\n=======\nt\n>>>>>>> REMOTE\n";
    ide.host.add_file("a.js", text);
    let doc = Document {
        path: "D:/work/my-app/a.js".into(),
        language: "javascript".into(),
        version: 1,
        text: text.into(),
    };
    let lenses = ide.main.code_lenses(&doc);
    let titles: Vec<_> = lenses.iter().map(|l| l.title.as_str()).collect();
    assert_eq!(
        titles,
        ["ASPM merge conflict: Diff...", "Use Local", "Use Google"]
    );
    ide.host.answer_next_prompt(Some(&["true"]));
    ide.run(&lenses[2].command, lenses[2].argument.as_deref())
        .unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "use_remote", "id": "S1", "path": "D:\\work\\my-app", "file": "a.js" })
    );
}

// ---- Forms ----

#[test]
fn settings_are_checked_and_saved() {
    let mut ide = Ide::connected();
    ide.run("settings", None).unwrap();
    ide.edit("preserved", ".git\n\n  notes \n");
    ide.edit("archive_days", "0");
    assert!(
        text(ide.click("form", "save")).contains("Auto-archive duration must be a whole number")
    );
    ide.edit("archive_days", "21");
    // Unused while its box is off
    ide.edit("delete_days", "x");
    ide.click("form", "save").unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "save_settings", "settings": { "preserved": [".git", "notes"], "auto_archive_enabled": true,
            "auto_archive_days": 21, "auto_delete_archived_enabled": false, "auto_delete_archived_days": 30 } })
    );
    ide.reply(Err("Refused."));
    assert!(ide.errors()[0].contains("Refused."));
    ide.click("form", "reset").unwrap();
    assert_eq!(
        ide.fields()[0].1,
        FieldValue::Multiline(".git\n.idea".into()),
        "still open"
    );
    ide.click("form", "save").unwrap();
    ide.ok();
    assert!(matches!(ide.view("form").body, Body::Message(_)), "closed");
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
    assert_eq!(ide.fields()[0].0, "note");
    ide.edit("entries", "**/**\n!*.js");
    ide.edit("keep", "true");
    ide.click("form", "save").unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "save_claspignore", "id": "S1", "path": "D:\\work\\my-app",
            "entries": ["**/**", "!*.js"], "keepOnClone": true })
    );
}

fn fetched() -> Value {
    json!({ "type": "fetched", "scriptId": "NEW", "title": "Report", "versions": ["latest", "2", "1"],
        "descriptions": { "2": "second" }, "suggestedPath": "D:\\work\\report" })
}

#[test]
fn a_project_is_added_by_id() {
    let mut ide = Ide::connected();
    ide.run("add", None).unwrap();
    assert!(!ide.enabled("form").contains(&"save".to_owned()));
    ide.edit("input", " https://script.google.com/d/NEW/edit ");
    ide.click("form", "fetch").unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "fetch_info", "input": "https://script.google.com/d/NEW/edit" })
    );
    ide.reply(Ok(fetched()));
    ide.edit("version", "2");
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "suggest_path", "title": "Report", "version": "2" })
    );
    ide.reply(Ok(
        json!({ "type": "suggested_path", "path": "D:\\work\\report-v2" }),
    ));
    assert!(ide.fields().iter().any(|(key, _)| key == "description"));
    ide.click("form", "save").unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "add_project", "id": "NEW", "path": "D:\\work\\report-v2", "version": "2", "title": "Report" })
    );
}

#[test]
fn a_project_is_added_by_title() {
    let mut ide = Ide::connected();
    ide.run("add", None).unwrap();
    ide.edit("input", "rep");
    ide.click("form", "fetch").unwrap();
    ide.host.answer_next_prompt(Some(&["B"]));
    ide.reply(Ok(json!({ "type": "searched", "matches": [{ "id": "A", "name": "Rep 1" }, { "id": "B", "name": "Rep 2" }] })));
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "add_project", "id": "B", "path": "", "version": "latest", "title": "Rep 2" })
    );
}

#[test]
fn editing_keeps_the_folder_and_ignores_answers_for_an_earlier_form() {
    let mut ide = Ide::connected();
    ide.run("edit", Some("pinned:D:\\work\\pinned_one"))
        .unwrap();
    let earlier = ide.main.calls.remove(0).then;
    ide.run("edit", None).unwrap();
    ide.main
        .answered(earlier, Ok(fetched()), &ide.host.invocation());
    assert_eq!(
        ide.fields().len(),
        1,
        "the answer was for the other project"
    );
    ide.reply(Ok(fetched()));
    ide.click("form", "save").unwrap();
    assert_eq!(
        ide.sent(),
        json!({ "cmd": "edit_project", "oldId": "S1", "oldPath": "D:\\work\\my-app", "id": "NEW",
            "path": "D:\\work\\my-app", "version": "latest" })
    );
}

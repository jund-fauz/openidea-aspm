//! Runs the real PowerShell helper against a stand-in for ASPM's `bridge.rs` on a free port.

use crate::link;
use openidea_plugin::host::Command;
use std::io::Write;
use std::net::TcpListener;
use std::process::{Output, Stdio};
use tungstenite::handshake::server::{Request, Response};
use tungstenite::{Message, accept_hdr};

fn run(cmd: &Command, stdin: &str) -> Output {
    let mut child = std::process::Command::new(&cmd.program)
        .args(&cmd.args)
        .envs(cmd.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// Serves one peer like ASPM: checks the identity, sends its state, then answers one text command
/// with `reply`.
#[allow(clippy::result_large_err)]
fn serve(
    reply: impl FnOnce(&str) -> Vec<String> + Send + 'static,
) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let check = |req: &Request, res: Response| {
            assert!(req.headers().get("Origin").is_none());
            assert_eq!(req.headers()["X-ASPM-Client"], "webstorm");
            assert_eq!(req.headers()["X-ASPM-Client-Version"], "1.12.1");
            Ok(res)
        };
        let mut ws = accept_hdr(listener.accept().unwrap().0, check).unwrap();
        ws.send(Message::text(r#"{"type":"state","projects":[]}"#))
            .unwrap();
        let text = loop {
            match ws.read().unwrap() {
                Message::Text(t) => break t.to_string(),
                Message::Binary(_) => panic!("ASPM ignores binary frames"),
                _ => {}
            }
        };
        for message in reply(&text) {
            ws.send(Message::text(message)).unwrap();
        }
        while ws.read().is_ok() {}
    });
    (url, server)
}

#[test]
fn the_helper_sends_text_and_prints_only_its_own_answer() {
    let sent = r#"{"cmd":"push","path":"D:\\Ünï \"q\" 日本","reqId":"call-1"}"#;
    // Larger than the host WebSocket's 1 MiB frame limit, as a big diff is.
    let answer = format!(
        r#"{{"type":"diff","reqId":"call-1","files":"日本{}"}}"#,
        "x".repeat(3 << 20)
    );
    let expected = answer.clone();
    let (url, server) = serve(move |text| {
        assert_eq!(text, sent);
        vec![
            r#"{"type":"cmd_result","reqId":"call-10","ok":true}"#.into(),
            answer,
        ]
    });
    let out = run(&link::send_command(&url, "call-1", 20_000), sent);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8(out.stdout).unwrap() == expected,
        "the answer was changed or mixed with other output"
    );
    server.join().unwrap();
}

#[test]
fn the_helper_tells_a_missing_answer_from_a_missing_app() {
    let (url, server) = serve(|_| Vec::new());
    let out = run(&link::send_command(&url, "call-1", 3_000), "{}");
    assert_eq!(
        out.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    server.join().unwrap();

    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let out = run(
        &link::send_command(&format!("ws://127.0.0.1:{port}"), "call-1", 10_000),
        "{}",
    );
    assert_eq!(out.status.code(), Some(2));
}

/// Opens a script in place of ASPM through Explorer. Ignored by default: it needs a desktop session.
#[test]
#[ignore = "opens a console window for a moment"]
fn the_chosen_executable_is_opened_outside_the_helpers_process_tree() {
    let dir = std::env::temp_dir().join(format!("aspm plugin test {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (script, marker) = (dir.join("fake aspm.cmd"), dir.join("started.txt"));
    std::fs::write(&script, "@echo started> \"%~dp0started.txt\"\r\n").unwrap();
    let out = run(&link::launch_command(Some(script.to_str().unwrap())), "");
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for _ in 0..50 {
        if marker.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(marker.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

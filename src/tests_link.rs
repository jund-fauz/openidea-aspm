//! The parts of the transport that the mock IDE doesn't cover.

use crate::link::{self, Parts};
use openidea_plugin::host::Command;
use serde_json::json;
use std::process::{Output, Stdio};

fn run(cmd: &Command) -> Output {
    std::process::Command::new(&cmd.program)
        .args(&cmd.args)
        .envs(cmd.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn long_messages_arrive_in_parts() {
    let message = json!({ "type": "diff", "text": "日本" });
    let bytes = message.to_string().into_bytes();
    let mut parts = Parts::default();
    // Splits inside a character, as ASPM does
    let cut = bytes.iter().position(|b| *b >= 0x80).unwrap() + 1;
    assert_eq!(parts.add([&[1], &bytes[..cut]].concat()), None);
    assert_eq!(
        parts.add([&[0], &bytes[cut..]].concat()),
        Some(message.clone())
    );
    assert_eq!(parts.add(bytes), Some(message));
    assert_eq!(parts.add(Vec::new()), None);
}

/// Opens a script in place of ASPM through Explorer. Ignored by default: it needs a desktop session.
#[test]
#[ignore = "opens a console window for a moment"]
fn the_chosen_executable_is_opened_outside_the_helpers_process_tree() {
    let dir = std::env::temp_dir().join(format!("aspm plugin test {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (script, marker) = (dir.join("fake aspm.cmd"), dir.join("started.txt"));
    std::fs::write(&script, "@echo started> \"%~dp0started.txt\"\r\n").unwrap();
    let out = run(&link::launch_command(Some(script.to_str().unwrap())));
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

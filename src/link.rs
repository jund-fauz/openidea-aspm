//! How this plugin talks to the ASPM app at `ws://127.0.0.1:47821`.
//!
//! The host's WebSocket sends binary frames only and refuses messages above 1 MiB. ASPM 2.13.0 reads
//! binary frames and splits long messages for clients that say they are `openidea`.
//! See `notes/decisions/0003-perintah-lewat-websocket.md`.

use crate::compat::{PLUGIN_VERSION, WEBSTORM_VERSION};
use openidea_plugin::Error;
use openidea_plugin::host::{self, Command, Project, WebSocket, WebSocketRequest};
use serde_json::Value;

pub const URL: &str = "ws://127.0.0.1:47821";
/// How often a command's answer is looked for: the shortest timer the IDE has.
pub const POLL_MS: u32 = 250;

/// [`launch_command`]'s exit code when ASPM is nowhere to be found.
pub const NOT_FOUND: i32 = 3;

/// `legacy` connects as the WebStorm plugin: the only client an ASPM before 2.13.0 accepts. It can't
/// read this plugin's commands, but tells its version, so the user learns what to update.
pub fn connect(project: &Project, legacy: bool) -> Result<WebSocket, Error> {
    // The IDE allows `ws` on the loopback interface; the SDK's mock knows `wss` only.
    let url = if cfg!(test) {
        URL.replace("ws:", "wss:")
    } else {
        URL.into()
    };
    let (client, version) = if legacy {
        ("webstorm", WEBSTORM_VERSION)
    } else {
        ("openidea", PLUGIN_VERSION)
    };
    WebSocket::connect(
        project,
        &WebSocketRequest {
            url,
            headers: vec![
                ("X-ASPM-Client".into(), client.into()),
                ("X-ASPM-Client-Version".into(), version.into()),
            ],
            subprotocol: String::new(),
        },
    )
}

/// Puts messages back together. ASPM sends a long one in parts: a byte 1 (more follows) or 0 (last
/// part), then a slice of the JSON. Any other frame is a whole message.
#[derive(Default)]
pub struct Parts(Vec<u8>);

impl Parts {
    pub fn add(&mut self, frame: Vec<u8>) -> Option<Value> {
        match frame.split_first() {
            Some((1, part)) => {
                self.0.extend_from_slice(part);
                None
            }
            Some((0, part)) => {
                self.0.extend_from_slice(part);
                serde_json::from_slice(&std::mem::take(&mut self.0)).ok()
            }
            _ => serde_json::from_slice(&frame).ok(),
        }
    }
}

fn powershell(script: &str) -> Command {
    Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", script])
}

/// Starts ASPM: the chosen executable, then the Microsoft Store app, then the usual places and
/// `PATH`. See [`NOT_FOUND`].
///
/// The host ends everything a program started once that program ends, so the app is handed to
/// Explorer, which starts it as its own child.
pub fn launch_command(exe: Option<&str>) -> Command {
    let script = "$ErrorActionPreference='Stop'; \
        function Open($t) { Start-Process explorer.exe -ArgumentList ([char]34+$t+[char]34) -Wait; exit 0 }; \
        if ($env:ASPM_EXE -and (Test-Path -LiteralPath $env:ASPM_EXE)) { Open $env:ASPM_EXE }; \
        if (Get-AppxPackage -Name 'JundFauz.ASPM' -ErrorAction SilentlyContinue) \
        { Open 'shell:AppsFolder\\JundFauz.ASPM_xaz89ks5nhb3m!ASPM' }; \
        foreach ($p in 'D:\\PROGRAM\\@Tools\\internal-tools\\ASPM\\target\\release\\aspm.exe', \
        (Join-Path $env:LOCALAPPDATA 'Programs\\ASPM\\aspm.exe'), (Join-Path $env:USERPROFILE 'ASPM\\aspm.exe')) \
        { if (Test-Path -LiteralPath $p) { Open $p } }; \
        $c=Get-Command aspm.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1; \
        if ($c) { Open $c.Path }; exit 3";
    let cmd = powershell(script);
    match exe {
        Some(exe) => cmd.env("ASPM_EXE", &exe.replace('/', "\\")),
        None => cmd,
    }
}

/// A command waiting for ASPM's answer.
///
/// A timer looks for the answer instead of the socket's event handling it at once: only the timer of
/// a command knows the window to show dialogs in.
pub struct Call<T> {
    /// The command's `reqId`, and the name of its timer.
    pub id: String,
    #[cfg_attr(not(test), expect(dead_code, reason = "tests look at what was sent"))]
    pub message: Value,
    /// What to do with the answer.
    pub then: T,
    pub answer: Option<Result<Value, String>>,
    wait_ms: u32,
}

impl<T> Call<T> {
    /// `message` must be an object; it gets the call's id as `reqId`.
    pub fn start(
        id: String,
        mut message: Value,
        timeout_ms: u32,
        link: &WebSocket,
        then: T,
    ) -> Result<Self, Error> {
        message["reqId"] = Value::String(id.clone());
        link.send(message.to_string().as_bytes())?;
        host::schedule(&id, POLL_MS)?;
        Ok(Self {
            id,
            message,
            then,
            answer: None,
            wait_ms: timeout_ms,
        })
    }

    /// The answer, or why there is none, once there is one.
    pub fn poll(&mut self) -> Option<Result<Value, String>> {
        self.wait_ms = self.wait_ms.saturating_sub(POLL_MS);
        let late = self.wait_ms == 0;
        self.answer
            .take()
            .or_else(|| late.then(|| Err("ASPM didn't answer in time.".into())))
    }
}

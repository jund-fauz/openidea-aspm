//! How this plugin talks to the ASPM app at `ws://127.0.0.1:47821`.
//!
//! ASPM is heard over the host's WebSocket. That WebSocket sends binary frames only and ASPM reads
//! text frames only, so each command goes out through a short-lived PowerShell instead: it connects
//! with the same headers, sends one text frame and prints the answer carrying its `reqId`.
//! See `notes/decisions/0002-kirim-perintah-lewat-powershell.md`.

use crate::compat::PROTOCOL_VERSION;
use openidea_plugin::Error;
use openidea_plugin::host::{
    self, Child, Command, ProcessOptions, Project, WebSocket, WebSocketRequest,
};
use serde_json::Value;

pub const URL: &str = "ws://127.0.0.1:47821";
/// How often a command's answer is looked for.
pub const POLL_MS: u32 = 250;

/// [`launch_command`]'s exit code when ASPM is nowhere to be found.
pub const NOT_FOUND: i32 = 3;

const CHUNK: u32 = 1 << 20;

/// ASPM accepts exactly this identity (and no `Origin`), and compares the version with the oldest
/// WebStorm plugin it supports.
fn headers() -> Vec<(String, String)> {
    vec![
        ("X-ASPM-Client".into(), "webstorm".into()),
        ("X-ASPM-Client-Version".into(), PROTOCOL_VERSION.into()),
    ]
}

pub fn connect(project: &Project) -> Result<WebSocket, Error> {
    // The IDE allows `ws` on the loopback interface; the SDK's mock knows `wss` only.
    let url = if cfg!(test) {
        URL.replace("ws:", "wss:")
    } else {
        URL.into()
    };
    WebSocket::connect(
        project,
        &WebSocketRequest {
            url,
            headers: headers(),
            subprotocol: String::new(),
        },
    )
}

/// The command that sends its stdin to `url` as one text frame and prints the message answering
/// `req_id`. Exit code 2: nothing listens there; 3: no answer in time.
pub fn send_command(url: &str, req_id: &str, timeout_ms: u32) -> Command {
    // Single quotes only and one line, so the script survives Windows command-line quoting.
    let headers: String = headers()
        .iter()
        .map(|(n, v)| format!("$ws.Options.SetRequestHeader('{n}','{v}'); "))
        .collect();
    let script = format!(
        "$ErrorActionPreference='Stop'; \
         $m=New-Object IO.MemoryStream; [Console]::OpenStandardInput().CopyTo($m); $msg=$m.ToArray(); \
         $ws=New-Object Net.WebSockets.ClientWebSocket; $ws.Options.Proxy=$null; {headers}\
         $c=New-Object Threading.CancellationTokenSource; $c.CancelAfter({timeout_ms}); \
         try {{ [void]$ws.ConnectAsync([Uri]'{url}',$c.Token).GetAwaiter().GetResult() }} catch {{ exit 2 }}; \
         $text=[Net.WebSockets.WebSocketMessageType]::Text; \
         $q=[string][char]34; $want=$q+'reqId'+$q+':'+$q+'{req_id}'+$q; \
         $buf=New-Object byte[] 65536; \
         try {{ \
         [void]$ws.SendAsync((New-Object 'ArraySegment[byte]' (,$msg)),$text,$true,$c.Token).GetAwaiter().GetResult(); \
         while ($true) {{ $m=New-Object IO.MemoryStream; \
         do {{ $r=$ws.ReceiveAsync((New-Object 'ArraySegment[byte]' (,$buf)),$c.Token).GetAwaiter().GetResult(); \
         if ($r.MessageType -eq 'Close') {{ exit 2 }}; $m.Write($buf,0,$r.Count) }} until ($r.EndOfMessage); \
         $a=$m.ToArray(); \
         if ([Text.Encoding]::UTF8.GetString($a).Contains($want)) {{ \
         $o=[Console]::OpenStandardOutput(); $o.Write($a,0,$a.Length); $o.Flush(); exit 0 }} }} \
         }} catch {{ if ($c.IsCancellationRequested) {{ exit 3 }} else {{ [Console]::Error.Write($_.Exception.Message); exit 1 }} }}"
    );
    powershell(&script)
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

/// A command on its way to ASPM.
pub struct Call<T> {
    /// Also the name of the timer that looks for the answer.
    pub id: String,
    #[cfg_attr(not(test), expect(dead_code, reason = "tests look at what was sent"))]
    pub message: Value,
    /// What to do with the answer.
    pub then: T,
    child: Child,
    out: String,
    err: String,
}

impl<T> Call<T> {
    /// `message` must be an object; it gets the call's id as `reqId`.
    pub fn start(
        id: String,
        mut message: Value,
        timeout_ms: u32,
        project: &Project,
        then: T,
    ) -> Result<Self, Error> {
        message["reqId"] = Value::String(id.clone());
        let options = ProcessOptions {
            max_output_bytes: None,
            buffer_bytes: Some(4 << 20),
        };
        let child = host::start_stream(
            &send_command(URL, &id, timeout_ms),
            Some(project),
            Some(options),
        )?;
        child.write(&message.to_string())?;
        child.close_stdin()?;
        host::schedule(&id, POLL_MS)?;
        Ok(Self {
            id,
            message,
            then,
            child,
            out: String::new(),
            err: String::new(),
        })
    }

    /// The answer, or why there is none, once there is one.
    pub fn poll(&mut self) -> Option<Result<Value, String>> {
        loop {
            let chunk = match self.child.poll(CHUNK) {
                Ok(chunk) => chunk,
                Err(e) => return Some(Err(e.to_string())),
            };
            self.out.push_str(&chunk.stdout);
            self.err.push_str(&chunk.stderr);
            match chunk.status {
                Some(status) => return Some(answer(status, &self.out, &self.err)),
                None if chunk.stdout.is_empty() => return None,
                None => {}
            }
        }
    }
}

fn answer(status: i32, out: &str, err: &str) -> Result<Value, String> {
    match status {
        0 => serde_json::from_str(out)
            .map_err(|e| format!("ASPM sent an answer this plugin can't read: {e}")),
        2 => Err("ASPM isn't running. Open the ASPM desktop app first.".into()),
        3 => Err("ASPM didn't answer in time.".into()),
        _ => Err(format!("Could not reach ASPM: {}", err.trim())),
    }
}

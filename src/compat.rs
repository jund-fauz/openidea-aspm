//! Version handshake with the ASPM app; the counterpart of `AspmCompat.java`.
//!
//! ASPM compares the plugin's version with a minimum counted in versions of the WebStorm plugin, and
//! accepts no client identity but `webstorm`. This plugin has its own version line, so it introduces
//! itself with the version of the WebStorm plugin whose protocol it implements.

use crate::model::State;

/// The WebStorm plugin version this plugin matches. Raise it only after porting what that version added.
pub const PROTOCOL_VERSION: &str = "1.12.1";
pub const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");

/// A minimum app version: private build, and the first Microsoft Store release with it.
struct Req(&'static str, &'static str);

/// The first app that reports its features.
const MIN_APP: Req = Req("2.8.0", "2.5.0");

pub const DIFF: &str = "diff";
pub const MERGE_TOOL: &str = "merge_tool";

fn since(feature: &str) -> Req {
    match feature {
        MERGE_TOOL => Req("2.9.0", "2.5.0"),
        _ => MIN_APP,
    }
}

fn filled(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

/// The Store version for a Store build, or for an app too old to say what it is.
fn min_text(state: &State, min: Req) -> &'static str {
    let store = filled(&state.app_public_version).is_some() || filled(&state.app_version).is_none();
    if store { min.1 } else { min.0 }
}

fn app_text(state: &State) -> Option<&str> {
    filled(&state.app_public_version).or(filled(&state.app_version))
}

pub fn since_text(state: &State, feature: &str) -> &'static str {
    min_text(state, since(feature))
}

/// A missing version counts as older.
pub fn is_older(version: Option<&str>, min: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        let v = v.trim().trim_start_matches(['v', 'V']);
        v.split('.')
            .map(|p| {
                p.chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0)
            })
            .collect()
    };
    let Some(version) = version.filter(|v| !v.trim().is_empty()) else {
        return true;
    };
    let (mut a, mut b) = (parts(version), parts(min));
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    a < b
}

pub fn has(state: &State, feature: &str) -> bool {
    state.features.iter().any(|f| f == feature)
}

/// Why `feature` can't be used with the connected app, or `None` when it can.
pub fn missing(state: &State, feature: &str, what: &str) -> Option<String> {
    if has(state, feature) {
        return None;
    }
    let running = app_text(state)
        .map(|v| format!(" (running {v})"))
        .unwrap_or_default();
    let min = since_text(state, feature);
    Some(format!(
        "{what} needs ASPM desktop app {min} or newer{running}. Update ASPM from the Microsoft Store."
    ))
}

pub fn app_warning(state: &State) -> Option<String> {
    is_older(state.app_version.as_deref(), MIN_APP.0).then(|| {
        format!(
            "ASPM desktop app {} is older than this plugin needs ({}). Update it from the Microsoft Store to use every feature.",
            app_text(state).unwrap_or("(an older version)"),
            min_text(state, MIN_APP)
        )
    })
}

pub fn plugin_warning(state: &State) -> Option<String> {
    let min = filled(&state.min_plugin_version)?;
    is_older(Some(PROTOCOL_VERSION), min).then(|| {
        format!(
            "This ASPM plugin ({PLUGIN_VERSION}, matching WebStorm plugin {PROTOCOL_VERSION}) is older than ASPM {} \
             needs (WebStorm plugin {min}). Install a newer build of it.",
            app_text(state).unwrap_or("(unknown version)")
        )
    })
}

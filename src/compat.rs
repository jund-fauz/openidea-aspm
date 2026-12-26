//! Version handshake with the ASPM app; the counterpart of `AspmCompat.java`.

use crate::model::State;

pub const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The WebStorm plugin version this plugin was ported from. Raise it only after porting what a later
/// version added.
pub const WEBSTORM_VERSION: &str = "1.14.1";

/// A minimum app version: private build, and the first Microsoft Store release with it.
struct Req(&'static str, &'static str);

/// The first app that takes commands from OpenIDEA. It has every other feature but
/// those in [`since`].
const MIN_APP: Req = Req("2.13.0", "2.5.0");

pub const OPENIDEA: &str = "openidea";
pub const DIFF: &str = "diff";
pub const MERGE_TOOL: &str = "merge_tool";
/// Questions carry both `appsscript.json` texts, and take the answer `use_remote`.
pub const MANIFEST_DIFF: &str = "manifest_diff";
/// ASPM lists the versions of any script, and compares two of them.
pub const VERSION_DIFF: &str = "version_diff";

/// The first app with `feature`.
fn since(feature: &str) -> Req {
    match feature {
        MANIFEST_DIFF => Req("2.14.0", "2.6.0"),
        VERSION_DIFF => Req("2.19.0", "2.8.0"),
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

pub fn min_app_text(state: &State) -> &'static str {
    min_text(state, MIN_APP)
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
    let min = min_text(state, since(feature));
    Some(format!(
        "{what} needs ASPM desktop app {min} or newer{running}. Update ASPM from the Microsoft Store."
    ))
}

pub fn app_warning(state: &State) -> Option<String> {
    is_older(state.app_version.as_deref(), MIN_APP.0).then(|| {
        format!(
            "ASPM desktop app {} is older than this plugin needs ({}). Update it from the Microsoft Store to use every feature.",
            app_text(state).unwrap_or("(an older version)"),
            min_app_text(state)
        )
    })
}

pub fn plugin_warning(state: &State) -> Option<String> {
    let min = filled(&state.min_openidea_plugin_version)?;
    is_older(Some(PLUGIN_VERSION), min).then(|| {
        format!(
            "This ASPM plugin ({PLUGIN_VERSION}) is older than ASPM {} needs ({min}). Install a newer build of it.",
            app_text(state).unwrap_or("(unknown version)")
        )
    })
}

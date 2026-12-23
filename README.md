# ASPM (OpenIDEA plugin)

Controls the [ASPM](https://apps.microsoft.com/detail/9P116KDPH87J) Windows desktop app (Apps Script Project Manager) from OpenIDEA. The OpenIDEA counterpart of the WebStorm plugin `aspm/webstorm-plugin-aspm` 1.14.0. All logic stays in the app; the plugin shows its state and sends its commands over `ws://127.0.0.1:47821`.

- **ASPM tool window** (right): laid out like the WebStorm one: the connection, **Add Project**, **Settings**, **Refresh**, the project of this window with all its buttons, and ASPM's live log below. It is a web page (`web/`) in the colours of the IDE's theme.
- **Push, Pull, Run Function in Chrome, Stop, Pin, Archive, Restore, Edit, Delete**, also under **Tools** for the project of this window.
- **ASPM Diff** tab: differences between local and Google, Merge, Stash, Stash Pop, Drop Stash, Discard, conflict resolution and Abort Merge.
- **ASPM Edit** tab: Settings, `.claspignore`, Add Project, Edit Project.
- **Gutter icon** on every global function of a clasp project: push and run it.
- **Conflict markers** get *Diff*, *Use Local* and *Use Google* above them in the editor.
- ASPM's questions (local changes, newer remote code, manifest overwrite, login, enable API) arrive as notifications with buttons, and stay at the top of the tool window until answered. A question about `appsscript.json` also shows what differs and can take Google's version (ASPM 2.14.0).

What differs from the WebStorm plugin: [notes/parity.md](notes/parity.md) (Indonesian).

## Permissions

- `process:powershell` is required, only to find and start the ASPM app.
- `ide.commands` is optional: it lets the plugin run Save All before ASPM reads your files. Without it you are asked to save first.
- Projects in Restricted Mode can't use the plugin.

Needs OpenIDEA 0.1.62 (plugin API 1.25) on Windows and ASPM 2.13.0 (Store: 2.5.0) or newer. With an older ASPM the plugin shows its state and asks for the update, but sends no commands.

## Build

```bash
cargo test
cargo test -- --include-ignored       # also opens a console window for a moment
../.tools/bin/openidea-plugin build   # dist/plugin.wasm, checked like an install
../.tools/bin/openidea-plugin pack    # jund-fauz.aspm-<version>.oiplugin
```

The SDK comes from the OpenIDEA tag in `Cargo.toml`. Keep the version in `plugin.toml` and `Cargo.toml` equal. `WEBSTORM_VERSION` in `src/compat.rs` is the version of the WebStorm plugin this one matches: raise it only after porting that version's changes.

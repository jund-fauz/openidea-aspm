# ASPM (OpenIDEA plugin)

Controls the [ASPM](https://apps.microsoft.com/detail/9P116KDPH87J) Windows desktop app (Apps Script Project Manager) from OpenIDEA. The OpenIDEA counterpart of the WebStorm plugin `aspm/webstorm-plugin-aspm` 1.14.1. All logic stays in the app; the plugin shows its state and sends its commands over `ws://127.0.0.1:47821`.

- **ASPM tool window** (right): laid out like the WebStorm one: the connection, **Add Project**, **Settings**, **Refresh**, the project of this window with all its buttons, and below it ASPM's live log about that project. It is a web page (`web/`) in the colours of the IDE's theme.
- **Push, Pull, Run Function in Chrome, Stop, Pin, Archive, Restore, Edit, Delete**, also under **Tools** for the project of this window.
- **Dialogs** as in the WebStorm plugin: Run Function, Add and Edit Project, Choose Project, `.claspignore`, Settings, Diff (Merge, Stash, Stash Pop, Drop Stash, Discard, Abort Merge), and a three-way Merge with an editable result.
- **Compare Library Versions** (**Versions** in the tool window, or **Tools**): what changed between two versions of a library in `appsscript.json`, or of the project itself. It starts with the version the project uses and the newest one. Needs ASPM 2.19.0 (Store: 2.8.0) and view access to the library.
- **Gutter icon** on every global function of a clasp project: push and run it.
- **Conflict markers** get *Resolve in merge tool*, *Use Local*, *Use Google*, *Abort Merge* and *Diff* above them in the editor.
- ASPM's questions (local changes, newer remote code, manifest overwrite, login, enable API) open their dialog by themselves, in the window of the project. So do the Diff and Merge dialogs when a merge or Stash Pop leaves conflicts. A question about `appsscript.json` shows both sides, and the local one can be edited (ASPM 2.14.0).

What differs from the WebStorm plugin: [notes/parity.md](notes/parity.md) (Indonesian).

## Permissions

- `project.write` is required, to save the result of a merge and `appsscript.json` when you edit it in a question.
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

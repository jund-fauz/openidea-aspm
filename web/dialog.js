// Draws the dialog that the plugin's code describes (`Main::content` in src/dialogs.rs) and sends
// back what was entered. Closing the dialog cancels it.
"use strict";

const root = document.getElementById("dialog");
const send = (message) => openidea.postMessage(JSON.stringify(message));
const act = (id, values) => send({ op: "act", id, ...values });
const close = () => openidea.dialog.close();

/** `props`: `class`, `on` with event listeners, attributes that are strings, and properties. */
function el(tag, props = {}, ...children) {
  const e = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (value == null) continue;
    if (key === "class") e.className = value;
    else if (key === "on") for (const [name, fn] of Object.entries(value)) e.addEventListener(name, fn);
    else if (key in e) e[key] = value;
    else e.setAttribute(key, value);
  }
  e.append(...children.filter((c) => c != null));
  return e;
}

const button = (label, click, props) => el("button", { type: "button", textContent: label, on: { click }, ...props });
const text = (value, style = "") => el("div", { class: `text ${style}`, textContent: value });
const row = (...children) => el("div", { class: "row" }, ...children);
const field = (value, props) => el("input", { type: "text", value, spellcheck: false, ...props });

function check(label, checked, change) {
  const box = el("input", { type: "checkbox", checked, on: { change: () => change?.() } });
  return { box, node: el("label", { class: "row" }, box, label) };
}

const space = () => el("span", { class: "space" });

/** The default button, which Enter presses. */
let primary = null;
/** Turns the controls on again after a request that failed. */
let idle = () => {};

function ok(label, click) {
  primary = button(label, click, { class: "primary" });
  return primary;
}

const footer = (left, ...buttons) => row(...left, space(), ...buttons);

/** Sends the values once; until the answer there is nothing to press. */
function save(id, values) {
  primary.disabled = true;
  act(id, values);
}

/** A list with one selected row. */
function list({ items, label, empty, selected = 0, select = () => {}, open = () => {} }) {
  const node = el("div", { class: "list fill", role: "listbox", tabIndex: 0 });
  let at = -1;
  const mark = (i) => {
    node.children[at]?.setAttribute("aria-selected", "false");
    at = i;
    node.children[i]?.setAttribute("aria-selected", "true");
    node.children[i]?.scrollIntoView({ block: "nearest" });
  };
  const set = (next, i) => {
    items = next;
    node.replaceChildren(
      ...items.map((item, i) =>
        el("div", {
          class: "item",
          role: "option",
          textContent: label(item),
          on: { click: () => (mark(i), select(item)), dblclick: () => open(item) },
        }),
      ),
    );
    if (!items.length) node.append(el("div", { class: "empty", textContent: empty }));
    at = -1;
    if (items.length && i >= 0) mark(i);
  };
  node.addEventListener("keydown", (e) => {
    const step = { ArrowUp: -1, ArrowDown: 1 }[e.key];
    if (!step || !items.length) return;
    e.preventDefault();
    mark(Math.min(items.length - 1, Math.max(0, at + step)));
    select(items[at]);
  });
  set(items, selected);
  return { node, set, get: () => items[at] };
}

/** The rows of Settings and .claspignore: Remove on each, and a field to add one. */
function entries(items, placeholder, empty) {
  items = [...items];
  const rows = el("div", { class: "list fill" });
  const note = el("div", { class: "grey", textContent: "\u00a0" });
  const input = field("", { placeholder, autofocus: true });
  const typed = () => input.value.trim();
  const addButton = button("Add", () => add(), { disabled: true });
  const draw = () => {
    rows.replaceChildren(
      ...items.map((item, i) =>
        el(
          "div",
          { class: "entry" },
          el("span", { textContent: item, title: item }),
          button("Remove", () => (items.splice(i, 1), say(""), draw()), { "aria-label": `Remove ${item}` }),
        ),
      ),
    );
    if (!items.length) rows.append(el("div", { class: "empty", textContent: empty }));
  };
  const say = (message) => (note.textContent = message || "\u00a0");
  const add = () => {
    const item = typed();
    if (!item) return;
    const known = items.includes(item);
    if (!known) items.push(item);
    input.value = "";
    addButton.disabled = true;
    say(known ? `Already in the list: ${item}` : "");
    draw();
    if (!known) rows.scrollTop = rows.scrollHeight;
  };
  input.addEventListener("input", () => {
    addButton.disabled = !typed();
    if (typed()) say("");
  });
  input.addEventListener("keydown", (e) => {
    if (e.key !== "Enter") return;
    e.stopPropagation();
    add();
  });
  draw();
  return {
    nodes: [rows, row(input, addButton), note],
    // What is still in the field is saved too
    get: () => (typed() && !items.includes(typed()) ? [...items, typed()] : items),
    set: (next) => {
      items = [...next];
      input.value = "";
      addButton.disabled = true;
      say("");
      draw();
    },
  };
}

// ---- Texts side by side ----

const lineCount = (value) => value.split("\n").length - (value.endsWith("\n") ? 1 : 0);
const shown = (value) => (value.endsWith("\n") ? value.slice(0, -1) : value);

/** A block of a text that can be edited, in a cell as high as its row. Only the `last` block of a text
 * may have no line end. */
function editor(value, style, last, changed) {
  let exact = value;
  let end = "\n";
  const area = el("textarea", { class: "code", spellcheck: false, wrap: "off" });
  const cell = el("div", { class: style }, area);
  const fit = () => {
    const lines = exact === "" && document.activeElement !== area ? 0 : area.value.split("\n").length;
    area.style.height = `${lines * 18 || 3}px`;
  };
  const set = (next) => {
    exact = next;
    if (last) end = next === "" || next.endsWith("\n") ? "\n" : "";
    area.value = shown(next);
    fit();
  };
  area.addEventListener("input", () => {
    exact = area.value === "" ? "" : area.value + end;
    fit();
    changed?.();
  });
  area.addEventListener("focus", fit);
  area.addEventListener("blur", fit);
  set(value);
  return { area, cell, set, get: () => exact };
}

const code = (value, style) =>
  el("pre", { class: `code ${style}`, textContent: lineCount(value) ? `${shown(value)}\n` : "" });

const heads = (...labels) => labels.map((h) => el("div", { class: "head", textContent: h }));

/** Google on the left, the local text on the right. */
function compare({ left, right, blocks, editable }) {
  const editors = blocks.map((b, i) => {
    const local = editor(b.right, b.kind === "same" ? "" : "right", i === blocks.length - 1);
    local.area.readOnly = !editable;
    return local;
  });
  const rows = blocks.flatMap((b, i) => {
    const local = editors[i];
    const style = local.cell.className;
    const take = button("»", () => local.set(b.left), { title: "Take Google's version of this change" });
    return [code(b.left, style), el("div", { class: `gutter ${style}` }, style && editable ? take : null), local.cell];
  });
  return {
    node: el("div", { class: "blocks two fill" }, ...heads(left, "", right), ...rows),
    get: () => editors.map((e) => e.get()).join(""),
  };
}

// ---- The dialogs ----

let selectedFile = null;
let selectedChange = null;
let lastDiff = null;

const dialogs = {
  run({ title, functions }) {
    const name = field(functions[0]?.[0] ?? "", { autofocus: true });
    const hint = text("", "grey");
    const run = () => act("run", { name: name.value, push: push.box.checked, reload: reload.box.checked });
    const all = list({
      items: functions,
      label: ([fn]) => fn,
      select: ([fn]) => {
        name.value = fn;
        describe();
      },
      open: run,
    });
    const push = check("Push local code first (save & clasp push)", true, () => {
      if (push.box.checked) reload.box.checked = true;
      reload.box.disabled = push.box.checked;
    });
    const reload = check("Reload the editor tab first (picks up pushed code)", true);
    reload.box.disabled = true;
    reload.node.title = "Always reloaded when pushing before run";
    const describe = () => {
      const exact = functions.find(([fn]) => fn === name.value.trim());
      hint.textContent = exact
        ? `in ${exact[1]}.gs`
        : "Not in the local clone: the extension will search every file";
      return exact;
    };
    name.addEventListener("input", () => {
      const exact = describe();
      const filter = name.value.trim().toLowerCase();
      const items = exact ? functions : functions.filter(([fn]) => fn.toLowerCase().includes(filter));
      all.set(items, exact ? items.indexOf(exact) : -1);
    });
    describe();
    return [
      text(title, "bold"),
      row("Function:", name),
      hint,
      functions.length
        ? all.node
        : text("No local .gs/.js/.ts functions found; enter a function name above.", "grey fill"),
      push.node,
      reload.node,
      footer([], ok("Run in Chrome", run), button("Cancel", close)),
    ];
  },

  project({ input, busy, details }) {
    const query = field(input, { autofocus: true });
    const fetch = button("Fetch Info", () => {
      if (fetch.disabled) return;
      wait(true);
      act("fetch", { input: query.value });
    });
    const wait = (on) => {
      fetch.disabled = on;
      fetch.textContent = on ? "Fetching..." : "Fetch Info";
    };
    query.addEventListener("keydown", (e) => {
      if (e.key !== "Enter") return;
      e.stopPropagation();
      fetch.click();
    });
    wait(busy);
    const nodes = [row("ID / URL / Title:", query, fetch)];
    let values = () => ({});
    if (details) {
      const title = field(details.title);
      const version = el("select", {}, ...details.versions.map((v) => el("option", { value: v, textContent: v })));
      version.value = details.version;
      const description = text("", "grey");
      const path = field(details.path);
      const describe = () => {
        const own = details.descriptions[version.value]?.trim();
        description.textContent = own || "Latest version from Google Apps Script";
      };
      const suggest = () => {
        if (title.value.trim()) act("suggest", { title: title.value, version: version.value });
      };
      title.addEventListener("input", suggest);
      version.addEventListener("change", () => (describe(), suggest()));
      describe();
      suggested = (value) => value?.trim() && (path.value = value);
      values = () => ({ title: title.value, version: version.value, path: path.value });
      const rows = { "Script Title:": title, "Version:": version, "Description:": description, "Local Path:": path };
      nodes.push(el("div", { class: "fields" }, ...Object.entries(rows).flat()));
    }
    const done = ok("Save Project", () => save("save", { input: query.value, ...values() }));
    done.disabled = !details;
    idle = () => {
      wait(false);
      done.disabled = !details;
    };
    return [...nodes, el("div", { class: "fill" }), footer([], done, button("Cancel", close))];
  },

  pick({ matches }) {
    const use = () => act("use", { script: all.get().id });
    const all = list({ items: matches, label: (m) => m.name, open: use });
    for (const [i, m] of matches.entries()) all.node.children[i].title = m.id;
    return [
      text(`${matches.length} projects match. Pick the right one:`),
      all.node,
      footer([], ok("Use Selected", use), button("Cancel", close)),
    ];
  },

  claspignore({ title, exists, entries: rules, defaults, keep }) {
    const editor = entries(
      rules,
      "e.g. **/test/**",
      "No rules: saving removes .claspignore, so clasp uses its defaults.",
    );
    const box = check("Keep .claspignore on Pull (applies to all projects)", keep);
    return [
      text(title, "grey"),
      text("Files clasp push should ignore", "bold"),
      el(
        "div",
        { class: "grey" },
        "Rules apply from top to bottom; start a rule with ",
        el("b", { textContent: "!" }),
        " to push matching files.",
        ...(exists
          ? []
          : [
              el("br"),
              "This project has no .claspignore yet: these are clasp's defaults, and a saved file replaces all of them.",
            ]),
      ),
      ...editor.nodes,
      box.node,
      footer(
        [button("Reset Default", () => editor.set(defaults))],
        ok("Save", () => save("save", { entries: editor.get(), keep: box.box.checked })),
        button("Cancel", close),
      ),
    ];
  },

  settings({ settings, defaults }) {
    const kept = entries(settings.preserved, "e.g. docs/notes.txt", "No entries: Pull removes everything.");
    const option = (label, key) => {
      const days = field("", { class: "days", inputMode: "numeric" });
      const box = check(label, false, () => (days.disabled = !box.box.checked));
      const set = (s) => {
        box.box.checked = s[`${key}_enabled`];
        days.disabled = !box.box.checked;
        days.value = Math.max(1, s[`${key}_days`]);
      };
      set(settings);
      return { box: box.box, days, set, node: row(box.node, days, "days") };
    };
    const archive = option("Archive untouched scripts after", "auto_archive");
    const remove = option("Delete from archive list after", "auto_delete_archived");
    const reset = () => {
      kept.set(defaults.preserved);
      archive.set(defaults);
      remove.set(defaults);
    };
    const values = () => ({
      preserved: kept.get(),
      archive: archive.box.checked,
      archive_days: archive.days.value,
      delete: remove.box.checked,
      delete_days: remove.days.value,
    });
    return [
      text("Files/folders to keep on Pull", "bold"),
      text("Paths are relative to the project folder.", "grey"),
      ...kept.nodes,
      text("Auto-Archive", "bold"),
      archive.node,
      remove.node,
      text("Pinned scripts are excluded. Local folders on disk are never deleted.", "grey"),
      footer(
        [button("Reset Default", reset)],
        ok("Save", () => save("save", values())),
        button("Cancel", close),
      ),
    ];
  },

  diff(d) {
    const conflicts = d.merge?.files ?? [];
    const paths = d.files.map((f) => f.path);
    // The list is empty while it loads; the selection is for the new one
    if (paths.length && !paths.includes(selectedFile)) selectedFile = paths[0];
    // Resolve and Use ... act on the selected file
    if (conflicts.length && !conflicts.includes(selectedFile)) {
      selectedFile = conflicts.find((c) => paths.includes(c)) ?? selectedFile;
    }
    const on = (id) => () => act(id, { file: selectedFile });
    const theirs = d.merge?.theirs;
    const own = [
      button("Resolve...", on("resolve"), { title: "Open the selected conflicted file in the 3-way merge tool" }),
      button("Use Local", on("use_local"), {
        title: `Keep your local version of the selected file (drops ${theirs}'s change)`,
      }),
      button(`Use ${theirs}`, on("use_theirs"), {
        title: `Take ${theirs}'s version of the selected file (drops your change)`,
      }),
    ];
    const enable = () => own.forEach((b) => (b.disabled = !d.ready || !conflicts.includes(selectedFile)));
    enable();
    const files = list({
      items: d.files,
      label: (f) => `${f.path}   —   ${f.summary}`,
      empty: d.empty,
      selected: paths.indexOf(selectedFile),
      select: (f) => {
        selectedFile = f.path;
        enable();
      },
      open: on("show"),
    });
    const tool = (label, id, enabled, title) => button(label, on(id), { disabled: !enabled, title });
    const panel =
      conflicts.length > 0 &&
      el(
        "div",
        { class: "merging" },
        el(
          "div",
          { class: "text" },
          el("b", { textContent: "Merge in progress" }),
          `: ${conflicts.length} file(s) still in conflict: ${conflicts.join(", ")}\n` +
            "Resolve each one, then Push. Abort Merge undoes the whole merge.",
        ),
        row(...own, tool("Abort Merge", "abort_merge", d.ready, "Put every file back as it was before the merge")),
      );
    const stashed = d.ready && d.stashes > 0;
    return [
      text(d.title, "bold"),
      text(d.status, d.error ? "error" : ""),
      panel || null,
      files.node,
      row(
        tool("Show Diff", "show", paths.includes(selectedFile), "Open the selected file in the diff viewer (Google on the left, local on the right)"),
        tool("Refresh", "refresh", d.ready),
        tool("Pull", "pull", d.ready, "Replace local files with the code on Google"),
        tool("Push", "push", d.ready, "Send local files to Google (clasp push)"),
      ),
      row(
        tool("Merge", "merge", d.merge_on, "Bring Google's changes into your local files (3-way merge, conflicts get markers)"),
        tool("Stash", "stash", d.local_on, "Put local changes aside and go back to the last sync"),
        tool(
          d.stashes ? `Stash Pop (${d.stashes})` : "Stash Pop",
          "stash_pop",
          stashed,
          d.stash ? `Apply the newest stash: ${d.stash}` : "No stash saved",
        ),
        tool("Drop Stash", "stash_drop", stashed, "Delete the newest stash"),
        tool("Discard", "discard", d.local_on, "Restore changed files to the last sync (new files are kept)"),
        space(),
        button("Close", close),
      ),
    ];
  },

  versions(d) {
    // The keyboard focus finds them again by their id after drawing
    const choice = (id, items, value, change) => {
      const node = el("select", { id, disabled: !items.length, on: { change } });
      node.append(...items.map((item) => el("option", { value: item.id, textContent: item.label, title: item.label })));
      node.value = value;
      return node;
    };
    const sources = d.sources.map((label, i) => ({ id: String(i), label }));
    const source = choice("source", sources, String(d.source), () => act("source", { source: Number(source.value) }));
    const choose = () => act("choose", { from: from.value, to: to.value });
    const from = choice("from", d.versions, d.from, choose);
    const to = choice("to", d.versions, d.to, choose);
    const fields = { "Library:": source, "From:": from, "To:": to };
    const paths = d.files.map((f) => f.path);
    if (paths.length && !paths.includes(selectedChange)) selectedChange = paths[0];
    const open = () => act("show", { file: selectedChange });
    const files = list({
      items: d.files,
      label: (f) => `${f.path}   —   ${f.change}`,
      empty: d.empty,
      selected: paths.indexOf(selectedChange),
      select: (f) => (selectedChange = f.path),
      open,
    });
    // Enter goes on with the next step: compare, then open a file
    const found = d.files.length > 0;
    const style = (on) => ({ class: on ? "primary" : "" });
    const compare = button("Compare", () => act("compare"), { id: "compare", disabled: !d.comparable, ...style(!found) });
    const show = button("Show Diff", open, {
      id: "show",
      disabled: !found,
      title: "Open the selected file in the diff viewer (the From version on the left)",
      ...style(found),
    });
    primary = found ? show : compare;
    return [
      d.note ? text(d.note, "grey") : null,
      el(
        "div",
        { class: "fields" },
        ...Object.entries(fields).flatMap(([label, node]) => [el("label", { textContent: label, htmlFor: node.id }), node]),
      ),
      el("div", { class: `text ${d.error ? "error" : ""}`, role: "status", textContent: d.status || "\u00a0" }),
      files.node,
      footer(
        d.stuck
          ? [
              button("Try Again", () => act("retry"), { id: "retry" }),
              button("Open in Apps Script", () => act("script"), { id: "script" }),
            ]
          : [],
        compare,
        show,
        button("Close", close, { id: "close" }),
      ),
    ];
  },

  question({ title, name, question, files = [], hint, link, diff, buttons, cancel }) {
    const texts = diff && compare(diff);
    const answer = (id) => act(id, texts && diff.editable ? { text: texts.get() } : {});
    const [first, ...others] = buttons;
    return [
      title ? text(title, "bold") : null,
      name ? text(name, "bold") : null,
      el("div", { class: `text ${texts ? "" : "fill scroll"}` }, question, ...files.slice(0, 10).map((f) => `\n${f}`),
        files.length > 10 ? `\n... and ${files.length - 10} more` : ""),
      hint ? text(hint, "grey") : null,
      texts?.node,
      link ? row(button(link.label, () => act(link.id))) : null,
      footer(
        [],
        ok(first.label, () => answer(first.id)),
        ...others.map((b) => button(b.label, () => answer(b.id))),
        button(cancel, close),
      ),
    ];
  },

  /** The result starts as the last sync; changes are accepted into it, ignored, or typed. */
  merge({ title, left, middle, right, blocks }) {
    const status = el("span", { class: "grey" });
    const rows = [];
    const results = [];
    const changes = [];
    let current = null;
    let sure = false;

    const add = (b, i) => {
      const style = b.kind === "same" ? "" : b.kind;
      const result = editor(b.base, style, i === blocks.length - 1, () => finish());
      const sides = {
        left: { cell: code(b.left, style === "right" ? "" : style), gutter: el("div", { class: "gutter" }) },
        right: { cell: code(b.right, style === "left" ? "" : style), gutter: el("div", { class: "gutter" }) },
      };
      rows.push(sides.left.cell, sides.left.gutter, result.cell, sides.right.gutter, sides.right.cell);
      results.push(result);
      // The sides neither accepted nor ignored yet
      const waiting = new Set({ left: ["left"], right: ["right"], both: ["right"], conflict: ["left", "right"] }[style]);
      let taken = false;
      const settle = (side) => {
        waiting.delete(side);
        sides[side].gutter.replaceChildren();
        sides[side].cell.classList.add("done");
        if (!waiting.size) result.cell.className = "";
      };
      const finish = () => {
        waiting.forEach(settle);
        update();
      };
      const take = (side) => {
        // The second side of a conflict goes below the first
        result.set(taken ? result.get() + b[side] : b[side]);
        taken = true;
        settle(side);
        update();
      };
      for (const side of waiting) {
        const accept = button(side === "left" ? "»" : "«", () => take(side), { title: "Accept this change" });
        const ignore = button("✕", () => (settle(side), update()), { title: "Ignore this change" });
        sides[side].gutter.append(...(side === "left" ? [ignore, accept] : [accept, ignore]));
      }
      const whole = (side) => {
        result.set(b[side]);
        finish();
      };
      changes.push({ conflict: style === "conflict", area: result.area, waiting, take, whole });
    };

    const open = () => changes.filter((c) => c.waiting.size);
    const update = () => {
      const left = open();
      const conflicts = left.filter((c) => c.conflict).length;
      status.textContent = left.length
        ? `${left.length - conflicts} change(s) and ${conflicts} conflict(s) left`
        : "All changes have been processed.";
      easy.disabled = left.length === conflicts;
      next.disabled = !left.length;
      sure = false;
      apply.textContent = "Apply";
    };
    const easy = button("Apply Non-Conflicting Changes", () => {
      for (const c of open()) if (!c.conflict) c.take([...c.waiting][0]);
    });
    const next = button("Next Change", () => {
      const left = open();
      current = left[(left.indexOf(current) + 1) % left.length];
      current.area.scrollIntoView({ block: "center" });
    });
    const apply = ok("Apply", () => {
      if (open().length && !sure) {
        sure = true;
        status.textContent = "Some changes are neither accepted nor ignored. The result has the last sync's text there.";
        apply.textContent = "Apply Anyway";
        return;
      }
      save("apply", { text: results.map((r) => r.get()).join("") });
    });
    const accept = (side) => () => changes.forEach((c) => c.whole(side));
    blocks.forEach(add);
    update();
    return [
      text(title, "bold"),
      row(easy, next, status),
      el("div", { class: "blocks three fill" }, ...heads(left, "", middle, "", right), ...rows),
      footer(
        [button("Accept Left", accept("left")), button("Accept Right", accept("right"))],
        apply,
        button("Cancel", close),
      ),
    ];
  },
};

let suggested = () => {};

function show(dialog) {
  if (dialog.kind === "diff") {
    // Every line of ASPM's log asks to draw again
    const drawn = JSON.stringify(dialog);
    if (drawn === lastDiff) return;
    lastDiff = drawn;
  }
  suggested = () => {};
  primary = null;
  idle = () => primary && (primary.disabled = false);
  const scrolled = root.querySelector(".list")?.scrollTop ?? 0;
  const focused = document.activeElement?.id;
  root.replaceChildren(...dialogs[dialog.kind](dialog).filter(Boolean));
  if (dialog.kind === "diff") root.querySelector(".list").scrollTop = scrolled;
  else (document.getElementById(focused) ?? root.querySelector("[autofocus]"))?.focus();
}

document.addEventListener("keydown", (e) => {
  if (e.key !== "Enter" || e.isComposing || e.target.matches("textarea, button, select")) return;
  if (primary && !primary.disabled) primary.click();
});

openidea.onMessage((text) => {
  const message = JSON.parse(text);
  switch (message.op) {
    case "changed":
      return send({ op: "get" });
    case "show":
      return show(message.dialog);
    case "idle":
      return idle();
    case "path":
      return suggested(message.path);
    case "close":
      return close();
  }
});

send({ op: "get" });

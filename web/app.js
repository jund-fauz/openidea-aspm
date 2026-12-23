// Draws what the plugin's code sends (`Main::page` in src/ui.rs) and sends back what is clicked.
"use strict";

const MAX_LOG = 200_000;
const $ = (id) => document.getElementById(id);
const send = (message) => openidea.postMessage(JSON.stringify(message));

function element(tag, className, text) {
  const e = document.createElement(tag);
  if (className) e.className = className;
  if (text) e.textContent = text;
  return e;
}

function button({ id, label, tip, enabled = true, style }, key) {
  const b = element("button", style, label);
  b.type = "button";
  b.dataset.id = id;
  b.disabled = !enabled;
  if (tip) b.title = tip;
  b.addEventListener("click", () => send({ op: "command", id, key }));
  return b;
}

function card({ key, title, tip, note, style, buttons }) {
  const c = element("div", `card ${style ?? ""}`);
  const heading = element("div", "title", title);
  if (tip) heading.title = tip;
  c.append(heading);
  if (note) c.append(element("div", "note", note));
  const links = buttons.filter((b) => b.style === "link");
  const others = buttons.filter((b) => b.style !== "link");
  if (others.length) {
    const grid = element("div", "grid");
    grid.append(...others.map((b) => button(b, key)));
    c.append(grid);
  }
  for (const l of links) {
    const line = element("div", "note");
    line.append(button(l, key));
    c.append(line);
  }
  return c;
}

function banner({ text, buttons }) {
  const b = element("div", "banner");
  b.append(element("span", "", text), ...buttons.map((x) => button(x)));
  return b;
}

function draw(page) {
  // Drawing again must not take the keyboard focus from a button
  const focused = document.activeElement?.dataset?.id;
  $("status").textContent = page.status;
  $("status").className = page.tone;
  $("launch").replaceChildren(...page.launch.map((b) => button(b)));
  $("actions").replaceChildren(...page.actions.map((b) => button(b)));
  $("banners").replaceChildren(...page.banners.map(banner));
  $("list").replaceChildren(card(page.card));
  if (focused) document.querySelector(`button[data-id="${CSS.escape(focused)}"]`)?.focus();
}

const log = $("log-text");
// The number of the next log line to ask for, and the project the shown lines are about
let seen = null;
let project = null;

const get = () => send({ op: "get", seen, project });

function showLog(news) {
  // Two answers may bring the same lines: only the one that starts where this log ends counts
  if (!news.reset && news.from !== seen) return;
  const atEnd = news.reset || log.scrollHeight - log.scrollTop - log.clientHeight < 30;
  if (news.reset) log.textContent = "";
  log.append(news.text);
  if (log.textContent.length > MAX_LOG) log.textContent = log.textContent.slice(-MAX_LOG);
  else if (log.childNodes.length > 500) log.normalize();
  if (atEnd) log.scrollTop = log.scrollHeight;
  seen = news.seen;
  project = news.project;
}

openidea.onMessage((text) => {
  const message = JSON.parse(text);
  if (message.op === "changed") return get(); // what to show depends on the window's project
  if (message.op !== "page") return;
  draw(message.page);
  showLog(message.log);
});

$("clear").addEventListener("click", () => send({ op: "clear-log" }));

// ---- The divider between the project and the log ----

const divider = $("divider");
const split = $("split");

function resize(height) {
  const max = split.clientHeight;
  const share = Math.min(0.85, Math.max(0.1, height / max));
  split.style.setProperty("--list", `${share * 100}%`);
}

divider.addEventListener("pointerdown", (e) => {
  divider.setPointerCapture(e.pointerId);
  e.preventDefault();
});
divider.addEventListener("pointermove", (e) => {
  if (divider.hasPointerCapture(e.pointerId)) resize(e.clientY - split.getBoundingClientRect().top);
});
divider.addEventListener("keydown", (e) => {
  const step = { ArrowUp: -20, ArrowDown: 20 }[e.key];
  if (!step) return;
  resize($("list").offsetHeight + step);
  e.preventDefault();
});

get();

// The window's page. It draws one state document, which the bridge returns
// and the window program pushes, and every action goes back through the
// bridge.

// The words: both catalogs, from the frame's #words element, which the
// service fills, and demo_words.js in the demo. They are read before the
// first document, which the window program can hand over at once.
const CATALOGS = (() => {
  const slot = document.getElementById("words");
  const filled = slot ? JSON.parse(slot.textContent || "{}") : {};
  return { en: filled.en || {}, "zh-CN": filled["zh-CN"] || {} };
})();
const DEFAULT_LANGUAGE = "en";
let language = "zh-CN";

const PAGES = ["repositories", "storages", "settings"];
// The site kinds the add card offers, each with its host.
const SITE_KINDS = [
  { key: "github", name: "GitHub", detail: "github.com" },
];
const THEMES = ["system", "dark", "light"];
const LANGUAGES = [
  { key: "zh-CN", name: "简体中文" },
  { key: "en", name: "English" },
];
const ICONS = {
  repositories: "M4 5h16v4H4zM4 11h16v4H4zM4 17h16v2H4z",
  storages: "M4 7c0-1.7 3.6-3 8-3s8 1.3 8 3-3.6 3-8 3-8-1.3-8-3zm0 0v10c0 1.7 3.6 3 8 3s8-1.3 8-3V7M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3",
  settings: "M4 7h10M18 7h2M4 17h2M10 17h10M16 5v4M8 15v4",
};
// The gap between a picker and its list, and the margin the list keeps from
// the window's edge.
const PICKER_GAP_PX = 4;
const PICKER_EDGE_PX = 12;
const ARM_MS = 5000;
// The characters of a commit's id a list of versions shows, as the command
// line prints it.
const COMMIT_ID_LENGTH = 10;
// The rule of an export's passphrase and its estimate, as
// gluono/core/src/config/export_passphrase.rs judges it: the fewest characters,
// each class's pool, and the bits from which a passphrase is fair, good and
// strong.
const PASSPHRASE_LENGTH_MIN = 8;
const PASSPHRASE_POOLS = { lowercase: 26, uppercase: 26, digit: 10, symbol: 33 };
const PASSPHRASE_GRADE_BITS = [["strong", 100], ["good", 80], ["fair", 60]];
// The meter of each grade: its word, its tone and how full it is. A grade
// that meets the rule fills by its bits.
const PASSPHRASE_METERS = {
  too_short: ["passphrase.grade_too_short", "meter_bad", 10],
  too_plain: ["passphrase.grade_too_plain", "meter_bad", 25],
  weak: ["passphrase.grade_weak", "meter_bad", null],
  fair: ["passphrase.grade_fair", "meter_warn", null],
  good: ["passphrase.grade_good", "meter_accent", null],
  strong: ["passphrase.grade_strong", "meter_ok", null],
};
// The word of whose credential helper git runs for the service.
const HELPER_WORDS = { gluono: "settings.helper_gluono", other: "settings.helper_other",
  unset: "settings.helper_unset" };
const DARK_SCHEME = window.matchMedia("(prefers-color-scheme: dark)");

const view = { page: "repositories", storage: null, repository: null, filter: "",
  site_kind: "github", grouping: {}, armed: null, is_init_open: false };

// A destructive button arms on its first press and acts on a second press
// within 5 s; a press anywhere else disarms it.
let armed_timer = null;
function arm(key) {
  view.armed = key;
  clearTimeout(armed_timer);
  armed_timer = setTimeout(() => { view.armed = null; draw(); }, ARM_MS);
  draw();
}
document.addEventListener("mousedown", (event) => {
  if (view.armed && !event.target.closest("button.armed")) {
    view.armed = null;
    clearTimeout(armed_timer);
    draw();
  }
}, true);

// The last document the bridge gave, and its text.
let state = null;
let state_text = "";

// Whether a press runs, from its mousedown to its click, and whether a draw
// waits for it to end. A draw in between replaces the button under the
// pointer, and the click never fires.
let is_press_held = false;
let is_draw_owed = false;
let press_end_timer = null;
window.addEventListener("mousedown", () => {
  clearTimeout(press_end_timer);
  is_press_held = true;
}, true);
window.addEventListener("click", () => { is_press_held = false; }, true);
window.addEventListener("mouseup", () => {
  clearTimeout(press_end_timer);
  press_end_timer = setTimeout(() => { is_press_held = false; settle(); }, 0);
}, true);
document.addEventListener("focusout", () => setTimeout(settle, 0));

// The dialogs open, bottom first, each with its redraw and whether it
// follows every document.
const dialogs = [];

// Takes a document: it becomes the state, and the page draws it when no
// press runs and no field of the page is being typed in. A document older
// than the state, as an action's answer that arrives after a later
// document of the stream, is dropped.
function present(next) {
  if (!next || !next.machine) return;
  if (state && next.revision < state.revision) return;
  const text = JSON.stringify(next);
  if (text === state_text) return;
  state = next;
  state_text = text;
  apply_appearance();
  is_draw_owed = true;
  settle();
  ask_init();
}

// Opens the init dialog at a document of an account that is not set up,
// with no init running, unless it is open.
function ask_init() {
  const init = state.machine.init;
  if (view.is_init_open || !init || init.is_done || init.job) return;
  view.is_init_open = true;
  init_dialog();
}

// The window program calls this with every document of the stream.
window.gluono_state = present;

// Draws a document that waits, when nothing holds it back.
function settle() {
  if (!is_draw_owed || is_press_held) return;
  const active = document.activeElement;
  const content = document.getElementById("content");
  if (active && active.tagName === "INPUT" && content.contains(active)) return;
  is_draw_owed = false;
  draw();
  for (const open of dialogs) if (open.is_live()) open.redraw();
}

// Asks the service for an action. A document in the answer is drawn, and a
// code is returned for the caller to show.
async function ask(action, parameters) {
  const answer = await window.gluono_bridge.ask(action, parameters || {});
  if (answer && answer.code) return answer;
  present(answer);
  return null;
}

function word(key, params) {
  const chosen = CATALOGS[language] || {};
  let text = chosen[key] !== undefined ? chosen[key] : CATALOGS[DEFAULT_LANGUAGE][key];
  if (text === undefined) return key;
  for (const name of Object.keys(params || {})) {
    text = text.split("{" + name + "}").join(params[name]);
  }
  return text;
}

// The wording of a failure of the document or of an answer.
function failure_word(failure) {
  return word("code." + failure.code, failure.parameters);
}

function size(bytes) {
  if (!bytes) return "0";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const text = value.toFixed(value >= 100 || unit === 0 ? 0 : 1).replace(/\.0$/, "");
  return text + " " + units[unit];
}

// The strength of a passphrase: the characters times the bits of the pool
// of the classes present, its grade, and the code of the first part of the
// rule it misses, or null.
function passphrase_strength(text) {
  const characters = Array.from(text);
  const has = { lowercase: /[a-z]/.test(text), uppercase: /[A-Z]/.test(text),
    digit: /[0-9]/.test(text), symbol: characters.some((c) => !/^[A-Za-z0-9]$/.test(c)) };
  const pool = Object.keys(PASSPHRASE_POOLS)
    .reduce((sum, name) => sum + (has[name] ? PASSPHRASE_POOLS[name] : 0), 0);
  const bits = pool ? Math.floor(characters.length * Math.log2(pool)) : 0;
  const shortfall = characters.length < PASSPHRASE_LENGTH_MIN ? "passphrase_too_short"
    : !has.lowercase ? "passphrase_lowercase_missing"
      : !has.uppercase ? "passphrase_uppercase_missing"
        : !has.digit ? "passphrase_digit_missing" : null;
  const reached = PASSPHRASE_GRADE_BITS.find(([, least]) => bits >= least);
  const grade = shortfall === "passphrase_too_short" ? "too_short"
    : shortfall ? "too_plain" : reached ? reached[0] : "weak";
  return { bits, grade, shortfall };
}

// A moment in seconds since the epoch, as the local date and time.
function moment(seconds) {
  const date = new Date(seconds * 1000);
  const two = (number) => String(number).padStart(2, "0");
  return date.getFullYear() + "-" + two(date.getMonth() + 1) + "-" + two(date.getDate())
    + " " + two(date.getHours()) + ":" + two(date.getMinutes());
}

// One element: its tag with classes after dots, its attributes, its children.
function h(spec, attrs, ...children) {
  const [tag, ...classes] = spec.split(".");
  const node = document.createElement(tag || "div");
  if (classes.length) node.className = classes.join(" ");
  for (const [name, value] of Object.entries(attrs || {})) {
    if (name.startsWith("on")) node[name] = value;
    else if (value === true) node.setAttribute(name, "");
    else if (value !== false && value != null) node.setAttribute(name, value);
  }
  for (const child of children.flat(Infinity)) {
    if (child == null || child === false) continue;
    node.append(child.nodeType ? child : document.createTextNode(child));
  }
  return node;
}

// A field a person types a name, a path, a pattern, a key or a message
// into: the system changes no letter of it as it is typed.
function text_input(attrs) {
  return h("input", { autocapitalize: "off", autocorrect: "off", spellcheck: "false", ...attrs });
}

function button(look, key, onclick, attrs) {
  return h("button" + (look ? "." + look : ""), { type: "button", onclick, ...attrs },
    word(key));
}

// A button that is its job's indicator while the job runs: a spinner, the
// in-progress word, and no press.
function job_button(look, key, job, onclick, attrs) {
  if (!job) return button(look, key, onclick, attrs);
  return h("button" + (look ? "." + look : ""), { type: "button", disabled: true },
    h("span.spin"), job_word(job));
}

// The in-progress word of a job: a configure's and a clone's name their
// step.
function job_word(job) {
  const key = job.step ? "job." + job.kind + "_" + job.step : "job." + job.kind;
  return word(key, { percent: job.percent || 0 });
}

// The line of a running transfer: the percentage, the objects, the bytes
// and the rate when git-lfs measured one. A size keeps its number and its
// unit on one line.
function transfer_line(job) {
  const transfer = job.transfer;
  const unbroken = (bytes) => size(bytes).replace(" ", "\u00a0");
  return word(transfer.rate ? "transfer.progress" : "transfer.progress_no_rate", {
    percent: job.percent || 0, objects: transfer.objects, total: transfer.objects_total,
    size: unbroken(transfer.bytes), rate: unbroken(transfer.rate) });
}

// A card: its header, the title in the card-title style with what it is
// about beside it in mono, and the card's own action at its right; then its
// contents. A dialog's title is the grey panel label instead.
function card(title, sub, ...children) {
  return card_with_action(title, sub, null, ...children);
}

function card_with_action(title, sub, action, ...children) {
  return h(".card", null,
    h(".card_header", null,
      h("h2", null, title, sub ? h("span.title_sub.cut", { title: sub }, h("span", null, sub)) : null),
      action),
    ...children);
}

// A path, an address or a pattern on one line. Its last part stays whole,
// and what is before it is cut with an ellipsis when the line is too narrow.
function path_line(spec, text) {
  const cut = text.lastIndexOf("/", text.length - 2);
  const line = h(spec + ".path_line", { title: text },
    cut > 0 ? cut_text("span.path_head", text.slice(0, cut)) : null,
    cut_text("span.path_tail", cut > 0 ? text.slice(cut) : text));
  if (cut > 0 && path_line_watch) path_line_watch.observe(line);
  return line;
}

// Watches each path line with a head, and moves its tail against the
// ellipsis of its head whenever the line's size changes.
const path_line_watch = typeof ResizeObserver === "function"
  ? new ResizeObserver(fit_path_lines) : null;

// The page font's ellipsis width, by the font of the box that draws it.
const ellipsis_widths = new Map();

// Moves the tail of each cut path line left by the room its head leaves
// after the ellipsis, and puts back the tail of a line no longer cut. Every
// line is measured before any tail moves.
function fit_path_lines(entries) {
  const moves = [];
  for (const { target: line } of entries) {
    if (!line.isConnected) {
      path_line_watch.unobserve(line);
      continue;
    }
    const head = line.firstChild;
    const is_cut = head.scrollWidth > head.clientWidth;
    moves.push([line.lastChild, is_cut ? head_left_over(head) : 0]);
  }
  for (const [tail, shift] of moves) {
    tail.style.position = shift > 0 ? "relative" : "";
    tail.style.left = shift > 0 ? -shift + "px" : "";
  }
}

// The room a cut head leaves after the characters it shows and its
// ellipsis, in pixels.
function head_left_over(head) {
  const text = head.firstChild.firstChild;
  const range = document.createRange();
  return ellipsis_left_over(head.getBoundingClientRect().width, ellipsis_width(head),
    (count) => {
      range.setStart(text, 0);
      range.setEnd(text, count);
      return range.getBoundingClientRect().width;
    }, text.length);
}

// The room a box leaves after the most characters of a text that fit in it
// with an ellipsis after them, and the ellipsis. A count of characters that
// fits within a 0.02 px margin counts as fitting: a tail moved short of the
// ellipsis leaves a gap, and one moved past it covers the ellipsis.
//
// * `room` - The box's width.
// * `ellipsis` - The ellipsis's width.
// * `width_of` - The width of the text's first characters, by their count.
// * `length` - The text's characters.
function ellipsis_left_over(room, ellipsis, width_of, length) {
  if (width_of(0) + ellipsis > room) return 0;
  let low = 0;
  let high = length;
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    if (width_of(middle) + ellipsis <= room + 0.02) low = middle;
    else high = middle - 1;
  }
  return Math.max(0, room - width_of(low) - ellipsis);
}

// The width of the ellipsis a box draws, measured once per font in a
// probe outside the page's flow.
function ellipsis_width(box) {
  const style = getComputedStyle(box);
  const font = [style.fontStyle, style.fontWeight, style.fontSize, style.fontFamily].join(" ");
  if (!ellipsis_widths.has(font)) {
    const probe = h("span", { style: "position:absolute;visibility:hidden;white-space:pre;font:"
      + font }, "\u2026");
    document.body.append(probe);
    ellipsis_widths.set(font, probe.getBoundingClientRect().width);
    probe.remove();
  }
  return ellipsis_widths.get(font);
}

// Text that an ellipsis cuts, inside a box of its own: the box draws the
// ellipsis in the page's font whatever font the text has.
function cut_text(spec, text) {
  return h(spec + ".cut", null, h("span", null, text));
}

function row({ dot, title, badges, note, sub, reason, error, actions }) {
  const reasons = [].concat(reason || []);
  return h(".feat", null,
    dot ? h("span.dot." + dot) : null,
    h(".body", null,
      h(".title", null, h("span.name", { title }, title),
        badges && badges.length ? h("span.badges", null, badges.map((b) =>
          h("span.badge" + (b.warn ? ".warn" : ""), null, b.text))) : null),
      note ? h(".note", { title: note }, note) : null,
      sub ? path_line(".sub", sub) : null,
      reasons.map((line) => h(".reason", null, line)),
      error ? h(".err", null, error) : null),
    actions && actions.length ? h(".row_actions", null, actions) : null);
}

function field(key, control, hint) {
  return h(".field", null, h("label", null, word(key)), control,
    hint ? h(".hint", null, word(hint)) : null);
}

function toggle(label, is_on, note, onclick, is_disabled) {
  return h("button.switch" + (is_on ? ".on" : ""),
    { type: "button", onclick, disabled: Boolean(is_disabled) },
    h("span", null, label, note ? h(".reason", null, note) : null),
    h("span.switch_track", null, h("span.switch_thumb")));
}

// A framed block of a dialog: one step of what the dialog is for.
function block(title, ...children) {
  return h(".block", null, h(".block_title", null, title), ...children);
}

// A dialog over the whole window: its title, what it acts on, its blocks and
// its buttons at the bottom right. `render` returns {body, actions, is_dirty},
// or null to close, and runs again after each choice made in the dialog, and
// after each document when the dialog is live, or when `is_live()` says so.
// A field that has the focus keeps it and its caret through a redraw.
// Escape does not close a held dialog. `on_close` runs when it closes.
function dialog(title, subject, render, is_live, is_held, on_close) {
  const body = h(".modal_body.form");
  const actions = h(".form_actions");
  const frame = h(".card.modal", null,
    h(".card_head", null, h("span.panel_title", null, title),
      subject ? path_line("span.sub", subject) : h("span.sub")),
    body, actions);
  const overlay = h(".overlay", null, frame);
  const entry = { is_live: typeof is_live === "function" ? is_live : () => Boolean(is_live),
    redraw: null };
  const close = () => {
    if (!overlay.isConnected) return;
    close_pickers();
    overlay.remove();
    dialogs.splice(dialogs.indexOf(entry), 1);
    settle_inert();
    settle();
    if (on_close) on_close();
  };
  function redraw() {
    const parts = render(close, redraw);
    if (!parts) { close(); return; }
    const refocus = kept_focus(frame);
    body.replaceChildren(...parts.body.filter(Boolean));
    actions.replaceChildren(...parts.actions);
    frame.classList.toggle("dirty", Boolean(parts.is_dirty));
    refocus();
  }
  entry.redraw = redraw;
  overlay.close = close;
  overlay.is_held = Boolean(is_held);
  dialogs.push(entry);
  document.querySelector(".wrap").append(overlay);
  settle_inert();
  redraw();
  return close;
}

// Returns what puts the focus and the caret back into the field of a frame
// that has them, by its place among the frame's fields, once the frame is
// drawn again.
function kept_focus(frame) {
  const active = document.activeElement;
  if (!active || (active.tagName !== "INPUT" && active.tagName !== "TEXTAREA")) return () => {};
  const fields = () => [...frame.querySelectorAll("input, textarea")];
  const place = fields().indexOf(active);
  if (place < 0) return () => {};
  const [start, end] = [active.selectionStart, active.selectionEnd];
  return () => {
    const again = fields()[place];
    if (!again || again === document.activeElement) return;
    again.focus();
    if (start != null && again.setSelectionRange) again.setSelectionRange(start, end);
  };
}

// The page and every dialog under the top one take no press.
function settle_inert() {
  const layers = [...document.querySelectorAll(".overlay")];
  for (const node of document.querySelectorAll(".wrap > :not(.overlay):not(.picker_panel)")) {
    node.inert = layers.length > 0;
  }
  layers.forEach((layer, index) => { layer.inert = index < layers.length - 1; });
}

// Escape closes an open picker list, else the top dialog unless it is held
// open.
document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  if (document.querySelector(".picker_panel")) { close_pickers(); return; }
  const layers = document.querySelectorAll(".overlay");
  const top = layers[layers.length - 1];
  if (top && !top.is_held) top.close();
});

// The line of a code a dialog's committing press returned.
function answer_line(answer) {
  return answer ? h(".err", null, failure_word(answer)) : null;
}

// The tracked patterns of a draft: each one removable, and a field that
// adds one.
function patterns_editor(draft, redraw) {
  function add() {
    const pattern = draft.pattern_input.trim();
    if (!pattern || draft.patterns.some((item) => item.pattern === pattern)) return;
    draft.patterns.push({ pattern });
    draft.pattern_input = "";
    redraw();
  }
  return [
    draft.patterns.length
      ? h(".chips", null, draft.patterns.map((item) =>
        h("button.chip.on", { type: "button", onclick: () => {
          draft.patterns = draft.patterns.filter((other) => other !== item);
          redraw();
        } }, path_line("span", item.pattern),
        item.count ? h("span.count", null, item.count + " · " + size(item.size)) : null,
        h("span.count", null, "×"))))
      : h(".reason", null, word("configure.patterns_none")),
    h(".row", null,
      text_input({ placeholder: word("configure.pattern_add"), value: draft.pattern_input,
        oninput: (event) => { draft.pattern_input = event.target.value; },
        onkeydown: (event) => { if (event.key === "Enter") add(); } }),
      button("bordered", "button.add", add)),
  ];
}

// The default message of a configure's first commit, as the service writes
// it: the patterns added and where, else the patterns removed, else where.
function default_message(draft, before) {
  const patterns = draft.patterns.map((item) => item.pattern);
  const added = patterns.filter((pattern) => !before.includes(pattern));
  const removed = before.filter((pattern) => !patterns.includes(pattern));
  const where = draft.storage === SITE_LFS ? "site LFS" : draft.storage;
  if (added.length) return "LFS: track " + added.join(", ") + " in " + where;
  if (removed.length) return "LFS: untrack " + removed.join(", ");
  return "LFS: store large files in " + where;
}

// The commit a dialog makes. With nothing to commit the block stays in its
// place, greyed, and nothing in it can be pressed. With a push due, its push
// switch alone can be pressed.
function commit_block(draft, redraw, files, message, is_disabled, identity, is_push_due,
  leftover = []) {
  const is_push_open = is_disabled && is_push_due;
  const push = toggle(word("configure.push"), draft.is_push, null,
    () => { draft.is_push = !draft.is_push; redraw(); }, is_disabled && !is_push_open);
  push.classList.add("push");
  const node = block(word("configure.commit"),
    field("configure.files", h(".sub", null, files.join("  "))),
    ...leftover,
    field("configure.message", text_input({ disabled: Boolean(is_disabled),
      value: is_disabled ? "" : message,
      oninput: (event) => { draft.message = event.target.value; } })),
    draft.is_convert != null ? toggle(word("configure.convert"), draft.is_convert,
      word("configure.convert_note"),
      () => { draft.is_convert = !draft.is_convert; redraw(); }, is_disabled) : null,
    push,
    identity);
  if (is_disabled) node.classList.add(is_push_open ? "push_only" : "greyed");
  return node;
}

// The amber lines of the commit block that name what a configure the system
// stopped left: git's lock of the index this commit removes, then the files
// it restores first.
function leftover_lines(repository) {
  const files = repository.leftover_files || [];
  return [
    repository.leftover_index_lock
      ? h(".reason.warn", null, word("configure.index_lock",
        { file: repository.leftover_index_lock }))
      : null,
    files.length
      ? h(".reason.warn", null, word("configure.leftover", { files: files.join(", ") }))
      : null,
  ];
}

// The amber line of the commit block when git has no identity the person
// configured, naming the one the commit carries.
function identity_line(repository) {
  if (!repository.is_gluono_identity) return null;
  return h(".reason.warn", null, word("configure.identity",
    { name: state.machine.commit_name, email: state.machine.commit_email }));
}

function lfs_word(repository) {
  if (repository.lfs === "storage") return word("lfs.storage", { name: repository.storage });
  return word("lfs." + repository.lfs);
}

// Whether any thing of a list has a refresh running.
function is_refreshing(things) {
  return things.some((thing) => thing.job && thing.job.kind === "refresh");
}

function repositories_page() {
  const cards = [text_input({ placeholder: word("filter"), value: view.filter,
    oninput: (event) => { view.filter = event.target.value; draw_rows(); } })];
  const holder = h("div", { style: "display:contents" });
  cards.push(holder);
  function draw_rows() {
    holder.replaceChildren(...state.sites.map((site) => site_card(site)));
    if (!state.sites.length) {
      holder.append(h(".card", null, h(".muted", null, word("sites.none"))));
    }
  }
  draw_rows();
  cards.push(card(word("add_site.title"), null,
    h(".form", null,
      field("add_site.kind", picker(SITE_KINDS, view.site_kind, (key) => {
        view.site_kind = key;
        draw();
      })),
      h(".form_actions", null, button("", "button.sign_in",
        () => start_sign_in(view.site_kind))))));
  return cards;
}

// A site's card: its label, its account and git's switch on the title line,
// then its repositories. An expired sign-in shows its line under the title,
// and the rows are one greyed block whose buttons take no press. A sign-in
// without the workflow scope shows the amber line under the title. A new
// sign-in is the Add a site card's.
function site_card(site) {
  if (site.is_kind_unknown) return unknown_site_card(site);
  const is_signed_out = site.state === "sign_in_expired";
  const is_busy = Boolean(site.job);
  const git_switch = toggle(word("site.git_use"), site.is_used_by_git, null,
    () => ask("set_site_used_by_git", { host: site.host, is_on: !site.is_used_by_git }));
  return h(".card", null,
    h(".card_header.site_header", null,
      h("h2", null, site.label,
        h("span.title_sub.cut", { title: site.account }, h("span", null, site.account))),
      h(".site_git", null, git_switch)),
    is_signed_out ? h(".err", null, word("site.signed_out")) : null,
    site.is_workflow_scope_missing
      ? h(".reason.warn", null, word("site.workflow_scope_missing")) : null,
    site.failure ? h(".err", null, failure_word(site.failure)) : null,
    h(".rows" + (is_signed_out ? ".greyed" : ""), { inert: is_signed_out },
      site.repositories
        .filter((repository) => repository.name.includes(view.filter))
        .map((repository) => repository_row(site, repository, is_busy))));
}

// A site of a kind this Gluono does not know: its kind as the file writes
// it and its account on the title line, the line that it needs a newer
// Gluono, and no switch and no row.
function unknown_site_card(site) {
  return h(".card", null,
    h(".card_header.site_header", null,
      h("h2", null, site.label,
        h("span.title_sub.cut", { title: site.account }, h("span", null, site.account)))),
    h(".reason", null, word("site.kind_unknown")));
}

// A repository's row: two buttons with no local folder, two others with one.
function repository_row(site, repository, is_busy) {
  const job = repository.job;
  const is_signed_out = site.state === "sign_in_expired";
  const is_disabled = is_busy || is_signed_out || Boolean(job);
  const target = { host: site.host, repository: repository.full_name };
  return row({
    dot: (repository.lfs === "none" || repository.lfs === "unknown" ? "off" : "ok")
      + (is_busy || job ? ".pulse" : ""),
    title: repository.name,
    badges: [{ text: word("visibility." + (repository.is_public ? "public" : "private")) }],
    note: lfs_word(repository),
    sub: repository.folder || word("folder.none"),
    reason: job && job.transfer ? transfer_line(job) : null,
    error: repository.failure ? failure_word(repository.failure) : null,
    actions: repository.folder
      ? [button("bordered", "button.details", () => {
        view.repository = { site: site.kind + "/" + site.account, name: repository.name };
        draw();
      }, { disabled: is_busy || is_signed_out }),
        job_button("bordered", "button.configure_lfs",
          job && job.kind === "configure" ? job : null,
          () => configure_dialog(site, repository), { disabled: is_disabled })]
      : [button("bordered", "button.choose_folder", async () => {
        const folder = await window.gluono_bridge.pick_folder();
        if (folder) ask("choose_local_folder", { ...target, folder });
      }, { disabled: is_disabled }),
        job_button("", "button.clone", job && job.kind === "clone" ? job : null, async () => {
          const parent = await window.gluono_bridge.pick_folder(state.machine.clone_parent);
          if (parent) ask("clone_repository", { ...target, parent });
        }, { disabled: is_disabled })],
  });
}

// Starts a sign-in, and opens its dialog when the service took it.
async function start_sign_in(kind) {
  const answer = await ask("sign_in", { kind });
  if (!answer && state.sign_in) sign_in_dialog();
}

// The one-time code of a sign-in, the hint to type it into the site's own
// page, and the wait for the answer, or the code the sign-in ended in.
function sign_in_lines(sign_in) {
  const failure = sign_in.failure;
  return [
    sign_in.user_code
      ? field("sign_in.code", h(".code", null, sign_in.user_code), "sign_in.code_hint")
      : null,
    h(".row", null, h("span.dot." + (failure ? "bad" : "wait")),
      h("span." + (failure ? "err" : "muted"), null,
        failure ? failure_word(failure) : word("sign_in.waiting"))),
  ];
}

// Starts a sign-in to Google of a Google Drive storage that exists, and
// opens its dialog when the service took it.
async function start_storage_sign_in(storage) {
  const answer = await ask("sign_in", { kind: "google_drive", storage: storage.name });
  if (!answer && state.sign_in) sign_in_dialog();
}

// The sign-in of a site, or of a Google Drive storage again: the one-time
// code the person types into the site's own page in the browser, and the
// wait for the site's answer. The dialog closes when the sign-in ends with
// a token.
function sign_in_dialog() {
  dialog(word("sign_in.title"), state.sign_in.storage || state.sign_in.label, (close) => {
    const sign_in = state.sign_in;
    if (!sign_in) return null;
    const failure = sign_in.failure;
    return { body: sign_in_lines(sign_in), actions: [
      button("ghost", "button.cancel", () => { ask("cancel_sign_in"); close(); }),
      button("", "button.open_browser", () => window.gluono_bridge.open_url(sign_in.address),
        { disabled: !sign_in.address || Boolean(failure) }),
    ] };
  }, true);
}

// The picker's key of site LFS among the storages.
const SITE_LFS = "";

// The files a configure writes. A repository with no LFS that chooses site
// LFS writes .gitattributes alone. A configured one writes .gitattributes
// for a pattern added or removed there, and the file of each pattern of
// another attributes file removed, in git's order.
function configure_files(is_new, draft, repository) {
  if (is_new) {
    return draft.storage === SITE_LFS ? [".gitattributes"] : [".lfsconfig", ".gitattributes"];
  }
  const before = repository.patterns || [];
  const pattern_files = repository.pattern_files || {};
  const patterns = draft.patterns.map((item) => item.pattern);
  const removed = before.filter((pattern) => !patterns.includes(pattern));
  const added = patterns.filter((pattern) => !before.includes(pattern));
  const files = added.length || removed.some((pattern) => !pattern_files[pattern])
    ? [".gitattributes"] : [];
  for (const pattern of removed) {
    const file = pattern_files[pattern];
    if (file && !files.includes(file)) files.push(file);
  }
  return files;
}

// The amber lines of the LFS addresses a storage removes from the clone's
// git configuration and replaces in .lfsconfig.
function replaced_lines(is_shown, repository) {
  if (!is_shown) return [];
  return [
    ...(repository.lfs_settings || []).map((setting) =>
      h(".reason.warn", null, word("configure.setting", setting))),
    repository.lfs_server
      ? h(".reason.warn", null, word("configure.server", { address: repository.lfs_server }))
      : null,
  ];
}

// Configure LFS, top to bottom: where the files go, which files, and the
// one commit that records it. A repository already configured keeps its
// storage.
function configure_dialog(site, repository) {
  const is_new = repository.lfs === "none";
  const storages = state.storages.filter((item) => !item.is_kind_unknown);
  const chosen = repository.lfs === "storage" ? repository.storage
    : repository.lfs === "site" || !storages.length ? SITE_LFS : storages[0].name;
  const before = repository.patterns || [];
  const found = (repository.suggestions || [])
    .filter((item) => !before.includes(item.pattern));
  const draft = { storage: chosen,
    patterns: [...before.map((pattern) => ({ pattern })), ...found],
    pattern_input: "", message: null, is_convert: true, is_push: false,
    is_push_due: Boolean(repository.is_push_due), is_sending: false, answer: null };
  const target = { host: site.host, repository: repository.full_name };
  let redraw_dialog = null;
  dialog(word("configure.title"), repository.folder, (close, redraw) => {
    redraw_dialog = redraw;
    const patterns = draft.patterns.map((item) => item.pattern);
    const files = configure_files(is_new, draft, repository);
    const is_changed = is_new ? draft.patterns.length > 0
      : files.length > 0 || Boolean((repository.leftover_files || []).length)
        || Boolean(repository.leftover_index_lock);
    const is_ready = is_changed || (draft.is_push && draft.is_push_due);
    const message = draft.message != null ? draft.message : default_message(draft, before);
    async function commit() {
      draft.is_sending = true;
      draft.answer = null;
      redraw();
      const answer = await ask("configure_lfs", { ...target,
        storage: draft.storage === SITE_LFS ? null : draft.storage,
        is_site_lfs: draft.storage === SITE_LFS, patterns, is_convert: draft.is_convert,
        is_push: draft.is_push, message });
      draft.is_sending = false;
      if (!answer) { close(); return; }
      draft.answer = answer;
      redraw();
    }
    return {
      body: [
        block(word("configure.storage"),
          picker([{ key: SITE_LFS, name: word("lfs.site") },
            ...storages.map((item) => ({ key: item.name, name: item.name,
              detail: word("kind." + item.kind) }))],
          draft.storage, (key) => { draft.storage = key; redraw(); }, !is_new),
          h(".reason", null,
            word(is_new ? "configure.storage_hint" : "configure.storage_fixed")),
          ...replaced_lines(is_new && draft.storage !== SITE_LFS, repository)),
        block(word("configure.patterns"),
          h(".reason", null, found.length
            ? word("configure.patterns_found", { count: found.length })
            : word("configure.patterns_hint")),
          ...patterns_editor(draft, redraw)),
        commit_block(draft, redraw, files.length ? files : [".gitattributes"], message,
          !is_changed, identity_line(repository), draft.is_push_due,
          leftover_lines(repository)),
        answer_line(draft.answer),
      ],
      actions: [
        button("ghost", "button.cancel", close),
        draft.is_sending
          ? job_button("commit", "button.commit", { kind: "configure" })
          : button("commit", "button.commit", commit, { disabled: !is_ready }),
      ],
      is_dirty: is_ready,
    };
  });
  read_push_due(target, (is_push_due) => {
    if (is_push_due === draft.is_push_due) return;
    draft.is_push_due = is_push_due;
    redraw_dialog();
  });
}

// Asks the service to read again whether a push of a repository's local
// folder has commits to send, draws the document it answers, and passes
// the repository's answer on.
async function read_push_due(target, on_read) {
  const answer = await ask_answer("read_push_due", target);
  if (!answer || answer.code || !answer.sites) return;
  present(answer);
  const site = answer.sites.find((item) => item.host === target.host);
  const repository = site && site.repositories
    .find((item) => item.full_name === target.repository);
  if (repository) on_read(Boolean(repository.is_push_due));
}

// Label and value pairs, read only: the names muted at the left, the values
// in mono at the right.
function facts(pairs) {
  return h(".about", null, pairs.map(([label, value]) => h(".about_row", null,
    h("span.about_key", null, word(label)), h("span.about_value", null, value))));
}

function usage_facts(usage) {
  if (usage.in_use == null) {
    return facts([["usage.total", size(usage.size)], ["usage.trash", size(usage.trash)]]);
  }
  return facts([["usage.in_use", size(usage.in_use)], ["usage.obsolete", size(usage.obsolete)],
    ["usage.trash", size(usage.trash)]]);
}

// A repository's details, read only, top to bottom: which repository and
// where its files go, how much they take, and which files each tracked
// pattern holds.
function repository_details_page(site, repository) {
  const matches = repository.matches || [];
  return [
    card(word("details.repository"), site.account + "/" + repository.name, facts([
      ["details.site", site.label],
      ["details.folder", repository.folder],
      ["details.storage", repository.lfs === "storage"
        ? repository.storage : word("lfs." + repository.lfs)],
    ])),
    repository.usage ? card(word("details.usage"), null, usage_facts(repository.usage)) : null,
    card(word("configure.patterns"), null, matches.length
      ? matches.map((item) => row({
        title: item.pattern,
        note: item.files
          ? word("match.files", { count: item.files, size: size(item.size) })
          : word("match.none"),
      }))
      : h(".reason", null, word("configure.patterns_none"))),
  ].filter(Boolean);
}

// The repositories of this machine, with a local folder, whose large files
// go to a storage.
function users_of(storage) {
  const names = new Set();
  for (const site of state.sites) {
    for (const repository of site.repositories) {
      if (repository.folder && repository.lfs === "storage"
        && repository.storage === storage.name) names.add(repository.name);
    }
  }
  return [...names];
}

// A storage's dot: green while it answers, red while it does not, grey
// before its first probe, pulsing while a job runs on it.
function storage_dot(storage) {
  const tone = storage.state === "ok" ? "ok" : storage.state === "unreachable" ? "bad" : "off";
  return tone + (storage.job ? ".pulse" : "");
}

// A storage of a kind this Gluono does not know: its name, its kind as the
// file writes it, the line that it needs a newer Gluono, and no button.
function unknown_storage_row(storage) {
  return row({
    dot: "off",
    title: storage.name,
    badges: [{ text: storage.kind }],
    note: word("storage.kind_unknown"),
  });
}

function storages_page() {
  return [h(".card", null,
    ...state.storages.map((storage) => {
      if (storage.is_kind_unknown) return unknown_storage_row(storage);
      const obsolete = storage.obsolete;
      const users = users_of(storage);
      const is_armed = view.armed === "forget:" + storage.name;
      const job = storage.job;
      const is_busy = Boolean(job);
      const clean_job = job && (job.kind === "plan_clean" || job.kind === "clean") ? job : null;
      const purge_job = job && (job.kind === "plan_purge" || job.kind === "purge") ? job : null;
      const changed_key = storage.failure && storage.failure.code === "ssh_host_key_changed"
        ? storage.failure.parameters : null;
      const is_trust_armed = view.armed === "trust:" + storage.name;
      const is_signed_out = Boolean(storage.failure)
        && storage.failure.code === "drive_sign_in_expired";
      const store_actions = is_signed_out
        ? [button("", "button.sign_in", () => start_storage_sign_in(storage),
          { disabled: is_busy })]
        : changed_key
        ? [button("bordered" + (is_trust_armed ? ".armed" : ""),
          is_trust_armed ? "button.trust_armed" : "button.trust_host_key", () => {
            if (!is_trust_armed) return arm("trust:" + storage.name);
            view.armed = null;
            ask("trust_host_key", { storage: storage.name, fingerprint: changed_key.fingerprint });
          }, { disabled: is_busy })]
        : [job_button("danger", "button.clean", clean_job, () => start_clean(storage),
          { disabled: obsolete === 0 || is_busy }),
        job_button("danger", "button.empty_trash", purge_job, () => start_purge(storage),
          { disabled: storage.trash === 0 || is_busy })];
      return row({
        dot: storage_dot(storage),
        title: storage.name,
        badges: [{ text: word("kind." + storage.kind) }],
        note: [storage.state ? word("storage." + storage.state) : null, size(storage.size),
          word("usage.obsolete") + " " + size(obsolete),
          word("usage.trash") + " " + size(storage.trash)].filter(Boolean).join(" · "),
        sub: storage.address,
        reason: [users.length ? word("storage.used_by", { names: users.join("、") }) : null,
          obsolete === 0 && !clean_job ? word("storage.no_obsolete") : null,
          storage.trash === 0 && !purge_job ? word("storage.trash_empty") : null]
          .filter(Boolean),
        error: storage.failure ? failure_word(storage.failure) : null,
        actions: [
          button("bordered", "button.details", () => {
            view.storage = storage.name;
            draw();
          }),
          ...store_actions,
          button("danger" + (is_armed ? ".armed" : ""),
            is_armed ? "button.forget_armed" : "button.forget", () => {
              if (!is_armed) return arm("forget:" + storage.name);
              view.armed = null;
              ask("forget_storage", { storage: storage.name });
            }, { disabled: users.length > 0 || is_busy }),
        ],
      });
    }),
    state.storages.length ? null : h(".feat", null, h(".muted", null, word("storages.none"))),
    row({
      dot: "off",
      title: word("add_storage.title"),
      note: word("add_storage.note"),
      actions: [button("", "button.add", add_storage_dialog)],
    }))];
}

// The files of one repository in a storage, summed by tracked pattern.
function by_pattern(files) {
  const groups = new Map();
  for (const file of files) {
    const label = file.pattern || word("configure.patterns_none");
    const group = groups.get(label) || { label, files: 0, in_use: 0,
      obsolete: 0, obsolete_count: 0 };
    group.files += 1;
    group.in_use += file.in_use;
    group.obsolete += file.obsolete;
    group.obsolete_count += file.obsolete_count;
    groups.set(label, group);
  }
  return [...groups.values()];
}

// One bar per item, longest first, each as long as its share of the
// largest; in use in the first colour, obsolete in the second.
function usage_bars(items) {
  const sorted = [...items].sort((a, b) => (b.in_use + b.obsolete) - (a.in_use + a.obsolete));
  const largest = Math.max(1, ...sorted.map((item) => item.in_use + item.obsolete));
  return h(".bars", null, sorted.map((item) => {
    const total = item.in_use + item.obsolete;
    return h(".bar_row", null,
      h(".bar_head", null,
        path_line("span.bar_label", item.label),
        h("span.bar_value", null, item.files
          ? word("bar.files", { count: item.files, size: size(total) }) : size(total))),
      h(".bar_track", { style: "width:" + (100 * total / largest) + "%" },
        item.in_use ? h("span.bar_in_use", { style: "flex:" + item.in_use }) : null,
        item.obsolete ? h("span.bar_obsolete", { style: "flex:" + item.obsolete }) : null),
      h(".bar_tip", null,
        h("div", null, h("span.swatch.in_use"), word("usage.in_use") + " ",
          h("span.num", null, size(item.in_use))),
        h("div", null, h("span.swatch.obsolete"), word("usage.obsolete") + " ",
          h("span.num", null, word("bar.obsolete",
            { count: item.obsolete_count, size: size(item.obsolete) })))));
  }));
}

// A storage's details, read only, top to bottom: the storage itself, then
// one card per repository it holds, its files by tracked pattern or by file.
function storage_details_page(storage) {
  return [
    card(word("details.storage"), storage.name, facts([
      ["details.kind", word("kind." + storage.kind)],
      ["details.address", storage.address],
      ["details.state", storage.state ? word("storage." + storage.state) : "—"],
      ["details.objects", String(storage.objects)],
    ])),
    ...storage.prefixes.map((prefix) => {
      const grouping = view.grouping[prefix.prefix] || "pattern";
      const files = prefix.files || [];
      const items = grouping === "pattern" ? by_pattern(files)
        : files.map((file) => ({ label: file.path, in_use: file.in_use,
          obsolete: file.obsolete, obsolete_count: file.obsolete_count }));
      return card(word("details.repository"), prefix.prefix,
        usage_facts(prefix),
        files.length ? [
          h(".seg_line", null, ["pattern", "file"].map((key) =>
            h("button.seg" + (key === grouping ? ".on" : ""), { type: "button",
              onclick: () => { view.grouping[prefix.prefix] = key; draw(); } },
            word("group." + key)))),
          h(".legend", null,
            h("span", null, h("span.swatch.in_use"), word("usage.in_use")),
            h("span", null, h("span.swatch.obsolete"), word("usage.obsolete"))),
          usage_bars(items),
        ] : null);
    }),
  ];
}

// Starts the plan of a storage's clean, and opens its dialog when the
// service took it.
async function start_clean(storage) {
  const answer = await ask("plan_clean", { storage: storage.name });
  if (!answer) clean_dialog(storage.name);
}

// A repository's block of a dialog's list: its name on one line, cut at the
// end, then its contents.
function repository_block(prefix, ...children) {
  return h(".block", null, h(".block_title.one_line", { title: prefix }, prefix), ...children);
}

// The files of a repository a dialog lists, each a row pressed to open and
// close it: its path on one line, how many of its versions and their size.
// An open file shows one line per version, newest commit first: the
// commit's short id, its time and the version's size.
function version_files(files, draft, prefix, redraw) {
  return h(".version_list", null, files.map((file) => {
    const key = prefix + "\n" + file.path;
    const is_open = draft.open.has(key);
    const toggle_file = () => {
      if (is_open) draft.open.delete(key);
      else draft.open.add(key);
      redraw();
      const again = [...document.querySelectorAll("button.version_file")]
        .find((node) => node.dataset.key === key);
      if (again) again.focus();
    };
    return [
      h("button.version_file", { type: "button", "aria-expanded": String(is_open),
        "data-key": key, onclick: toggle_file },
      path_line("span.version_path", file.path), h("span.muted", null, "×" + file.count),
      h("span.num", null, size(file.size))),
      is_open ? h(".version_lines", null, file.versions.map((version) => [
        h("span", null, version.commit ? version.commit.slice(0, COMMIT_ID_LENGTH) : "—"),
        h("span", null, version.committed_at != null ? moment(version.committed_at) : "—"),
        h("span.num", null, size(version.size))])) : null,
    ];
  }));
}

// The total of a dialog's list, the names muted at the left and the size in
// mono at the right.
function list_total(bytes) {
  return h(".figures", null, h("span.muted", null, word("clean.total")),
    h("span.num", null, size(bytes)));
}

// The clean of one storage: the fetch and the plan while they run, then
// what moves to the trash, by repository, by file and by version, and the
// total. With nothing to move, the moment the first obsolete object can.
function clean_dialog(name) {
  const draft = { answer: null, open: new Set() };
  dialog(word("clean.title"), name, (close, redraw) => {
    const storage = state.storages.find((item) => item.name === name);
    if (!storage) return null;
    const clean = storage.clean;
    const is_planning = storage.job && storage.job.kind === "plan_clean";
    async function move() {
      draft.answer = await ask("clean_storage", { storage: name });
      if (!draft.answer) close();
    }
    const nothing = clean && !clean.repositories.length && !clean.refused.length
      ? h(".reason", null, word("clean.none")) : null;
    const body = is_planning
      ? [h(".row", null, h("span.spin"), h("span.muted", null, word("job.plan_clean")))]
      : clean ? [
        nothing,
        ...clean.repositories.map((repository) => repository_block(repository.prefix,
          version_files(repository.files, draft, repository.prefix, redraw))),
        ...clean.refused.map((refused) =>
          repository_block(refused.prefix, h(".err", null, failure_word(refused.failure)))),
        list_total(clean.size),
        h(".reason", null, word("clean.note")),
      ] : [];
    return { body: [...body,
      !is_planning && storage.failure ? h(".err", null, failure_word(storage.failure)) : null,
      answer_line(draft.answer)], actions: [
      button("ghost", "button.cancel", close),
      button("danger", "button.move_to_trash", move,
        { disabled: !clean || !clean.objects || is_planning }),
    ] };
  }, true);
}

// Starts the reading of a storage's trash, and opens its dialog when the
// service took it.
async function start_purge(storage) {
  const answer = await ask("plan_purge", { storage: storage.name });
  if (!answer) purge_dialog(storage.name);
}

// Emptying one storage's trash: the reading while it runs, then what the
// trash holds by repository, the files and their versions of a repository
// with a local folder here, the total, and the button that deletes it.
function purge_dialog(name) {
  const draft = { answer: null, open: new Set() };
  dialog(word("trash.title"), name, (close, redraw) => {
    const storage = state.storages.find((item) => item.name === name);
    if (!storage) return null;
    const purge = storage.purge;
    const is_reading = storage.job && storage.job.kind === "plan_purge";
    async function remove() {
      draft.answer = await ask("purge_storage", { storage: name });
      if (!draft.answer) close();
    }
    const body = is_reading
      ? [h(".row", null, h("span.spin"), h("span.muted", null, word("job.plan_purge")))]
      : purge ? [
        purge.objects ? null : h(".reason", null, word("trash.empty")),
        ...purge.repositories.map((repository) => repository_block(repository.prefix,
          repository.files
            ? version_files(repository.files, draft, repository.prefix, redraw)
            : h(".figures", null,
              h("span.muted", null, word("trash.objects", { count: repository.objects })),
              h("span.num", null, size(repository.size))))),
        list_total(purge.size),
        h(".reason", null, word("trash.note")),
      ] : [];
    return { body: [...body,
      !is_reading && storage.failure ? h(".err", null, failure_word(storage.failure)) : null,
      answer_line(draft.answer)], actions: [
      button("ghost", "button.cancel", close),
      button("danger", "button.delete_for_good", remove,
        { disabled: !purge || !purge.objects || is_reading }),
    ] };
  }, true);
}

// The kinds a storage is added as: each S3 provider by its own words and
// its own fields, then the general S3 kind, then a directory, an SFTP
// server and a Google Drive. The address is the preview of the one the
// service composes.
const PROVIDERS = [
  { key: "r2", short: "r2", detail: "r2.cloudflarestorage.com",
    console: "https://dash.cloudflare.com/?to=/:account/r2/api-tokens",
    fields: [["account", "account_id"], ["bucket", "bucket"],
      ["key_id", "access_key_id"], ["secret", "secret_access_key", true]],
    address: (v, blank) => "https://" + (v.account || blank("account_id"))
      + ".r2.cloudflarestorage.com/" + (v.bucket || blank("bucket")) },
  { key: "aws", short: "s3", detail: "amazonaws.com",
    console: "https://console.aws.amazon.com/iam/home#/security_credentials",
    fields: [["region", "region", false, "us-east-1"], ["bucket", "bucket"],
      ["key_id", "access_key_id"], ["secret", "secret_access_key", true]],
    address: (v, blank) => "https://" + (v.bucket || blank("bucket")) + ".s3."
      + (v.region || blank("region")) + ".amazonaws.com" },
  { key: "b2", short: "b2", detail: "backblazeb2.com",
    console: "https://secure.backblaze.com/app_keys.htm",
    fields: [["region", "region", false, "us-west-004"], ["bucket", "bucket"],
      ["key_id", "b2_key_id"], ["secret", "b2_application_key", true]], // gitleaks:allow
    address: (v, blank) => "https://s3." + (v.region || blank("region")) + ".backblazeb2.com/"
      + (v.bucket || blank("bucket")) },
  { key: "cos", short: "cos", detail: "myqcloud.com",
    console: "https://console.cloud.tencent.com/cam/capi",
    fields: [["region", "area", false, "ap-shanghai"], ["bucket", "bucket", false, "name-1250000000"],
      ["key_id", "cos_secret_id"], ["secret", "cos_secret_key", true]],
    address: (v, blank) => "https://" + (v.bucket || blank("bucket")) + ".cos."
      + (v.region || blank("area")) + ".myqcloud.com" },
  { key: "oss", short: "oss", detail: "aliyuncs.com",
    console: "https://ram.console.aliyun.com/manage/ak",
    fields: [["region", "area", false, "oss-cn-hangzhou"], ["bucket", "bucket"],
      ["key_id", "oss_access_key_id"], ["secret", "oss_access_key_secret", true]],
    address: (v, blank) => "https://" + (v.bucket || blank("bucket")) + ".s3.oss-"
      + (v.region ? v.region.replace(/^oss-/, "") : blank("area")) + ".aliyuncs.com" },
  { key: "minio", short: "minio", detail_key: "provider.self_hosted",
    fields: [["endpoint", "endpoint", false, "http://nas.local:9000"], ["bucket", "bucket"],
      ["key_id", "minio_access_key"], ["secret", "minio_secret_key", true]],
    address: (v, blank) => (v.endpoint || blank("endpoint")) + "/" + (v.bucket || blank("bucket")) },
  { key: "s3", short: "s3", detail_key: "provider.s3_detail",
    fields: [["endpoint", "endpoint", false, "https://"], ["region", "region", false, "auto"],
      ["bucket", "bucket"], ["key_id", "access_key_id"], ["secret", "secret_access_key", true]],
    is_path_style: true,
    address: (v, blank, is_path_style) => {
      const endpoint = v.endpoint || blank("endpoint");
      const bucket = v.bucket || blank("bucket");
      if (is_path_style) return endpoint + "/" + bucket;
      const [scheme, host] = endpoint.includes("://") ? endpoint.split("://") : ["https", endpoint];
      return scheme + "://" + bucket + "." + host;
    } },
  { key: "directory", short: "dir", detail_key: "provider.directory_detail", is_apart: true,
    fields: [["path", "path", false, "/mnt/nas/gluono"]],
    address: (v, blank) => v.path || blank("path") },
  { key: "sftp", short: "sftp", detail_key: "provider.sftp_detail", is_signed_in: true,
    fields: [["host", "host", false, "nas.local"], ["user", "user"], ["port", "port", false, "22"],
      ["path", "path", false, "/srv/gluono"]],
    address: (v, blank) => "sftp://" + (v.user || blank("user")) + "@"
      + (v.host ? (v.host.includes(":") ? "[" + v.host + "]" : v.host) : blank("host"))
      + (v.port && v.port !== "22" ? ":" + v.port : "") + (v.path || blank("path")),
    default_name: (v) => sftp_name(v.host) },
  { key: "google_drive", short: "drive", detail: "drive.google.com", is_google: true,
    fields: [["folder", "folder", false, "Gluono"]],
    address: (v, blank, is_path_style, account) => (account || blank("google_account")) + "/"
      + (v.folder || "Gluono"),
    default_name: (v, account) => drive_name(account) },
];

// How an SFTP storage's account signs in.
const SIGN_INS = ["password", "key"];

// The default name of an SFTP storage, as the service composes it:
// sftp- and the host in lowercase letters, digits and single hyphens.
function sftp_name(host) {
  const word = (host || "main").toLowerCase().replace(/[^a-z0-9]+/g, "-");
  return ("sftp-" + word).replace(/-+/g, "-").slice(0, 63).replace(/-+$/, "");
}

// The default name of a Google Drive storage, as the service composes it:
// drive- and the account's part before its @, in lowercase letters, digits
// and single hyphens.
function drive_name(account) {
  const word = (account || "").split("@")[0].toLowerCase().replace(/[^a-z0-9]+/g, "-");
  return ("drive-" + word).replace(/-+/g, "-").slice(0, 63).replace(/-+$/, "");
}

// The sign-in to Google of a new Google Drive storage, from the start of
// its wait to its account, or null.
function new_drive_sign_in() {
  const sign_in = state.sign_in;
  return sign_in && sign_in.kind === "google_drive" && !sign_in.storage ? sign_in : null;
}

// The account of a new Google Drive storage the sign-in named, or null.
function drive_account() {
  const sign_in = new_drive_sign_in();
  return sign_in && sign_in.account ? sign_in.account : null;
}

// The picker rows of the providers, worded in the chosen language.
function provider_rows() {
  return PROVIDERS.map((provider) => ({ key: provider.key, name: word("provider." + provider.key),
    detail: provider.detail_key ? word(provider.detail_key) : provider.detail,
    is_apart: provider.is_apart }));
}

// Which picker list is open, by its field, so a redraw closes none.
function close_pickers() {
  for (const panel of document.querySelectorAll(".picker_panel")) panel.remove();
}

// A picker: a control shaped like an input, over a list laid on the window.
// Each row is a name, and at its right the detail that tells two rows
// apart. The list opens above the control when more room is free there,
// and the arrows, Tab and Enter move through it.
function picker(rows, chosen, on_pick, is_disabled) {
  const current = rows.find((item) => item.key === chosen) || rows[0];
  const control = h("button.picker_field", { type: "button", disabled: Boolean(is_disabled),
    title: current ? current.name : null },
    cut_text("span", current ? current.name : ""), h("span.picker_caret", null, "▾"));
  control.onclick = () => {
    const was_open = document.querySelector(".picker_panel");
    close_pickers();
    if (was_open && was_open.owner === control) return;
    const frame = document.querySelector(".wrap");
    const box = control.getBoundingClientRect();
    const origin = frame.getBoundingClientRect();
    const panel = h(".picker_panel", { style: "left:" + (box.left - origin.left) + "px;width:"
      + box.width + "px" },
    rows.map((item) => [
      item.is_apart ? h(".picker_rule") : null,
      h("button.picker_row" + (item.key === chosen ? ".on" : ""), { type: "button",
        title: item.name, onclick: () => { finish(); on_pick(item.key); } },
      cut_text("span", item.name), h("span.detail", null, item.detail || "")),
    ]));
    panel.owner = control;
    function finish() {
      panel.remove();
      document.removeEventListener("mousedown", dismiss, true);
      document.removeEventListener("keydown", move, true);
    }
    function dismiss(event) {
      if (panel.contains(event.target) || control.contains(event.target)) return;
      finish();
    }
    function move(event) {
      if (!panel.isConnected) { finish(); return; }
      const items = [...panel.querySelectorAll("button.picker_row")];
      const at = items.indexOf(document.activeElement);
      if (event.key === "Escape") { finish(); control.focus(); event.stopPropagation(); }
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const step = event.key === "ArrowDown" ? 1 : -1;
        items[(at + step + items.length) % items.length].focus();
      }
      if (event.key === "Tab") {
        event.preventDefault();
        const step = event.shiftKey ? -1 : 1;
        items[(at + step + items.length) % items.length].focus();
      }
    }
    document.addEventListener("mousedown", dismiss, true);
    document.addEventListener("keydown", move, true);
    frame.append(panel);
    const below = origin.bottom - box.bottom - PICKER_GAP_PX - PICKER_EDGE_PX;
    const above = box.top - origin.top - PICKER_GAP_PX - PICKER_EDGE_PX;
    const height = panel.offsetHeight;
    const is_above = below < height && above > below;
    if (is_above) {
      panel.style.top = (box.top - origin.top - PICKER_GAP_PX - Math.min(height, above)) + "px";
    } else {
      panel.style.top = (box.bottom - origin.top + PICKER_GAP_PX) + "px";
    }
    const room = is_above ? above : below;
    if (room < height) panel.style.maxHeight = Math.max(72, room) + "px";
    const focused = panel.querySelector("button.picker_row.on") || panel.querySelector("button.picker_row");
    if (focused) focused.focus({ preventScroll: true });
  };
  return control;
}

// Add a storage, top to bottom: which kind, the fields that kind names in
// its own words with the address they make, and the name every repository
// will use.
function add_storage_dialog() {
  const draft = { provider: "r2", values: {}, name: "", is_path_style: true, sign_in: "password",
    trust: null, trusted: null, is_sending: false, answer: null, google_seen: "" };
  // A Google Drive's dialog follows the documents of its sign-in alone.
  const is_live = () => draft.provider === "google_drive"
    && JSON.stringify(new_drive_sign_in()) !== draft.google_seen;
  const drop_sign_in = () => { if (new_drive_sign_in()) ask("cancel_sign_in"); };
  dialog(word("add_storage.title"), "", (close, redraw) => {
    const provider = PROVIDERS.find((item) => item.key === draft.provider);
    const account = provider.is_google ? drive_account() : null;
    draft.google_seen = JSON.stringify(new_drive_sign_in());
    const blank = (label) => "<" + word("add_storage." + label) + ">";
    const preview = h(".sub.address");
    // The address breaks after a slash and nowhere else.
    const show_address = () => preview.replaceChildren(...provider.address(draft.values, blank,
      draft.is_path_style, account)
      .split("/").flatMap((part, index, parts) => {
        const piece = h("span", { style: "display:inline-block;max-width:100%;overflow-wrap:anywhere" },
          index < parts.length - 1 ? part + "/" : part);
        return index < parts.length - 1 ? [piece, document.createElement("wbr")] : [piece];
      }));
    show_address();
    const default_name = () => provider.default_name
      ? provider.default_name(draft.values, account)
      : provider.short + "-" + (draft.values.bucket || "main");
    const is_dirty = () => Boolean(draft.name) || Boolean(account)
      || Object.values(draft.values).some((value) => value);
    const frame_dirty = () => {
      const frame = document.querySelector(".overlay:last-child .card.modal");
      if (frame) frame.classList.toggle("dirty", is_dirty());
    };
    const name_input = text_input({ value: draft.name, placeholder: default_name(),
      oninput: (event) => { draft.name = event.target.value; frame_dirty(); } });
    const inputs = provider.fields.map(([key, label, is_secret, placeholder]) =>
      h(".field", null,
        h("label", null, word("add_storage." + label)),
        text_input({ type: is_secret ? "password" : "text", placeholder: placeholder || "",
          value: draft.values[key] || "", autocomplete: "off",
          oninput: (event) => {
            draft.values[key] = event.target.value;
            show_address();
            name_input.placeholder = default_name();
            frame_dirty();
          } })));
    // A field of the sign-in, kept in the draft's values.
    const sign_in_input = (key, is_secret, attrs) => text_input({ type: is_secret ? "password" : "text",
      value: draft.values[key] || "", autocomplete: "off",
      oninput: (event) => { draft.values[key] = event.target.value; frame_dirty(); }, ...attrs });
    const sign_in_fields = !provider.is_signed_in ? [] : [
      h(".field", null, h("label", null, word("add_storage.sign_in")),
        picker(SIGN_INS.map((key) => ({ key, name: word("sftp_sign_in." + key) })), draft.sign_in,
          (key) => { draft.sign_in = key; redraw(); })),
      ...(draft.sign_in === "password"
        ? [h(".field", null, h("label", null, word("add_storage.password")),
          sign_in_input("password", true))]
        : [h(".field", null, h("label", null, word("add_storage.key_file")),
          h(".row", null, sign_in_input("key_file", false, { placeholder: "~/.ssh/id_ed25519" }),
            button("bordered", "button.choose_file", async () => {
              const file = await window.gluono_bridge.pick_file();
              if (!file) return;
              draft.values.key_file = file;
              redraw();
            }))),
        h(".field", null, h("label", null, word("add_storage.passphrase")),
          sign_in_input("passphrase", true))]),
    ];
    // The sign-in to Google: a button, then the code and the wait as the
    // site's sign-in shows them, then the account it named.
    const google_sign_in = () => {
      const sign_in = new_drive_sign_in();
      const label = h("label", null, word("add_storage.google_account"));
      if (account) {
        return h(".field", null, label, h(".sub.address", { title: account },
          h("span", { style: "overflow-wrap:anywhere" }, account)));
      }
      const start = button("", "button.sign_in", () => ask("sign_in", { kind: "google_drive" }),
        { disabled: Boolean(sign_in && sign_in.is_running) });
      if (!sign_in) return h(".field", null, label, h(".row", null, start));
      return h(".field", null, label, ...sign_in_lines(sign_in),
        h(".row", null, sign_in.failure ? start : button("bordered", "button.open_browser",
          () => window.gluono_bridge.open_url(sign_in.address), { disabled: !sign_in.address })));
    };
    async function test_and_add() {
      const values = draft.values;
      const is_key = provider.is_signed_in && draft.sign_in === "key";
      draft.is_sending = true;
      draft.answer = null;
      redraw();
      const answer = await ask("add_storage", {
        provider: provider.key, account: values.account || null,
        region: values.region || null, endpoint: values.endpoint || null,
        bucket: values.bucket || null,
        is_path_style: Boolean(provider.is_path_style && draft.is_path_style),
        path: values.path || null, host: values.host || null, user: values.user || null,
        port: values.port || null, access_key_id: values.key_id || null,
        secret: values.secret || null,
        sign_in: provider.is_signed_in ? draft.sign_in : null,
        password: provider.is_signed_in && !is_key ? values.password || null : null,
        key_file: is_key ? values.key_file || null : null,
        passphrase: is_key ? values.passphrase || null : null,
        host_key: provider.is_signed_in ? draft.trusted : null,
        folder: provider.is_google ? values.folder || null : null,
        name: draft.name || null });
      draft.is_sending = false;
      if (!answer) { close(); return; }
      if (answer.code === "ssh_host_key_unknown") draft.trust = answer.parameters;
      else draft.answer = answer;
      redraw();
    }
    if (draft.trust) {
      const trust = draft.trust;
      return {
        body: [block(word("add_storage.host_key"),
          facts([["add_storage.host", trust.host], ["add_storage.key_type", trust.key_type],
            ["add_storage.fingerprint", trust.fingerprint]]))],
        actions: [
          button("ghost", "button.cancel", () => { draft.trust = null; redraw(); }),
          draft.is_sending
            ? job_button("commit", "button.trust", { kind: "test" })
            : button("commit", "button.trust", () => {
              draft.trusted = trust.fingerprint;
              draft.trust = null;
              test_and_add();
            }),
        ],
        is_dirty: true,
      };
    }
    return {
      body: [
        block(word("add_storage.kind"), picker(provider_rows(), draft.provider, (key) => {
          draft.provider = key;
          draft.values = {};
          draft.trusted = null;
          redraw();
        })),
        h(".block", null,
          h(".block_head", null, h(".block_title", null, word("add_storage.connection")),
            provider.console ? button("bordered", "button.open_console",
              () => window.gluono_bridge.open_url(provider.console)) : null),
          provider.is_google ? google_sign_in() : null,
          ...inputs,
          ...sign_in_fields,
          provider.is_path_style ? toggle(word("add_storage.path_style"), draft.is_path_style,
            word("add_storage.path_style_note"),
            () => { draft.is_path_style = !draft.is_path_style; redraw(); }) : null,
          h(".field", null, h("label", null, word("add_storage.address")), preview)),
        block(word("add_storage.name"), name_input,
          h(".reason", null, word("add_storage.name_hint"))),
        answer_line(draft.answer),
      ],
      actions: [
        button("ghost", "button.cancel", close),
        draft.is_sending
          ? job_button("commit", "button.test_and_add", { kind: "test" })
          : button("commit", "button.test_and_add", test_and_add,
            { disabled: provider.is_google && !account }),
      ],
      is_dirty: is_dirty(),
    };
  }, is_live, false, drop_sign_in);
}

// The language words are drawn in: the one chosen, or the system's.
function chosen_language() {
  const chosen = state.machine.language;
  if (chosen === "en" || chosen === "zh-CN") return chosen;
  return (navigator.language || "").toLowerCase().startsWith("zh") ? "zh-CN" : "en";
}

// Takes the document's language and theme. The system theme follows the
// desktop's scheme.
function apply_appearance() {
  language = chosen_language();
  document.documentElement.lang = language;
  const theme = state.machine.theme;
  document.documentElement.dataset.theme = theme === "light" || theme === "dark" ? theme
    : DARK_SCHEME.matches ? "dark" : "light";
}
DARK_SCHEME.addEventListener("change", () => { if (state) apply_appearance(); });

// The update card's state line: the newest version, a newer one, or the
// failure of the last check. Nothing before the first check.
function update_lines(update) {
  if (update.failure) return h(".err", null, failure_word(update.failure));
  if (update.checked_at == null) return null;
  return update.is_newer ? null : h(".update_line", null, word("settings.latest"));
}

// Settings, top to bottom: what this Gluono and the git it set up are
// (read only), its update, then what the person sets.
function settings_page() {
  const machine = state.machine;
  const update = machine.update;
  const update_facts = [["settings.this_machine", machine.version]];
  if (update.checked_at != null) update_facts.push(["settings.checked_at", moment(update.checked_at)]);
  const newer = update.is_newer
    ? h(".about_row", null, h("span.about_key", null, word("settings.newer")),
      h("span.about_value", null, h("a", { href: "#", onclick: (event) => {
        event.preventDefault();
        window.gluono_bridge.open_url(update.address);
      } }, update.latest)))
    : null;
  return [
    card(word("settings.about"), null,
      h(".section_label", null, "Gluono"),
      facts([
        ["settings.version", machine.version],
        ["settings.service", word("settings.running") + " · 127.0.0.1:" + machine.port],
        ["settings.config_dir", machine.config_dir],
      ]),
      h(".section_label", null, word("settings.git")),
      facts([
        ["git", machine.git || word("settings.missing")],
        ["git-lfs", machine.git_lfs || word("settings.missing")],
        ["settings.helper", word(HELPER_WORDS[machine.credential_helper] || "settings.helper_unset")],
      ])),
    card(word("settings.update"), null,
      facts(update_facts), newer,
      update_lines(update),
      h(".form_actions", null, update.job
        ? job_button("bordered", "button.check_update", update.job)
        : h("button.bordered", { type: "button", onclick: () => ask("check_update") },
          "↻ " + word("button.check_update")))),
    card(word("settings.settings"), null,
      h(".form", null,
        field("settings.language", picker(LANGUAGES, language,
          (key) => ask("set_language", { language: key }))),
        field("settings.theme", picker(THEMES.map((key) => ({ key, name: word("theme." + key) })),
          machine.theme, (key) => ask("set_theme", { theme: key }))),
        h(".field.field_switch", null,
          toggle(word("settings.start_at_login"), machine.is_start_at_login, null,
            () => ask("set_start_at_login", { is_on: !machine.is_start_at_login })),
          machine.failure ? h(".err", null, failure_word(machine.failure)) : null),
        h(".field", null, h("label", null, word("settings.transfer")),
          h(".row", null, h("span.reason", { style: "flex:1" }, word("settings.transfer_note")),
            button("bordered", "button.export", export_dialog),
            button("bordered", "button.import", import_dialog))))),
  ];
}

// A place of an init's plan: the place on one line, then its lines as a
// diff, `-` for a removed line and `+` for an added one.
function plan_block(change) {
  return h(".block", null, path_line(".block_title", change.place),
    h(".diff", null, change.lines.map((line) => h(".diff_line." + line.kind, null,
      h("span", null, line.kind === "removed" ? "-" : "+"), h("span", null, line.text)))));
}

// Init, top to bottom: the two lines that ask, then one block per place
// the init changes. It follows every document and closes once the account
// is set up. Quit ends the window program, and nothing else closes it.
function init_dialog() {
  const draft = { answer: null };
  dialog(word("init.title"), "", (close, redraw) => {
    const init = state.machine.init;
    if (!init || init.is_done) {
      view.is_init_open = false;
      return null;
    }
    async function apply() {
      draft.answer = await ask("init");
      redraw();
    }
    const failure = init.failure || draft.answer;
    return {
      body: [
        h(".reason", null, h("div", null, word("init.not_set_up")),
          h("div", null, word("init.question"))),
        ...init.changes.map(plan_block),
        ...init.missing.map((program) =>
          h(".err", null, failure_word({ code: "program_unavailable", parameters: { program } }))),
        failure ? h(".err", null, failure_word(failure)) : null,
      ],
      actions: [button("ghost", "button.quit", () => window.gluono_bridge.quit()),
        init.job ? job_button("commit", "button.init", init.job)
          : button("commit", "button.init", apply,
            { disabled: init.missing.length > 0 || init.changes.length === 0 })],
    };
  }, true, true);
}

// Asks the service for an action whose answer is no document: the answer,
// or a code.
async function ask_answer(action, parameters) {
  return window.gluono_bridge.ask(action, parameters || {});
}

// A passphrase being chosen: the field with its strength beside its name,
// the line of what it still lacks in place of the hint, then its repeat and
// the line that they differ.
function passphrase_fields(draft, on_input) {
  const strength = passphrase_strength(draft.passphrase);
  const [grade_key, tone, fixed] = PASSPHRASE_METERS[strength.grade];
  const percent = fixed != null ? fixed : Math.min(100, strength.bits);
  const meter = draft.passphrase ? h("span.meter." + tone, null,
    h("span.meter_label", null, word(grade_key)),
    h("span.meter_track", null, h("span.meter_fill", { style: "width:" + percent + "%" })))
    : null;
  const line = draft.passphrase && strength.shortfall
    ? h(".err", null, word("code." + strength.shortfall, { count: PASSPHRASE_LENGTH_MIN }))
    : h(".hint", null, word("export.passphrase_hint", { count: PASSPHRASE_LENGTH_MIN }));
  const mismatch = draft.repeated && draft.repeated !== draft.passphrase
    ? h(".err", null, word("export.mismatch")) : null;
  const input = (key) => text_input({ type: "password", value: draft[key], autocomplete: "off",
    oninput: (event) => { draft[key] = event.target.value; on_input(); } });
  return [
    h(".field", null, h(".field_head", null, h("label", null, word("export.passphrase")), meter),
      input("passphrase"), line),
    h(".field", null, h("label", null, word("export.repeat")), input("repeated"), mismatch),
  ];
}

// Export, top to bottom: the passphrase typed twice, then the text with
// Copy and the line of what it holds.
function export_dialog() {
  const draft = { passphrase: "", repeated: "", is_sending: false, answer: null,
    result: null, is_copied: false };
  dialog(word("export.title"), "", (close, redraw) => {
    if (draft.result) {
      const text = h("textarea.armor", { readonly: true, rows: 8 }, draft.result.text);
      async function copy() {
        text.select();
        try {
          await navigator.clipboard.writeText(draft.result.text);
        } catch {
          document.execCommand("copy");
        }
        draft.is_copied = true;
        redraw();
      }
      return {
        body: [block(word("export.text"), text,
          h(".row", null, h("span.reason", { style: "flex:1" }, word("export.holds",
            { sites: draft.result.sites, storages: draft.result.storages })),
          button("bordered", draft.is_copied ? "button.copied" : "button.copy", copy)),
          draft.result.left_out
            ? h(".reason", null, word("export.left_out", { count: draft.result.left_out }))
            : null)],
        actions: [button("ghost", "button.close", close)],
      };
    }
    // The fields keep their focus while the person types: the strength and
    // the lines under them are drawn again in place.
    const fields = h("div", { style: "display:contents" });
    const commit = h("span", { style: "display:contents" });
    const is_ready = () => !passphrase_strength(draft.passphrase).shortfall
      && draft.passphrase === draft.repeated;
    function draw_lines() {
      const focused = document.activeElement;
      const at = [...fields.querySelectorAll("input")].indexOf(focused);
      fields.replaceChildren(...passphrase_fields(draft, draw_lines));
      if (at >= 0) {
        const input = fields.querySelectorAll("input")[at];
        input.focus();
        input.setSelectionRange(input.value.length, input.value.length);
      }
      commit.replaceChildren(draft.is_sending
        ? job_button("commit", "button.export", { kind: "export" })
        : button("commit", "button.export", send, { disabled: !is_ready() }));
      const frame = fields.closest(".card.modal");
      if (frame) frame.classList.toggle("dirty", Boolean(draft.passphrase));
    }
    async function send() {
      draft.is_sending = true;
      draft.answer = null;
      redraw();
      const answer = await ask_answer("export", { passphrase: draft.passphrase });
      draft.is_sending = false;
      if (answer && answer.code) draft.answer = answer;
      else draft.result = answer;
      draft.passphrase = "";
      draft.repeated = "";
      redraw();
    }
    draw_lines();
    return {
      body: [h(".block", null, fields), answer_line(draft.answer)],
      actions: [button("ghost", "button.cancel", close), commit],
      is_dirty: Boolean(draft.passphrase),
    };
  });
}

// The lines of what an import added, replaced or skipped: the kind at the
// left and the name in mono at the right.
function import_figures(sites, storages) {
  return h(".figures", null,
    ...sites.flatMap((site) => [h("span.muted", null, word("details.site")),
      h("span.num", null, site.host + " · " + site.account)]),
    ...storages.flatMap((storage) => [h("span.muted", null, word("details.storage")),
      h("span.num", null, storage.name)]));
}

// Import, top to bottom: the text, its passphrase, whether what this machine
// has is replaced, then what was added and what was skipped.
function import_dialog() {
  const draft = { text: "", passphrase: "", is_replace: false, is_sending: false,
    answer: null, result: null };
  dialog(word("import.title"), "", (close, redraw) => {
    if (draft.result) {
      const result = draft.result;
      const groups = [
        ["import.added", result.added_sites, result.added_storages],
        ["import.replaced", result.replaced_sites, result.replaced_storages],
        ["import.skipped", result.skipped_sites, result.skipped_storages],
      ].filter(([, sites, storages]) => sites.length || storages.length);
      return {
        body: [
          ...groups.map(([title, sites, storages]) =>
            block(word(title), import_figures(sites, storages))),
          result.unknown_kind_count
            ? h(".reason", null, word("import.kind_unknown", { count: result.unknown_kind_count }))
            : null,
          ...result.unreachable.map((name) =>
            h(".err", null, failure_word({ code: "storage_unreachable", parameters: { name } }))),
        ],
        actions: [button("ghost", "button.close", close)],
      };
    }
    const is_dirty = () => Boolean(draft.text || draft.passphrase);
    const commit = h("span", { style: "display:contents" });
    const frame_dirty = () => {
      const frame = commit.closest(".card.modal");
      if (frame) frame.classList.toggle("dirty", is_dirty());
      commit.replaceChildren(draft.is_sending
        ? job_button("commit", "button.import", { kind: "import" })
        : button("commit", "button.import", send,
          { disabled: !draft.text.trim() || !draft.passphrase }));
    };
    async function send() {
      draft.is_sending = true;
      draft.answer = null;
      redraw();
      const answer = await ask_answer("import", { text: draft.text,
        passphrase: draft.passphrase, is_replace: draft.is_replace });
      draft.is_sending = false;
      if (answer && answer.code) draft.answer = answer;
      else draft.result = answer;
      redraw();
    }
    frame_dirty();
    return {
      body: [
        block(word("export.text"), h("textarea.armor", { rows: 6, spellcheck: "false",
          placeholder: "-----BEGIN AGE ENCRYPTED FILE-----",
          oninput: (event) => { draft.text = event.target.value; frame_dirty(); } }, draft.text)),
        block(word("export.passphrase"), text_input({ type: "password", value: draft.passphrase,
          autocomplete: "off",
          oninput: (event) => { draft.passphrase = event.target.value; frame_dirty(); } })),
        h(".block.block_switch", null,
          toggle(word("import.replace"), draft.is_replace, word("import.replace_note"),
            () => { draft.is_replace = !draft.is_replace; redraw(); })),
        answer_line(draft.answer),
      ],
      actions: [button("ghost", "button.cancel", close), commit],
      is_dirty: is_dirty(),
    };
  });
}

function find_repository() {
  if (!view.repository) return null;
  const site = state.sites.find((item) => item.kind + "/" + item.account === view.repository.site);
  const repository = site && site.repositories.find((item) => item.name === view.repository.name);
  return repository ? { site, repository } : null;
}

// The refresh button: a spinner while the open page's refresh runs, and
// the page's refresh on a press.
function draw_refresh(refresh) {
  const is_running = view.page === "repositories" ? is_refreshing(state.sites)
    : is_refreshing(state.storages);
  refresh.hidden = view.page === "settings";
  refresh.disabled = is_running;
  refresh.replaceChildren(is_running ? h("span.spin") : "↻");
  refresh.onclick = () => ask(view.page === "repositories"
    ? "refresh_repositories" : "refresh_storages");
}

function draw() {
  if (!state) return;
  const storage = view.page === "storages" && view.storage
    ? state.storages.find((item) => item.name === view.storage) : null;
  const found = view.page === "repositories" ? find_repository() : null;
  // Refresh fetches what lies outside this machine: the sites' repository
  // lists on Repositories, the storages' objects on Storages. Settings has
  // nothing to fetch.
  draw_refresh(document.getElementById("refresh"));
  const back = document.getElementById("back");
  back.hidden = !storage && !found;
  back.textContent = word("back");
  back.onclick = () => { view.storage = null; view.repository = null; draw(); };
  document.getElementById("page_title").textContent = storage
    ? word("page.storage_details")
    : found ? word("page.repository_details") : word("page." + view.page);
  const content = document.getElementById("content");
  if (storage) content.replaceChildren(...storage_details_page(storage));
  else if (found) content.replaceChildren(...repository_details_page(found.site, found.repository));
  else if (view.page === "repositories") content.replaceChildren(...repositories_page());
  else if (view.page === "storages") content.replaceChildren(...storages_page());
  else content.replaceChildren(...settings_page());
  document.getElementById("tabs").replaceChildren(...PAGES.map((page) => {
    const tab = h("button.tab" + (page === view.page ? ".on" : ""), { type: "button",
      onclick: () => {
        view.page = page;
        view.storage = null;
        view.repository = null;
        draw();
      } });
    tab.innerHTML = '<svg class="icon" width="20" height="20" viewBox="0 0 24 24" '
      + 'fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" '
      + 'stroke-linejoin="round"><path d="' + ICONS[page] + '"/></svg>';
    tab.append(h("span", null, word("page." + page)));
    return tab;
  }));
}

// The start: the first document asked of the bridge.
async function start() {
  present(await window.gluono_bridge.state());
}

start();

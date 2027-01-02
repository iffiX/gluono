// The keys gluono/frontend/app.js words: each is in en.json, the families it
// builds from the document among them, and every code the service returns.
// Then a site card's rows, drawn over a fake document, and the page's fields.
const test = require("node:test");
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const ROOT = path.join(__dirname, "..", "..", "..");
const APP = fs.readFileSync(path.join(ROOT, "gluono", "frontend", "app.js"), "utf8");
const HOST = fs.readFileSync(path.join(ROOT, "gluono", "gui", "data", "host.js"), "utf8");
const ENGLISH = JSON.parse(fs.readFileSync(path.join(ROOT, "gluono", "frontend", "locales", "en.json"), "utf8"));
const ERRORS = fs.readFileSync(path.join(ROOT, "gluono", "core", "src", "errors.rs"), "utf8");
const HOST_ERRORS = fs.readFileSync(path.join(ROOT, "gluono", "gui", "src", "errors.rs"), "utf8");
const STATE_MODEL = fs.readFileSync(path.join(ROOT, "gluono", "core", "src", "service", "state_model.rs"), "utf8");
const WORDS = fs.readFileSync(path.join(ROOT, "gluono", "core", "src", "words.rs"), "utf8");
const APPLIER = fs.readFileSync(path.join(ROOT, "gluono", "core", "src", "lfs", "configure_applier.rs"), "utf8");
const CLONE = fs.readFileSync(path.join(ROOT, "gluono", "core", "src", "sites", "repository_clone.rs"), "utf8");

// Every match of a pattern's first group in a text.
function matches(text, pattern) {
  return [...text.matchAll(pattern)].map((match) => match[1]);
}

// The `snake_case` word of a Rust variant name.
function snake(name) {
  return name.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase();
}

// The codes the page reads: each refusal code of the service's errors.rs,
// and each code the window program's host returns.
function service_codes() {
  const host = matches(HOST_ERRORS, /"code": "([a-z_]+)"/g);
  assert.ok(host.includes("host_url_refused"), host.join(" "));
  return [...matches(ERRORS, /=> "([a-z_]+)",/g), ...host];
}

test("each key the code names is in en.json", () => {
  const keys = new Set([
    ...matches(APP, /word\("([a-z_]+(?:\.[a-z_]+)+)"/g),
    ...matches(APP, /(?:job_button|button)\("[a-z]*", "([a-z_]+\.[a-z_]+)"/g),
    ...matches(APP, /field\("([a-z_]+\.[a-z_]+)"/g),
    ...matches(APP, /\["([a-z_]+\.[a-z_]+)", /g),
  ]);
  assert.ok(keys.size > 100, "found " + keys.size);
  for (const key of keys) assert.ok(key in ENGLISH, key);
});

test("each key the code builds from a document's value is in en.json", () => {
  const providers = APP.slice(APP.indexOf("const PROVIDERS = ["), APP.indexOf("\n];", APP.indexOf("const PROVIDERS = [")));
  const families = {
    page: ["repositories", "storages", "settings"],
    visibility: ["public", "private"],
    lfs: ["none", "site", "storage", "unknown"],
    kind: ["s3", "directory", "sftp", "google_drive"],
    storage: ["ok", "unreachable"],
    theme: ["system", "dark", "light"],
    group: ["pattern", "file"],
    job: [...matches(STATE_MODEL.slice(STATE_MODEL.indexOf("pub enum JobKind")),
      /^    ([A-Z][A-Za-z]+),$/gm).map(snake), "test"],
    "job.configure": matches(APPLIER.slice(APPLIER.indexOf("pub enum LfsConfigureStep"),
      APPLIER.indexOf("impl LfsConfigureStep")), /^    ([A-Z][A-Za-z]+),$/gm).map(snake),
    "job.clone": matches(CLONE.slice(CLONE.indexOf("pub enum RepositoryCloneStep"),
      CLONE.indexOf("impl RepositoryCloneStep")), /^    ([A-Z][A-Za-z]+),$/gm).map(snake),
    "settings.helper": matches(STATE_MODEL.slice(STATE_MODEL.indexOf("pub enum HelperOwner"),
      STATE_MODEL.indexOf("pub enum HelperOwner") + 400), /^    ([A-Z][A-Za-z]+),$/gm).map(snake),
    provider: matches(providers, /\{ key: "([a-z0-9_]+)", short:/g),
    add_storage: matches(providers, /\["[a-z_]+", "([a-z_0-9]+)"/g),
  };
  assert.ok(families.job.includes("plan_clean"), families.job.join(" "));
  assert.deepStrictEqual(families["settings.helper"], ["gluono", "other", "unset"]);
  assert.deepStrictEqual(families["job.configure"],
    ["commit", "remove_settings", "convert", "upload", "push"]);
  assert.deepStrictEqual(families["job.clone"], ["clone", "download"]);
  assert.strictEqual(families.provider.length, 10);
  for (const [family, values] of Object.entries(families)) {
    const join = family.includes(".") ? "_" : ".";
    for (const value of values) assert.ok(family + join + value in ENGLISH, family + join + value);
  }
});

test("each code the service returns has its wording", () => {
  const codes = service_codes();
  assert.ok(codes.length > 60, "found " + codes.length);
  for (const code of codes) assert.ok("code." + code in ENGLISH, code);
});

test("no word is a literal of the code", () => {
  const chinese = APP.split("\n").filter((line) => /[\u4e00-\u9fff]/.test(line)
    && !line.includes("简体中文"));
  assert.deepStrictEqual(chinese, []);
});

test("a size is written as the command line writes it", () => {
  const start = APP.indexOf("function size(bytes) {");
  const size = new Function(APP.slice(start, APP.indexOf("\n}\n", start) + 2) + "return size;")();
  const table = WORDS.slice(WORDS.indexOf("const SIZE_TEXTS"), WORDS.indexOf("];", WORDS.indexOf("const SIZE_TEXTS")));
  const rows = [...table.matchAll(/\((\d+), "([^"]*)"\)/g)];
  assert.ok(rows.length > 20, "found " + rows.length);
  for (const [, bytes, text] of rows) assert.strictEqual(size(Number(bytes)), text, bytes);
});

// An element of the fake document: its tag, classes, attributes and
// children, as much of the DOM as the page's drawing uses.
class FakeNode {
  constructor(tag, text) {
    this.tagName = tag ? tag.toUpperCase() : "#text";
    this.nodeType = tag ? 1 : 3;
    this.text = text || "";
    this.children = [];
    this.attributes = {};
    this.className = "";
    this.dataset = {};
    this.style = {};
  }

  get classList() {
    const node = this;
    const names = () => node.className.split(" ").filter(Boolean);
    return {
      contains: (name) => names().includes(name),
      add: (name) => { node.className = [...names(), name].join(" "); },
      toggle: (name, is_on) => {
        node.className = names().filter((other) => other !== name)
          .concat(is_on ? [name] : []).join(" ");
      },
    };
  }

  get textContent() {
    return this.nodeType === 3 ? this.text : this.children.map((child) => child.textContent).join("");
  }

  set textContent(text) {
    this.children = [new FakeNode(null, text)];
  }

  setAttribute(name, value) { this.attributes[name] = String(value); }
  hasAttribute(name) { return name in this.attributes; }
  append(...nodes) {
    for (const node of nodes) node.parent = this;
    this.children.push(...nodes);
  }
  replaceChildren(...nodes) { this.children = nodes; }
  get isConnected() { return Boolean(this.parent && this.parent.children.includes(this)); }
  remove() {
    if (this.parent) this.parent.children = this.parent.children.filter((node) => node !== this);
  }

  // Every element under this one, depth first.
  descendants() {
    return this.children.flatMap((child) => [child, ...child.descendants()]);
  }
}

// Loads gluono/frontend/app.js over the fake document and a bridge with no
// document, and returns the page's functions. With a document, the window
// program's host script runs first and has that document before the page.
function load_page(early_document) {
  const elements = {};
  const listeners = {};
  const document = {
    documentElement: new FakeNode("html"),
    activeElement: null,
    createElement: (tag) => new FakeNode(tag),
    createTextNode: (text) => new FakeNode(null, text),
    getElementById: (id) => {
      if (id === "words") return null;
      elements[id] = elements[id] || new FakeNode("div");
      return elements[id];
    },
    addEventListener: (type, listener) => { listeners[type] = listener; },
    querySelector: () => null,
    querySelectorAll: () => [],
  };
  const window = {
    addEventListener: () => {},
    matchMedia: () => ({ matches: true, addEventListener: () => {} }),
    gluono_bridge: { state: async () => null, ask: async () => null },
  };
  const context = { window, document, setTimeout, clearTimeout, console };
  if (early_document) {
    window.location = { origin: "http://127.0.0.1:23245" };
    vm.runInNewContext(HOST.replace("{origins}", '["http://127.0.0.1:23245"]'), context);
    window.gluono_deliver_state(early_document);
  }
  vm.runInNewContext(APP, context);
  context.listeners = listeners;
  return context;
}

// A site of the document with three repositories: one with no local
// folder, two with one.
function sample_site(state) {
  const repository = (name, folder) => ({ name, full_name: "fake-account/" + name,
    is_public: false, lfs: "none", folder, patterns: [], job: null, failure: null });
  return { kind: "github", label: "GitHub", host: "github.com", account: "fake-account",
    state, is_workflow_scope_missing: false, is_used_by_git: true, fetched_at: 1800000000,
    job: null, failure: null,
    repositories: [repository("atlas", null), repository("lantern", "/work/lantern"),
      repository("tide-gen", "/work/tide-gen")] };
}

// The block of a site card's rows, and the rows' buttons.
function rows_of(card) {
  const block = card.descendants().find((node) => node.classList.contains("rows"));
  const buttons = block.descendants().filter((node) => node.tagName === "BUTTON");
  return { block, buttons };
}

test("a document that arrives before the page's script is drawn at once", () => {
  const document = { revision: 1, machine: { language: "en", theme: "dark" },
    sites: [sample_site("ok")], storages: [], sign_in: null };
  const page = load_page(document);
  const content = page.document.getElementById("content");
  assert.ok(text_of(content).includes("lantern"), text_of(content));
  assert.strictEqual(page.document.getElementById("tabs").children.length, 3);
});

test("git's switch is the last item of a site card's title row and asks to turn it over", async () => {
  const page = load_page();
  const asked = [];
  page.window.gluono_bridge.ask = async (action, parameters) => {
    asked.push([action, parameters]);
    return null;
  };
  const site = sample_site("ok");
  const header = page.site_card(site).children[0];
  assert.ok(header.className.includes("site_header"));
  const last = header.children[header.children.length - 1];
  const slider = last.descendants().find((node) => node.tagName === "BUTTON");
  assert.ok(slider.className.includes("switch") && slider.className.includes("on"));
  assert.ok(slider.textContent.includes("site.git_use"));
  await slider.onclick();
  assert.strictEqual(JSON.stringify(asked),
    JSON.stringify([["set_site_used_by_git", { host: "github.com", is_on: false }]]));
  site.is_used_by_git = false;
  site.is_workflow_scope_missing = true;
  const off = page.site_card(site).children[0];
  assert.deepStrictEqual(off.children.map((node) => node.tagName + "." + node.className),
    ["H2.", "DIV.site_git"]);
  const switched = off.children[1].descendants().find((node) => node.tagName === "BUTTON");
  assert.ok(!switched.className.includes(" on") && !switched.className.endsWith(".on"));
  assert.ok(!switched.classList.contains("on"));
});

test("a site whose sign-in expired draws its rows as one greyed block that takes no press", () => {
  const page = load_page();
  const card = page.site_card(sample_site("sign_in_expired"));
  const { block, buttons } = rows_of(card);
  assert.ok(block.classList.contains("greyed"));
  assert.ok(block.hasAttribute("inert"));
  assert.strictEqual(block.children.length, 3);
  assert.strictEqual(buttons.length, 6);
  for (const node of buttons) assert.ok(node.hasAttribute("disabled"), node.textContent);
  const header = card.children[0];
  assert.ok(!header.textContent.includes("site.signed_out"), header.textContent);
  assert.ok(!card.descendants().some((node) => node.textContent === "button.sign_in"));
  const line = card.children[1];
  assert.ok(line.classList.contains("err"));
  assert.strictEqual(line.textContent, "site.signed_out");
  const reasons = block.descendants().filter((node) => node.classList.contains("reason"));
  assert.deepStrictEqual(reasons, []);
});

test("a signed-in site draws its rows live", () => {
  const page = load_page();
  const card = page.site_card(sample_site("ok"));
  const { block, buttons } = rows_of(card);
  assert.ok(!block.classList.contains("greyed"));
  assert.ok(!block.hasAttribute("inert"));
  assert.strictEqual(buttons.length, 6);
  for (const node of buttons) assert.ok(!node.hasAttribute("disabled"), node.textContent);
  assert.ok(!card.children[0].textContent.includes("site.signed_out"));
});

test("a running configure names its step on its button and its transfer on the reason line", () => {
  const page = load_page();
  const site = sample_site("ok");
  const transfer = { objects: 4040, objects_total: 8984, bytes: 1200000000, rate: 3100000 };
  site.repositories[1].job = { kind: "configure", percent: 44, step: "push", transfer };
  site.repositories[2].job = { kind: "configure", percent: null, step: "convert", transfer: null };
  const rows = rows_of(page.site_card(site)).block.children;
  const configure = (row) => row.descendants().filter((node) => node.tagName === "BUTTON")[1];
  const reasons = (row) => row.descendants().filter((node) => node.classList.contains("reason"))
    .map(text_of);
  assert.strictEqual(text_of(configure(rows[1])), "job.configure_push");
  assert.ok(configure(rows[1]).hasAttribute("disabled"));
  assert.deepStrictEqual(reasons(rows[1]), ["transfer.progress"]);
  assert.strictEqual(text_of(configure(rows[2])), "job.configure_convert");
  assert.deepStrictEqual(reasons(rows[2]), []);
  site.repositories[1].job = { kind: "configure", percent: 0, step: null,
    transfer: { ...transfer, rate: null } };
  const no_rate = rows_of(page.site_card(site)).block.children[1];
  assert.strictEqual(text_of(configure(no_rate)), "job.configure");
  assert.deepStrictEqual(reasons(no_rate), ["transfer.progress_no_rate"]);
});

test("a clone whose download has not ended offers its continue, which runs as a clone's download", async () => {
  const page = load_page();
  const asked = [];
  page.window.gluono_bridge.ask = async (action, parameters) => {
    asked.push([action, parameters]);
    return null;
  };
  const site = sample_site("ok");
  site.repositories[1].is_download_unfinished = true;
  const buttons = (row) => row.descendants().filter((node) => node.tagName === "BUTTON");
  const reasons = (row) => row.descendants().filter((node) => node.classList.contains("reason"))
    .map(text_of);
  let rows = rows_of(page.site_card(site)).block.children;
  assert.deepStrictEqual(buttons(rows[1]).map(text_of),
    ["button.details", "button.continue_download", "button.configure_lfs"]);
  assert.ok(!buttons(rows[1])[1].hasAttribute("disabled"));
  assert.ok(!buttons(rows[1])[2].hasAttribute("disabled"));
  assert.deepStrictEqual(reasons(rows[1]), ["folder.download_unfinished"]);
  assert.deepStrictEqual(buttons(rows[2]).map(text_of), ["button.details", "button.configure_lfs"]);
  await buttons(rows[1])[1].onclick();
  assert.strictEqual(JSON.stringify(asked), JSON.stringify([["continue_clone",
    { host: "github.com", repository: "fake-account/lantern" }]]));
  const transfer = { objects: 900, objects_total: 2000, bytes: 1200000000, rate: 3100000 };
  site.repositories[1].job = { kind: "clone", percent: 45, step: "download", transfer };
  rows = rows_of(page.site_card(site)).block.children;
  assert.strictEqual(text_of(buttons(rows[1])[1]), "job.clone_download");
  assert.ok(buttons(rows[1])[1].hasAttribute("disabled"));
  assert.ok(buttons(rows[1])[2].hasAttribute("disabled"));
  assert.deepStrictEqual(reasons(rows[1]), ["transfer.progress"]);
  site.repositories[1].is_download_unfinished = false;
  rows = rows_of(page.site_card(site)).block.children;
  assert.strictEqual(text_of(buttons(rows[1])[1]), "job.clone_download");
  site.repositories[1].job = null;
  rows = rows_of(page.site_card(site)).block.children;
  assert.deepStrictEqual(buttons(rows[1]).map(text_of), ["button.details", "button.configure_lfs"]);
  assert.ok(!buttons(rows[1])[1].hasAttribute("disabled"));
});

test("a sign-in without the workflow scope shows its line alone, and its rows stay live", () => {
  const page = load_page();
  const card = page.site_card({ ...sample_site("ok"), is_workflow_scope_missing: true });
  const { block, buttons } = rows_of(card);
  assert.ok(!block.classList.contains("greyed"));
  assert.ok(!block.hasAttribute("inert"));
  for (const node of buttons) assert.ok(!node.hasAttribute("disabled"), node.textContent);
  const header = card.children[0];
  assert.ok(!header.textContent.includes("site.signed_out"), header.textContent);
  assert.ok(!card.descendants().some((node) => node.textContent === "button.sign_in"));
  const line = card.children[1];
  assert.ok(line.classList.contains("reason") && line.classList.contains("warn"));
  assert.strictEqual(line.textContent, "site.workflow_scope_missing");
  const plain = page.site_card(sample_site("ok"));
  assert.ok(!plain.descendants().some((node) => node.textContent === "site.workflow_scope_missing"));
});

test("a new sign-in of a listed site goes through Add a site and leaves one card", async () => {
  const page = load_page();
  const asked = [];
  page.window.gluono_bridge.ask = async (action, parameters) => {
    asked.push([action, parameters]);
    return null;
  };
  const site = { ...sample_site("ok"), is_workflow_scope_missing: true };
  page.window.gluono_state({ revision: 1, machine: { language: "en", theme: "dark" },
    sites: [site], storages: [], sign_in: null });
  const cards = page.repositories_page();
  const sign_ins = cards.flatMap((node) => node.descendants())
    .filter((node) => node.tagName === "BUTTON" && node.textContent === "button.sign_in");
  assert.strictEqual(sign_ins.length, 1);
  assert.ok(text_of(cards[cards.length - 1]).includes("add_site.title"));
  await sign_ins[0].onclick();
  assert.strictEqual(JSON.stringify(asked), JSON.stringify([["sign_in", { kind: "github" }]]));
  page.window.gluono_state({ revision: 2, machine: { language: "en", theme: "dark" },
    sites: [{ ...site, is_workflow_scope_missing: false }], storages: [], sign_in: null });
  const holder = page.repositories_page()[1];
  assert.strictEqual(holder.children.length, 1);
  assert.ok(!holder.descendants().some((node) => node.textContent === "site.workflow_scope_missing"));
});

test("the filter narrows the greyed rows of a site whose sign-in expired", () => {
  const page = load_page();
  const document = { revision: 1, machine: { language: "en", theme: "dark" },
    sites: [sample_site("sign_in_expired")], storages: [], sign_in: null };
  page.window.gluono_state(document);
  const [filter, holder] = page.repositories_page();
  filter.oninput({ target: { value: "lan" } });
  const { block } = rows_of(holder.children[0]);
  assert.ok(block.classList.contains("greyed"));
  assert.deepStrictEqual(block.children.map((row) => row.descendants()
    .find((node) => node.classList.contains("title")).children[0].textContent), ["lantern"]);
});

test("a passphrase's strength is the one gluono judges by", () => {
  const rule = fs.readFileSync(path.join(ROOT, "gluono", "core", "src", "config", "export_passphrase.rs"),
    "utf8");
  const constants = APP.slice(APP.indexOf("const PASSPHRASE_LENGTH_MIN"),
    APP.indexOf("const PASSPHRASE_METERS"));
  const start = APP.indexOf("function passphrase_strength(text) {");
  const strength = new Function(constants + APP.slice(start, APP.indexOf("\n}\n", start) + 2)
    + "return passphrase_strength;")();
  const table = rule.slice(rule.indexOf("const PASSPHRASE_CASES"),
    rule.indexOf("];", rule.indexOf("const PASSPHRASE_CASES")));
  const rows = [...table.matchAll(/\(\s*"([^"]*)",\s*(\d+),\s*PassphraseGrade::(\w+),\s*(?:None|Some\(PassphraseShortfall::(\w+)\)),?\s*\)/g)];
  assert.ok(rows.length > 20, "found " + rows.length);
  for (const [, text, bits, grade, shortfall] of rows) {
    assert.deepStrictEqual(strength(text), { bits: Number(bits), grade: snake(grade),
      shortfall: shortfall ? "passphrase_" + snake(shortfall) : null }, text);
  }
});

// The text of a drawn element and everything under it.
function text_of(node) {
  return node.textContent;
}

test("the passphrase fields show the strength and what the passphrase lacks", () => {
  const page = load_page();
  const cases = [
    ["Abc12", "", "passphrase.grade_too_short", "code.passphrase_too_short", null],
    ["abcdefgh", "", "passphrase.grade_too_plain", "code.passphrase_uppercase_missing", null],
    ["Abcdefgh1234!", "Abcdefgh1234", "passphrase.grade_good", "export.passphrase_hint",
      "export.mismatch"],
    ["Sample-Pass-2026", "Sample-Pass-2026", "passphrase.grade_strong", "export.passphrase_hint",
      null],
  ];
  for (const [passphrase, repeated, grade, line, mismatch] of cases) {
    const [first, second] = page.passphrase_fields({ passphrase, repeated }, () => {});
    const meter = first.descendants().find((node) => node.classList.contains("meter_label"));
    assert.strictEqual(text_of(meter), grade, passphrase);
    const lines = first.descendants().filter((node) => node.classList.contains("err")
      || node.classList.contains("hint"));
    assert.deepStrictEqual(lines.map(text_of), [line], passphrase);
    const errors = second.descendants().filter((node) => node.classList.contains("err"));
    assert.deepStrictEqual(errors.map(text_of), mismatch ? [mismatch] : [], passphrase);
  }
  const [empty] = page.passphrase_fields({ passphrase: "", repeated: "" }, () => {});
  assert.ok(!empty.descendants().some((node) => node.classList.contains("meter")));
});

test("an import's result lists each site and storage by kind and name", () => {
  const page = load_page();
  const figures = page.import_figures([{ host: "github.com", account: "fake-account" }],
    [{ name: "r2-main" }, { name: "lab-nas" }]);
  assert.deepStrictEqual(figures.children.map(text_of), ["details.site",
    "github.com · fake-account", "details.storage", "r2-main", "details.storage", "lab-nas"]);
});

// Opens the configure dialog of a repository over the fake document, and
// returns its frame.
function open_configure(repository, storages = [{ name: "lab-nas", kind: "directory" }]) {
  const page = load_page();
  const wrap = new FakeNode("div");
  page.document.querySelector = (selector) => (selector === ".wrap" ? wrap : null);
  page.window.gluono_state({ revision: 1, machine: { language: "en", theme: "dark",
    commit_name: "Gluono", commit_email: "gluono@noreply.invalid" },
    sites: [], storages, sign_in: null });
  const site = { host: "github.com", account: "fake-account" };
  page.configure_dialog(site, Object.assign({ name: "lantern",
    full_name: "fake-account/lantern", is_public: false, lfs: "storage", storage: "lab-nas",
    folder: "/work/lantern", job: null, failure: null }, repository));
  return wrap.children[0];
}

// The chips of a configure dialog, the files of its commit block and its
// reason lines.
function configure_parts(overlay) {
  const nodes = overlay.descendants();
  const chips = nodes.filter((node) => node.classList.contains("chip"));
  const files = nodes.find((node) => node.classList.contains("field")
    && node.children[0].textContent === "configure.files").children[1].textContent;
  const reasons = nodes.filter((node) => node.classList.contains("reason"))
    .map((node) => node.textContent);
  return { chips, files, reasons };
}

test("every tracked pattern is a chip with × and its removal puts its file in the commit", () => {
  const overlay = open_configure({
    patterns: ["*.png", "*.psd (design/)", "*.dat (.git/info/attributes)"],
    pattern_files: { "*.psd (design/)": "design/.gitattributes",
      "*.dat (.git/info/attributes)": ".git/info/attributes" },
    suggestions: [] });
  let parts = configure_parts(overlay);
  assert.deepStrictEqual(parts.chips.map((chip) => chip.tagName), ["BUTTON", "BUTTON", "BUTTON"]);
  assert.deepStrictEqual(parts.chips.map((chip) => chip.textContent),
    ["*.png×", "*.psd (design/)×", "*.dat (.git/info/attributes)×"]);
  assert.ok(!parts.reasons.includes("configure.patterns_fixed"), parts.reasons.join(" "));
  assert.ok(!("configure.patterns_fixed" in ENGLISH));
  assert.strictEqual(parts.files, ".gitattributes");
  assert.ok(!overlay.children[0].classList.contains("dirty"));
  parts.chips[1].onclick();
  parts = configure_parts(overlay);
  assert.strictEqual(parts.files, "design/.gitattributes");
  assert.ok(overlay.children[0].classList.contains("dirty"));
  parts.chips[1].onclick();
  parts.chips[0].onclick();
  parts = configure_parts(overlay);
  assert.strictEqual(parts.files, ".gitattributes  design/.gitattributes  .git/info/attributes");
  assert.strictEqual(parts.chips.length, 0);
});

test("a configured repository's dialog adds the suggestion as a new repository's does", () => {
  const overlay = open_configure({ patterns: ["*.png"], pattern_files: {},
    suggestions: [{ pattern: "*.mp4", count: 2, size: 31457280 }] });
  let parts = configure_parts(overlay);
  assert.deepStrictEqual(parts.chips.map((chip) => chip.textContent),
    ["*.png×", "*.mp42 · 30 MB×"]);
  assert.ok(parts.reasons.includes("configure.patterns_found"), parts.reasons.join(" "));
  assert.strictEqual(parts.files, ".gitattributes");
  assert.ok(overlay.children[0].classList.contains("dirty"));
  parts.chips[1].onclick();
  parts = configure_parts(overlay);
  assert.ok(!overlay.children[0].classList.contains("dirty"));
  assert.ok(parts.reasons.includes("configure.patterns_found"), parts.reasons.join(" "));
});

test("the configure dialog has three blocks: the storage, the tracked patterns, the commit", () => {
  const s3 = { name: "r2-main", kind: "s3" };
  const directory = { name: "lab-nas", kind: "directory" };
  const cases = [
    ["none", null, [s3, directory]],
    ["none", null, [directory, s3]],
    ["none", null, []],
    ["site", null, [s3, directory]],
    ["storage", "r2-main", [s3, directory]],
    ["storage", "lab-nas", [s3, directory]],
  ];
  for (const is_public of [true, false]) {
    for (const [lfs, storage, storages] of cases) {
      const overlay = open_configure({ is_public, lfs, storage, patterns: ["*.png"],
        pattern_files: {}, suggestions: [] }, storages);
      const where = JSON.stringify({ is_public, lfs, storage, first: storages.map((item) => item.kind) });
      const body = overlay.children[0].children[1];
      const blocks = body.children.filter((node) => node.classList.contains("block"));
      assert.deepStrictEqual(blocks.map((node) => text_of(node.children[0])),
        ["configure.storage", "configure.patterns", "configure.commit"], where);
      const switches = overlay.descendants().filter((node) => node.classList.contains("switch"))
        .map((node) => node.children[0].children[0].textContent);
      assert.deepStrictEqual(switches, ["configure.convert", "configure.push"], where);
    }
  }
});

test("the commit block names Gluono's identity in amber when git has none", () => {
  for (const is_gluono_identity of [true, false]) {
    const overlay = open_configure({ patterns: ["*.png"], pattern_files: {}, suggestions: [],
      is_gluono_identity });
    const lines = overlay.descendants().filter((node) => node.classList.contains("warn"));
    if (!is_gluono_identity) {
      assert.deepStrictEqual(lines, []);
      continue;
    }
    assert.strictEqual(lines.length, 1);
    assert.ok(lines[0].classList.contains("reason"));
    assert.strictEqual(lines[0].textContent, "configure.identity");
    const block = overlay.descendants().find((node) => node.classList.contains("block")
      && node.descendants().includes(lines[0]));
    assert.ok(block.descendants().some((node) => node.classList.contains("field")
      && node.children[0].textContent === "configure.files"), "the line is in the commit block");
  }
});

test("the commit block names a stopped configure's lock and files in amber and takes a press for them", () => {
  const cases = [
    [[], null, []],
    [[".lfsconfig", ".git/gluono-convert-index-48213"], null, ["configure.leftover"]],
    [[".lfsconfig"], ".git/index.lock", ["configure.index_lock", "configure.leftover"]],
    [[], ".git/index.lock", ["configure.index_lock"]],
  ];
  for (const [leftover_files, leftover_index_lock, expected] of cases) {
    const overlay = open_configure({ patterns: ["*.png"], pattern_files: {}, suggestions: [],
      leftover_files, leftover_index_lock });
    const lines = overlay.descendants().filter((node) => node.classList.contains("warn"));
    const commit = overlay.descendants().find((node) => node.tagName === "BUTTON"
      && node.classList.contains("commit"));
    const where = JSON.stringify({ leftover_files, leftover_index_lock });
    assert.deepStrictEqual(lines.map((node) => node.textContent), expected, where);
    assert.strictEqual(commit.hasAttribute("disabled"), !expected.length, where);
    for (const line of lines) {
      assert.ok(line.classList.contains("reason"), where);
      const block = overlay.descendants().find((node) => node.classList.contains("block")
        && node.descendants().includes(line));
      assert.ok(block.descendants().some((node) => node.classList.contains("field")
        && node.children[0].textContent === "configure.files"), "the line is in the commit block");
    }
  }
});

test("the commit button takes a press with a change, or with the push on and a push due", () => {
  // The dialog's commit button and push switch, as drawn now.
  const parts = (overlay) => {
    const nodes = overlay.descendants();
    return {
      commit: nodes.find((node) => node.tagName === "BUTTON" && node.classList.contains("commit")),
      push: nodes.find((node) => node.classList.contains("push")),
      block: nodes.find((node) => node.classList.contains("greyed")
        || node.classList.contains("push_only")),
    };
  };
  for (const is_changed of [true, false]) {
    for (const is_push_due of [true, false]) {
      for (const is_push of [true, false]) {
        const overlay = open_configure({ patterns: ["*.png"], pattern_files: {},
          suggestions: is_changed ? [{ pattern: "*.mp4", count: 1, size: 1 }] : [],
          is_push_due });
        if (is_push) parts(overlay).push.onclick();
        const { commit, push, block } = parts(overlay);
        const where = JSON.stringify({ is_changed, is_push_due, is_push });
        assert.strictEqual(push.classList.contains("on"), is_push, where);
        const is_ready = is_changed || (is_push && is_push_due);
        assert.strictEqual(commit.hasAttribute("disabled"), !is_ready, where);
        assert.strictEqual(overlay.children[0].classList.contains("dirty"), is_ready, where);
        if (is_changed) {
          assert.strictEqual(block, undefined, where);
        } else {
          assert.strictEqual(block.className, is_push_due ? "block push_only" : "block greyed",
            where);
          assert.strictEqual(push.hasAttribute("disabled"), !is_push_due, where);
        }
      }
    }
  }
});

test("the configure dialog reads whether a push is due when it opens", async () => {
  const page = load_page();
  const wrap = new FakeNode("div");
  page.document.querySelector = (selector) => (selector === ".wrap" ? wrap : null);
  const asked = [];
  // The service's answer: the document with the repository's push due.
  const answer = (revision) => {
    const site = sample_site("ok");
    site.repositories[1].is_push_due = revision > 1;
    return { revision, machine: { language: "en", theme: "dark", commit_name: "Gluono",
      commit_email: "gluono@noreply.invalid" }, sites: [site], storages: [], sign_in: null };
  };
  let answered = null;
  page.window.gluono_bridge.ask = (action, parameters) => {
    asked.push([action, parameters]);
    return new Promise((resolve) => { answered = () => resolve(answer(2)); });
  };
  page.window.gluono_state(answer(1));
  page.configure_dialog({ host: "github.com", account: "fake-account" }, { name: "lantern",
    full_name: "fake-account/lantern", is_public: false, lfs: "storage", storage: "lab-nas",
    folder: "/work/lantern", patterns: ["*.png"], pattern_files: {}, suggestions: [],
    is_push_due: false, job: null, failure: null });
  const overlay = wrap.children[0];
  const block = () => overlay.descendants().find((node) => node.classList.contains("greyed")
    || node.classList.contains("push_only"));
  assert.strictEqual(JSON.stringify(asked), JSON.stringify([["read_push_due",
    { host: "github.com", repository: "fake-account/lantern" }]]));
  assert.strictEqual(block().className, "block greyed");
  answered();
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.strictEqual(block().className, "block push_only");
});

test("every field of the page is drawn with no letter changed as it is typed", () => {
  assert.strictEqual(matches(APP, /(h\("input")/g).length, 1, "a field drawn without text_input");
  const field = load_page().text_input({ value: "lab-nas", type: "password" });
  assert.strictEqual(field.tagName, "INPUT");
  assert.deepStrictEqual(field.attributes, { autocapitalize: "off", autocorrect: "off",
    spellcheck: "false", value: "lab-nas", type: "password" });
});

// A document with one storage, its fields as the service writes them.
function storage_document(storage) {
  return { revision: 1, machine: { language: "en", theme: "dark" }, sites: [],
    storages: [Object.assign({ name: "lab-nas", kind: "directory", provider: null, state: "ok",
      address: "/mnt/nas", size: 300, objects: 3, trash: 0, obsolete: 0,
      prefixes: [], clean: null, purge: null, job: null, failure: null }, storage)],
    sign_in: null };
}

// The buttons of the first storage's row, by their word.
function storage_buttons(page) {
  const row = page.storages_page()[0].children.find((node) => node.classList.contains("feat"));
  const buttons = row.descendants().filter((node) => node.tagName === "BUTTON");
  const reasons = row.descendants().filter((node) => node.classList.contains("reason"))
    .map(text_of);
  return { buttons, reasons };
}

test("a storage's row has Empty trash right of Clean, disabled while the trash is empty", () => {
  const page = load_page();
  page.window.gluono_state(storage_document({ trash: 0, obsolete: 0 }));
  let { buttons, reasons } = storage_buttons(page);
  assert.deepStrictEqual(buttons.map(text_of), ["button.details", "button.clean",
    "button.empty_trash", "button.forget"]);
  assert.ok(buttons[2].hasAttribute("disabled"));
  assert.ok(buttons[2].classList.contains("danger"));
  assert.deepStrictEqual(reasons, ["storage.no_obsolete", "storage.trash_empty"]);
  page.window.gluono_state(Object.assign(storage_document({ trash: 120, obsolete: 0 }),
    { revision: 2 }));
  ({ buttons, reasons } = storage_buttons(page));
  assert.ok(!buttons[2].hasAttribute("disabled"));
  assert.deepStrictEqual(reasons, ["storage.no_obsolete"]);
  page.window.gluono_state(Object.assign(storage_document({ trash: 120,
    job: { kind: "plan_purge", percent: null } }), { revision: 3 }));
  ({ buttons, reasons } = storage_buttons(page));
  assert.strictEqual(text_of(buttons[2]), "job.plan_purge");
  assert.ok(buttons[2].hasAttribute("disabled"));
  assert.ok(buttons[1].hasAttribute("disabled"));
});

test("a storage's row and its details show no line and no fact beyond the storage's own", () => {
  for (const kind of ["s3", "directory"]) {
    const page = load_page();
    const document = storage_document({ kind, trash: 120, obsolete: 40 });
    document.sites = [{ kind: "github", label: "GitHub", host: "github.com",
      account: "fake-account", state: "ok", job: null, failure: null,
      repositories: [{ name: "lantern", full_name: "fake-account/lantern", is_public: true,
        lfs: "storage", storage: "lab-nas", folder: "/work/lantern", patterns: [],
        job: null, failure: null }] }];
    page.window.gluono_state(document);
    const { reasons } = storage_buttons(page);
    assert.deepStrictEqual(reasons, ["storage.used_by"], kind);
    const [first] = page.storage_details_page(document.storages[0]);
    const labels = first.descendants().filter((node) => node.classList.contains("about_key"))
      .map(text_of);
    assert.deepStrictEqual(labels, ["details.kind", "details.address", "details.state",
      "details.objects"], kind);
  }
});

// A file of a list with two versions, the newer first.
const LISTED_FILE = { path: "data/model.bin", count: 2, size: 300, versions: [
  { commit: "0123456789abcdef0123456789abcdef01234567", committed_at: 1798351559, size: 200 },
  { commit: null, committed_at: null, size: 100 }] };

test("a file of a list opens to its versions and closes on a second press", () => {
  const page = load_page();
  const draft = { open: new Set() };
  let drawn = page.version_files([LISTED_FILE], draft, "acme/atlas", () => {
    drawn = page.version_files([LISTED_FILE], draft, "acme/atlas", () => {});
  });
  let row = drawn.children[0];
  assert.strictEqual(row.tagName, "BUTTON");
  assert.strictEqual(row.attributes["aria-expanded"], "false");
  assert.strictEqual(text_of(row), "data/model.bin×2300 B");
  assert.strictEqual(row.children[0].attributes.title, "data/model.bin");
  assert.ok(row.children[0].classList.contains("path_line"));
  assert.strictEqual(drawn.children.length, 1);
  row.onclick();
  row = drawn.children[0];
  assert.strictEqual(row.attributes["aria-expanded"], "true");
  const lines = drawn.children[1];
  assert.ok(lines.classList.contains("version_lines"));
  const cells = lines.children.map(text_of);
  assert.strictEqual(cells.length, 6);
  assert.strictEqual(cells[0], "0123456789");
  assert.match(cells[1], /^2026-12-2[67] \d\d:\d\d$/);
  assert.deepStrictEqual(cells.slice(2), ["200 B", "—", "—", "100 B"]);
  assert.ok(draft.open.has("acme/atlas\ndata/model.bin"));
});

test("a cut head leaves the room after the characters that fit and its ellipsis", () => {
  const page = load_page();
  // A mono text of 7.25 px characters and an ellipsis of 12 px.
  const width_of = (count) => count * 7.25;
  assert.strictEqual(page.ellipsis_left_over(100, 12, width_of, 40), 100 - 12 * 7.25 - 12);
  assert.strictEqual(page.ellipsis_left_over(99, 12, width_of, 40), 0);
  assert.ok(Math.abs(page.ellipsis_left_over(99.01, 12, width_of, 40) - 0.01) < 1e-9);
  assert.strictEqual(page.ellipsis_left_over(98.99, 12, width_of, 40), 0);
  assert.strictEqual(page.ellipsis_left_over(98.9, 12, width_of, 40), 98.9 - 11 * 7.25 - 12);
  assert.strictEqual(page.ellipsis_left_over(10, 12, width_of, 40), 0);
  assert.strictEqual(page.ellipsis_left_over(300, 12, width_of, 4), 300 - 4 * 7.25 - 12);
});

test("the page cuts a commit's id where the command line does", () => {
  const constants = fs.readFileSync(path.join(ROOT, "gluono", "core", "src", "constants.rs"), "utf8");
  const [, length] = constants.match(/pub const WORDS_COMMIT_ID_LENGTH: usize = (\d+);/);
  assert.ok(APP.includes("const COMMIT_ID_LENGTH = " + length + ";"));
});

// Opens a dialog of a storage over the fake document, and returns its
// frame's body and its buttons.
function open_storage_dialog(storage, open) {
  const page = load_page();
  const wrap = new FakeNode("div");
  page.document.querySelector = (selector) => (selector === ".wrap" ? wrap : null);
  page.window.gluono_state(storage_document(storage));
  page[open]("lab-nas");
  const frame = wrap.children[0].children[0];
  const body = frame.children[1];
  const buttons = frame.children[2].children;
  return { body, buttons, text: text_of(body) };
}

test("a clean with nothing to move has one line and a disabled button", () => {
  const none = open_storage_dialog({ obsolete: 10, clean: { repositories: [], refused: [],
    size: 0, objects: 0 } }, "clean_dialog");
  assert.ok(none.text.startsWith("clean.none"), none.text);
  assert.ok(none.buttons[1].hasAttribute("disabled"));
  const moving = open_storage_dialog({ obsolete: 10, clean: { repositories: [
    { prefix: "acme/atlas", size: 300, objects: 2, files: [LISTED_FILE] }], refused: [],
  size: 300, objects: 2 } }, "clean_dialog");
  assert.ok(!moving.text.includes("clean.none"), moving.text);
  assert.ok(moving.text.includes("data/model.bin"), moving.text);
  assert.ok(!moving.buttons[1].hasAttribute("disabled"));
});

test("the dialog that empties the trash lists files with a local folder and counts without", () => {
  const reading = open_storage_dialog({ trash: 400, job: { kind: "plan_purge", percent: null } },
    "purge_dialog");
  assert.strictEqual(reading.text, "job.plan_purge");
  assert.ok(reading.buttons[1].hasAttribute("disabled"));
  const read = open_storage_dialog({ trash: 400, purge: { size: 400, objects: 3, repositories: [
    { prefix: "acme/atlas", size: 300, objects: 2, files: [LISTED_FILE] },
    { prefix: "acme/gone", size: 100, objects: 1, files: null }] } }, "purge_dialog");
  const blocks = read.body.children.filter((node) => node.classList.contains("block"));
  assert.deepStrictEqual(blocks.map((node) => text_of(node.children[0])),
    ["acme/atlas", "acme/gone"]);
  assert.deepStrictEqual(blocks.map((node) => node.children[0].attributes.title),
    ["acme/atlas", "acme/gone"]);
  assert.ok(blocks[0].descendants().some((node) => node.classList.contains("version_file")));
  assert.strictEqual(text_of(blocks[1].children[1]), "trash.objects100 B");
  assert.ok(read.text.endsWith("clean.total400 Btrash.note"), read.text);
  assert.deepStrictEqual(read.buttons.map(text_of), ["button.cancel", "button.delete_for_good"]);
  assert.ok(read.buttons[1].classList.contains("danger"));
  assert.ok(!read.buttons[1].hasAttribute("disabled"));
  const empty = open_storage_dialog({ trash: 400, purge: { size: 0, objects: 0,
    repositories: [] } }, "purge_dialog");
  assert.ok(empty.text.startsWith("trash.empty"), empty.text);
  assert.ok(empty.buttons[1].hasAttribute("disabled"));
});

// A document of an account whose init is or is not done, with a plan of
// one place: a new include in the person's file.
function init_document(is_done, revision = 1) {
  return { revision, machine: { language: "en", theme: "dark", version: "0.1.1", port: 23245,
    config_dir: "/home/sample/.config/gluono", git: "2.43.0", git_lfs: "3.4.1",
    credential_helper: "unset", is_start_at_login: false, failure: null,
    update: { checked_at: null, latest: null, address: null, is_newer: false, job: null,
      failure: null },
    init: { is_done, missing: [], job: null, failure: null, changes: is_done ? [] : [
      { place: "/home/sample/.gitconfig", lines: [{ kind: "added", text: "[include]" },
        { kind: "removed", text: "\tpath = old" }] }] } },
    sites: [], storages: [], sign_in: null };
}

// Loads the page with a .wrap that holds the dialogs and a bridge that
// records each action, and returns both.
function load_init_page() {
  const page = load_page();
  const wrap = new FakeNode("div");
  page.document.querySelector = (selector) => (selector === ".wrap" ? wrap : null);
  page.document.querySelectorAll = (selector) => (selector === ".overlay" ? wrap.children : []);
  const asked = [];
  page.window.gluono_bridge.ask = async (action, parameters) => {
    asked.push([action, parameters]);
    return null;
  };
  page.window.gluono_bridge.quit = () => asked.push(["quit"]);
  return { page, wrap, asked };
}

// The buttons of a dialog by their words.
function dialog_button(overlay, key) {
  return overlay.descendants().find((node) => node.tagName === "BUTTON"
    && node.textContent === key);
}

test("the init dialog opens at the first document of an account not set up, with the plan's diff", () => {
  const { page, wrap } = load_init_page();
  page.window.gluono_state(init_document(false));
  assert.strictEqual(wrap.children.length, 1);
  const overlay = wrap.children[0];
  const nodes = overlay.descendants();
  assert.ok(overlay.textContent.startsWith("init.title"), overlay.textContent);
  assert.ok(overlay.textContent.includes("init.not_set_up"));
  assert.ok(overlay.textContent.includes("init.question"));
  const lines = nodes.filter((node) => node.classList.contains("diff_line"));
  assert.deepStrictEqual(lines.map((node) => [node.className, node.textContent]),
    [["diff_line added", "+[include]"], ["diff_line removed", "-\tpath = old"]]);
  assert.ok(nodes.some((node) => node.attributes.title === "/home/sample/.gitconfig"));
  const apply = dialog_button(overlay, "button.init");
  assert.ok(apply.className.includes("commit"));
  assert.ok(!apply.hasAttribute("disabled"));
  assert.ok(dialog_button(overlay, "button.quit").className.includes("ghost"));
  assert.ok(!dialog_button(overlay, "button.cancel"));
});

test("an account that is set up sees no init dialog and no Settings line", () => {
  const { page, wrap } = load_init_page();
  page.window.gluono_state(init_document(true));
  assert.strictEqual(wrap.children.length, 0);
  const settings = page.settings_page();
  assert.ok(!settings.some((card) => card.textContent.includes("init.not_set_up")));
});

test("Quit asks the window program to end, and Escape leaves the init dialog open", () => {
  const { page, wrap, asked } = load_init_page();
  page.window.gluono_state(init_document(false));
  page.listeners.keydown({ key: "Escape" });
  assert.strictEqual(wrap.children.length, 1);
  dialog_button(wrap.children[0], "button.quit").onclick();
  assert.strictEqual(JSON.stringify(asked), JSON.stringify([["quit"]]));
  const settings = page.settings_page();
  assert.ok(!settings.some((card) => card.descendants().some((node) => node.tagName === "BUTTON"
    && node.textContent === "button.init")));
});

test("the init dialog closes once the account is set up and opens again when it is not", () => {
  const { page, wrap } = load_init_page();
  page.window.gluono_state(init_document(false));
  page.window.gluono_state(init_document(false, 2));
  assert.strictEqual(wrap.children.length, 1);
  page.window.gluono_state(init_document(true, 3));
  assert.strictEqual(wrap.children.length, 0);
  const running = init_document(false, 4);
  running.machine.init.job = { kind: "init", percent: null };
  page.window.gluono_state(running);
  assert.strictEqual(wrap.children.length, 0);
  page.window.gluono_state(init_document(false, 5));
  assert.strictEqual(wrap.children.length, 1);
});

test("the init button asks the service for the action init", async () => {
  const { page, wrap, asked } = load_init_page();
  page.window.gluono_state(init_document(false));
  await dialog_button(wrap.children[0], "button.init").onclick();
  assert.strictEqual(JSON.stringify(asked), JSON.stringify([["init", {}]]));
});

test("a missing git-lfs disables the init button and names the program", () => {
  const { page, wrap } = load_init_page();
  const document = init_document(false);
  document.machine.init.missing = ["git-lfs"];
  page.window.gluono_state(document);
  const overlay = wrap.children[0];
  assert.ok(dialog_button(overlay, "button.init").hasAttribute("disabled"));
  assert.ok(overlay.descendants().some((node) => node.classList.contains("err")
    && node.textContent === "code.program_unavailable"));
});

test("a Google Drive storage whose sign-in ended offers Sign in in place of Clean", async () => {
  const page = load_page();
  const asked = [];
  page.window.gluono_bridge.ask = async (action, parameters) => {
    asked.push([action, parameters]);
    return null;
  };
  page.window.gluono_state(storage_document({ name: "drive-iris", kind: "google_drive",
    address: "iris@example.com/Gluono", state: "unreachable",
    failure: { code: "drive_sign_in_expired", parameters: { name: "drive-iris" } } }));
  const { buttons } = storage_buttons(page);
  assert.deepStrictEqual(buttons.map(text_of), ["button.details", "button.sign_in",
    "button.forget"]);
  const row = page.storages_page()[0].children.find((node) => node.classList.contains("feat"));
  const error = row.descendants().find((node) => node.classList.contains("err"));
  assert.strictEqual(text_of(error), "code.drive_sign_in_expired");
  const badge = row.descendants().find((node) => node.classList.contains("badge"));
  assert.strictEqual(text_of(badge), "kind.google_drive");
  await buttons[1].onclick();
  assert.strictEqual(JSON.stringify(asked),
    JSON.stringify([["sign_in", { kind: "google_drive", storage: "drive-iris" }]]));
});

test("a Google Drive storage that is signed in has the row of any storage", () => {
  const page = load_page();
  page.window.gluono_state(storage_document({ name: "drive-iris", kind: "google_drive",
    address: "iris@example.com/Gluono" }));
  const { buttons } = storage_buttons(page);
  assert.deepStrictEqual(buttons.map(text_of), ["button.details", "button.clean",
    "button.empty_trash", "button.forget"]);
});

test("a Google Drive storage's default name is the service's, from the account", () => {
  const page = load_page();
  assert.strictEqual(page.drive_name("Iris.Sample@example.com"), "drive-iris-sample");
  assert.strictEqual(page.drive_name(null), "drive");
  assert.strictEqual(page.drive_name("a".repeat(80) + "@example.com").length, 63);
});

test("the sign-in of a new Google Drive storage is told from a site's and a storage's again", () => {
  const page = load_page();
  let revision = 1;
  const sign_in = (more) => page.window.gluono_state(Object.assign(storage_document({}),
    { revision: revision++, sign_in: Object.assign({ kind: "google_drive", label: "Google Drive",
      host: "google.com", user_code: "WXYZ-ABCD", address: "https://www.google.com/device",
      is_running: false, account: null, storage: null, failure: null }, more) }));
  sign_in({ account: "iris@example.com" });
  assert.strictEqual(page.drive_account(), "iris@example.com");
  sign_in({ storage: "drive-iris", account: null });
  assert.strictEqual(page.new_drive_sign_in(), null);
  sign_in({ kind: "github", label: "GitHub", host: "github.com" });
  assert.strictEqual(page.drive_account(), null);
});

// The keys frontend/app.js words: each is in en.json, the families it
// builds from the document among them, and every code the service returns.
// Then a site card's rows, drawn over a fake document.
const test = require("node:test");
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const ROOT = path.join(__dirname, "..", "..");
const APP = fs.readFileSync(path.join(ROOT, "frontend", "app.js"), "utf8");
const ENGLISH = JSON.parse(fs.readFileSync(path.join(ROOT, "frontend", "locales", "en.json"), "utf8"));
const ERRORS = fs.readFileSync(path.join(ROOT, "gluono", "src", "errors.rs"), "utf8");
const HOST_ERRORS = fs.readFileSync(path.join(ROOT, "gui", "src", "errors.rs"), "utf8");
const STATE_MODEL = fs.readFileSync(path.join(ROOT, "gluono", "src", "control", "state_model.rs"), "utf8");
const WORDS = fs.readFileSync(path.join(ROOT, "gluono", "src", "words.rs"), "utf8");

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
    kind: ["s3", "directory"],
    storage: ["ok", "unreachable"],
    theme: ["system", "dark", "light"],
    group: ["pattern", "file"],
    job: [...matches(STATE_MODEL.slice(STATE_MODEL.indexOf("pub enum JobKind")),
      /^    ([A-Z][A-Za-z]+),$/gm).map(snake), "test"],
    "settings.helper": matches(STATE_MODEL.slice(STATE_MODEL.indexOf("pub enum HelperOwner"),
      STATE_MODEL.indexOf("pub enum HelperOwner") + 400), /^    ([A-Z][A-Za-z]+),$/gm).map(snake),
    provider: matches(providers, /\{ key: "([a-z0-9]+)", short:/g),
    add_storage: matches(providers, /\["[a-z_]+", "([a-z_0-9]+)"/g),
  };
  assert.ok(families.job.includes("plan_clean"), families.job.join(" "));
  assert.deepStrictEqual(families["settings.helper"], ["gluono", "other", "unset"]);
  assert.strictEqual(families.provider.length, 8);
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
  append(...nodes) { this.children.push(...nodes); }
  replaceChildren(...nodes) { this.children = nodes; }

  // Every element under this one, depth first.
  descendants() {
    return this.children.flatMap((child) => [child, ...child.descendants()]);
  }
}

// Loads frontend/app.js over the fake document and a bridge with no
// document, and returns the page's functions.
function load_page() {
  const elements = {};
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
    addEventListener: () => {},
    querySelector: () => null,
    querySelectorAll: () => [],
  };
  const window = {
    addEventListener: () => {},
    matchMedia: () => ({ matches: true, addEventListener: () => {} }),
    gluono_bridge: { state: async () => null },
  };
  const context = { window, document, setTimeout, clearTimeout, console };
  vm.runInNewContext(APP, context);
  return context;
}

// A site of the document with three repositories: one with no local
// folder, two with one.
function sample_site(state) {
  const repository = (name, folder) => ({ name, full_name: "fake-account/" + name,
    is_public: false, lfs: "none", folder, patterns: [], job: null, failure: null });
  return { kind: "github", label: "GitHub", host: "github.com", account: "fake-account",
    state, fetched_at: 1800000000, job: null, failure: null,
    repositories: [repository("atlas", null), repository("lantern", "/work/lantern"),
      repository("tide-gen", "/work/tide-gen")] };
}

// The block of a site card's rows, and the rows' buttons.
function rows_of(card) {
  const block = card.descendants().find((node) => node.classList.contains("rows"));
  const buttons = block.descendants().filter((node) => node.tagName === "BUTTON");
  return { block, buttons };
}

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
  assert.ok(header.textContent.includes("site.signed_out"), header.textContent);
  const sign_in = header.descendants().find((node) => node.tagName === "BUTTON");
  assert.strictEqual(sign_in.textContent, "button.sign_in");
  assert.ok(!sign_in.hasAttribute("disabled"));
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
    .find((node) => node.classList.contains("title")).children[0].text), ["lantern"]);
});

test("a passphrase's strength is the one gluono judges by", () => {
  const rule = fs.readFileSync(path.join(ROOT, "gluono", "src", "config", "export_passphrase.rs"),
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

test("a pattern of another attributes file is a chip with no × and its reason line", () => {
  const page = load_page();
  const draft = { patterns: [{ pattern: "*.psd" }], pattern_input: "" };
  const [chips, reason] = page.patterns_editor(draft, () => {}, ["*.bin (assets/)"]);
  const [fixed, removable] = chips.children;
  assert.strictEqual(fixed.tagName, "SPAN");
  assert.ok(fixed.classList.contains("fixed"));
  assert.strictEqual(fixed.textContent, "*.bin (assets/)");
  assert.strictEqual(removable.tagName, "BUTTON");
  assert.strictEqual(removable.textContent, "*.psd×");
  assert.strictEqual(reason.textContent, "configure.patterns_fixed");
  const [alone, none] = page.patterns_editor({ patterns: [], pattern_input: "" }, () => {},
    ["*.bin (assets/)"]);
  assert.strictEqual(alone.children.length, 1);
  assert.strictEqual(none.textContent, "configure.patterns_fixed");
  const [empty, no_reason] = page.patterns_editor({ patterns: [], pattern_input: "" },
    () => {}, []);
  assert.strictEqual(empty.textContent, "configure.patterns_none");
  assert.strictEqual(no_reason, null);
});

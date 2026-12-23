// The keys frontend/app.js words: each is in en.json, the families it
// builds from the document among them, and every code the service returns.
const test = require("node:test");
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");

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

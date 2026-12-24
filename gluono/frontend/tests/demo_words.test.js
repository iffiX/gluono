// The demo's catalogs: demo/demo_words.js writes into the #words slot the
// same two catalogs as gluono/frontend/locales/, key for key and byte for byte.
const test = require("node:test");
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const ROOT = path.join(__dirname, "..", "..", "..");

// Runs demo_words.js over a page with one #words element and returns what
// it wrote there.
function demo_words() {
  const slot = { textContent: "{}" };
  const document = { getElementById: (id) => (id === "words" ? slot : null) };
  vm.runInNewContext(fs.readFileSync(path.join(ROOT, "demo", "demo_words.js"), "utf8"),
    { document, JSON });
  return slot.textContent;
}

test("the demo's catalogs are gluono/frontend/locales/ to the byte", () => {
  const written = JSON.parse(demo_words());
  assert.deepStrictEqual(Object.keys(written), ["en", "zh-CN"]);
  for (const name of ["en", "zh-CN"]) {
    const file = fs.readFileSync(path.join(ROOT, "gluono", "frontend", "locales", name + ".json"), "utf8");
    assert.strictEqual(JSON.stringify(written[name]), JSON.stringify(JSON.parse(file)),
      "demo/demo_words.js differs from gluono/frontend/locales/" + name + ".json");
  }
});

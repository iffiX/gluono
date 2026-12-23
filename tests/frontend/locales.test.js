// The page's two catalogs: both parse, and they have the same keys.
const test = require("node:test");
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");

const LOCALES = path.join(__dirname, "..", "..", "frontend", "locales");

function catalog(name) {
  return JSON.parse(fs.readFileSync(path.join(LOCALES, name + ".json"), "utf8"));
}

test("the two catalogs have the same keys", () => {
  const english = Object.keys(catalog("en")).sort();
  const chinese = Object.keys(catalog("zh-CN")).sort();
  assert.deepStrictEqual(chinese, english);
});

test("a value names the same placeholders in both catalogs", () => {
  const english = catalog("en");
  const chinese = catalog("zh-CN");
  const names = (text) => (text.match(/\{[a-z_]+\}/g) || []).sort().join(" ");
  for (const key of Object.keys(english)) {
    assert.strictEqual(names(chinese[key]), names(english[key]), key);
  }
});

test("no value holds an em dash", () => {
  for (const name of ["en", "zh-CN"]) {
    for (const [key, value] of Object.entries(catalog(name))) {
      assert.ok(!value.includes("—"), name + " " + key);
    }
  }
});

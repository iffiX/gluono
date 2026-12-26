// The page's bridge over a fake host: the requests it forwards and the
// answers it returns.
const test = require("node:test");
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const BRIDGE = fs.readFileSync(path.join(__dirname, "..", "bridge.js"), "utf8");

// Returns a value of the bridge's context as a plain value of this one.
function plain(value) {
  return JSON.parse(JSON.stringify(value));
}

// Loads the bridge over a host that answers from a function, and returns
// the bridge with the host's record of calls.
function bridge_over(answer) {
  const calls = [];
  const window = {
    gluono_host: {
      request: async (method, route, body) => {
        calls.push({ method, route, body });
        return answer(method, route, body);
      },
      pick_folder: async (start) => { calls.push({ pick_folder: start }); return "/scratch/folder"; },
      open_url: (url) => { calls.push({ open_url: url }); },
      quit: () => { calls.push({ quit: true }); },
    },
  };
  vm.runInNewContext(BRIDGE, { window });
  return { bridge: window.gluono_bridge, calls };
}

const DOCUMENT = { machine: { version: "0.1.0" }, sites: [], storages: [], sign_in: null };

test("state asks for the whole document", async () => {
  const { bridge, calls } = bridge_over(() => ({ status: 200, body: DOCUMENT }));
  assert.deepStrictEqual(await bridge.state(), DOCUMENT);
  assert.deepStrictEqual(calls, [{ method: "GET", route: "/api/state", body: null }]);
});

test("an action posts its parameters and returns the new document", async () => {
  const { bridge, calls } = bridge_over(() => ({ status: 200, body: DOCUMENT }));
  const answer = await bridge.ask("forget_storage", { storage: "lab-nas" });
  assert.deepStrictEqual(answer, DOCUMENT);
  assert.deepStrictEqual(calls, [{ method: "POST", route: "/api/actions/forget_storage",
    body: { storage: "lab-nas" } }]);
});

test("a refused action returns its code and parameters", async () => {
  const refusal = { code: "storage_in_use", parameters: { name: "lab-nas", repository: "a/b" } };
  const { bridge } = bridge_over(() => ({ status: 422, body: refusal }));
  assert.deepStrictEqual(await bridge.ask("forget_storage", { storage: "lab-nas" }), refusal);
});

test("a service that does not answer returns service_unreachable", async () => {
  const unreachable = { code: "service_unreachable", parameters: {} };
  const { bridge } = bridge_over(() => ({ status: 0, body: unreachable }));
  assert.deepStrictEqual(plain(await bridge.ask("refresh_storages")), unreachable);
  const { bridge: silent } = bridge_over(() => ({ status: 500, body: null }));
  assert.deepStrictEqual(plain(await silent.ask("refresh_storages")), unreachable);
});

test("an action with no parameters sends an empty object", async () => {
  const { bridge, calls } = bridge_over(() => ({ status: 200, body: DOCUMENT }));
  await bridge.ask("check_update");
  assert.deepStrictEqual(plain(calls[0].body), {});
});

test("the folder dialog and the browser go to the host", async () => {
  const { bridge, calls } = bridge_over(() => ({ status: 200, body: DOCUMENT }));
  assert.strictEqual(await bridge.pick_folder(), "/scratch/folder");
  assert.strictEqual(await bridge.pick_folder("/scratch/clones"), "/scratch/folder");
  bridge.open_url("https://github.com/login/device");
  bridge.open_url("file:///etc/passwd");
  bridge.open_url("javascript:alert(1)");
  assert.deepStrictEqual(calls, [{ pick_folder: null }, { pick_folder: "/scratch/clones" },
    { open_url: "https://github.com/login/device" }]);
});

test("quit goes to the host", () => {
  const { bridge, calls } = bridge_over(() => ({ status: 200, body: DOCUMENT }));
  bridge.quit();
  assert.deepStrictEqual(calls, [{ quit: true }]);
});

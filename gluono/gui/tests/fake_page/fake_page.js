// The test page of the window program: it calls each method of the host and
// sends what it got back to the fake service on /api/report, the documents
// of the stream among them.
"use strict";

function report(kind, value) {
  return window.gluono_host.request("POST", "/api/report", { kind, value });
}

async function run_checks() {
  const host = window.gluono_host;
  await report("host", typeof host);
  await report("quit", typeof host.quit);
  await report("echo", await host.request("POST", "/api/echo", { x: 1 }));
  await report("get", await host.request("GET", "/api/echo"));
  await report("outside", await host.request("GET", "/index.html"));
  await report("dot_dot", await host.request("GET", "/api/../index.html"));
  await report("method", await host.request("PUT", "/api/echo", { x: 2 }));
  await report("open_url", await host.open_url("file:///etc/passwd"));
  // The reports of the documents leave one after another, in the order
  // the page got them.
  let states = Promise.resolve();
  window.gluono_state = (document) => {
    states = states.then(() => report("state", document.n));
  };
  await report("ready", true);
}

run_checks();

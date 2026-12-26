// The host of the service's page: `window.gluono_host`, and the delivery of
// each state document to `window.gluono_state`. The window program runs it
// before the page's own scripts, on the origins the service can have alone.
(function () {
  "use strict";
  if (!{origins}.includes(window.location.origin)) {
    return;
  }
  const invoke = (command, args) => window.__TAURI_INTERNALS__.invoke(command, args);

  const host = Object.freeze({
    // Forwards one request to the service. Resolves to {status, body}.
    request(method, path, body) {
      return invoke("host_request", {
        method: String(method),
        path: String(path),
        body: body === undefined ? null : body,
      });
    },
    // Opens the system's folder dialog at a start folder, or at the
    // system's default place. Resolves to a path, or null.
    pick_folder(start) {
      return invoke("host_pick_folder", {
        start: typeof start === "string" ? start : null,
      });
    },
    // Opens the system's file dialog. Resolves to a path, or null.
    pick_file() {
      return invoke("host_pick_file", {});
    },
    // Opens an http or https address in the system's browser. Resolves to
    // null, or to the refusal of another address.
    open_url(url) {
      return invoke("host_open_url", { url: String(url) });
    },
    // Ends the window program, as the tray's Quit does.
    quit() {
      return invoke("host_quit", {});
    },
  });
  Object.defineProperty(window, "gluono_host", { value: host });

  // The page's receiver of documents, and the last document delivered. A
  // receiver set after a delivery gets the last document at once.
  let receiver = null;
  let latest = null;
  Object.defineProperty(window, "gluono_state", {
    get() {
      return receiver;
    },
    set(value) {
      receiver = value;
      if (typeof receiver === "function" && latest !== null) {
        receiver(latest);
      }
    },
  });
  Object.defineProperty(window, "gluono_deliver_state", {
    value(document) {
      latest = document;
      if (typeof receiver === "function") {
        receiver(document);
      }
    },
  });
})();

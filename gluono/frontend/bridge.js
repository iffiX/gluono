// The page's bridge over the window program's host: the page calls these
// six and nothing else, and the host carries each request to the service
// with the machine key, which the page never holds.
window.gluono_bridge = {
  // Returns the whole state document.
  async state() {
    const answer = await window.gluono_host.request("GET", "/api/state", null);
    return answer.body;
  },
  // Asks the service for an action. Returns the new document, or the
  // refusal's {code, parameters}.
  async ask(action, parameters) {
    const answer = await window.gluono_host.request("POST",
      "/api/actions/" + encodeURIComponent(action), parameters || {});
    if (answer.status === 200) return answer.body;
    return answer.body && answer.body.code ? answer.body
      : { code: "service_unreachable", parameters: {} };
  },
  // Opens the system's folder dialog at a start folder, or at the system's
  // default place without one. Returns a path, or null.
  pick_folder(start) {
    return window.gluono_host.pick_folder(start || null);
  },
  // Opens the system's file dialog. Returns a path, or null.
  pick_file() {
    return window.gluono_host.pick_file();
  },
  // Opens an http or https address in the system's browser.
  open_url(url) {
    if (!/^https?:\/\//.test(url || "")) return;
    window.gluono_host.open_url(url);
  },
  // Ends the window program, as the tray's Quit does.
  quit() {
    window.gluono_host.quit();
  },
};

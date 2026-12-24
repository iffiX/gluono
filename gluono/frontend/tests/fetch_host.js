// A host for the page in a browser with no window program: it reaches the
// service with fetch and the machine key a test gives it, reads the stream
// of documents, and takes the folders a test queues. It never ships.
(function () {
  const key = window.gluono_test_key;
  const authorization = "Basic " + btoa("gluono:" + key);
  // The folders the next folder dialogs return, oldest first.
  window.gluono_test_folders = [];
  // The start folder of each folder dialog, in order.
  window.gluono_test_starts = [];
  // The addresses the page asked the browser to open.
  window.gluono_test_opened = [];
  window.gluono_host = {
    async request(method, path, body) {
      try {
        const answer = await fetch(path, { method, headers: {
          authorization, "content-type": "application/json" },
        body: body == null || method === "GET" ? undefined : JSON.stringify(body) });
        const text = await answer.text();
        return { status: answer.status, body: text ? JSON.parse(text) : null };
      } catch (error) {
        return { status: 0, body: { code: "service_unreachable", parameters: {} } };
      }
    },
    async pick_folder(start) {
      window.gluono_test_starts.push(start);
      return window.gluono_test_folders.shift() || null;
    },
    open_url(url) {
      window.gluono_test_opened.push(url);
    },
  };
  // Reads the stream and hands each document to the page.
  async function follow() {
    const answer = await fetch("/api/events", { headers: { authorization } });
    const reader = answer.body.getReader();
    const decoder = new TextDecoder();
    let text = "";
    for (;;) {
      const { value, done } = await reader.read();
      if (done) return;
      text += decoder.decode(value, { stream: true });
      let end = text.indexOf("\n\n");
      while (end >= 0) {
        const event = text.slice(0, end);
        text = text.slice(end + 2);
        const data = event.split("\n").find((line) => line.startsWith("data: "));
        if (data && window.gluono_state) window.gluono_state(JSON.parse(data.slice(6)));
        end = text.indexOf("\n\n");
      }
    }
  }
  window.addEventListener("load", () => { follow(); });
})();

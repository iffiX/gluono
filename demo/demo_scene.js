// A scene from the address: ?page=storages opens a page, and &press=详情
// presses the first button with that word, so a screenshot shows a dialog.
// ?signed_out adds a site whose sign-in expired.
// The scene waits for the page's first document.
function when_drawn(then) {
  if (state) then();
  else setTimeout(() => when_drawn(then), 20);
}

window.addEventListener("load", () => {
  const query = new URLSearchParams(location.search);
  when_drawn(() => {
    if (query.has("signed_out")) {
      DEMO_STATE.sites.push(DEMO_SIGNED_OUT_SITE);
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.get("theme")) {
      DEMO_STATE.machine.theme = query.get("theme");
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.get("page")) { view.page = query.get("page"); draw(); }
    if (query.get("repo")) {
      const [site, name] = query.get("repo").split(":");
      view.repository = { site, name };
      draw();
    }
    for (const spec of query.getAll("row")) {
      const [name, label] = spec.split(":");
      const target = [...document.querySelectorAll(".feat")]
        .find((node) => node.querySelector(".title").firstChild.textContent === name);
      const pressed = target && [...target.querySelectorAll("button")]
        .find((node) => node.textContent.trim() === label);
      if (pressed) pressed.click();
    }
    if (query.get("scroll") === "end") {
      const content = document.getElementById("content");
      content.scrollTop = content.scrollHeight;
    }
    for (const label of query.getAll("press")) {
      const target = [...document.querySelectorAll("button")]
        .find((node) => node.textContent.trim() === label);
      if (target) target.click();
    }
  });
});

// A scene from the address: ?page=storages opens a page, and &press=详情
// presses the first button with that word, so a screenshot shows a dialog.
window.addEventListener("load", () => {
  const query = new URLSearchParams(location.search);
  setTimeout(() => {
    if (query.get("theme")) document.documentElement.dataset.theme = query.get("theme");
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
  }, 50);
});

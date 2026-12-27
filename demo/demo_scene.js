// A scene from the address: ?page=storages opens a page, and &press=详情
// presses the first button with that word, so a screenshot shows a dialog.
// ?signed_out adds a GitLab site whose sign-in expired, and
// ?workflow_missing gives the first site a sign-in without the workflow
// scope. ?git_off turns git's
// use of every site's sign-in off, and ?long_account gives the first site an
// account name of 38 characters. ?no_identity gives
// every repository with a local folder a git with no identity, and ?push_due
// a branch with commits to push. ?leftover gives each of them the files a
// configure the system stopped left, and ?leftover=lock also git's lock of
// the index. ?lfs_settings gives field-notes a tracked
// pattern with nothing on the site, an lfs.url of its git configuration and
// another LFS server in its .lfsconfig. ?not_set_up gives an account that is
// not set up, whose init dialog opens. ?configure gives the first repository
// a configure at its push with numbers and the fifth one at its conversion,
// and ?configure=long the push with numbers of ten digits. ?clone gives
// tide-gen a clone at its download of LFS files, in its folder, with
// numbers and lantern one at git's clone, and ?clone=long the download with
// numbers of ten digits. ?resume gives the first repository with a local folder a clone
// whose download of LFS files has not ended and the second one the
// continue of that download with numbers, and ?resume=long the continue
// with numbers of ten digits. ?sftp adds a
// storage on an SFTP server, and ?sftp=changed one whose host shows another
// key. ?sftp_answer=trust makes the add of an SFTP storage ask to trust the
// host's key, and ?sftp_answer=<code> refuses it with that code.
// ?drive adds a storage on a Google Drive, and ?drive=expired one whose
// sign-in ended; ?drive_sign_in=done makes a Google sign-in end at once.
// ?gitlab adds a site on GitLab after the GitHub one, with a path of five
// long parts and a project whose LFS on GitLab a configure turns off, and
// with ?resume the project of five parts is a clone whose download of LFS
// files has not ended.
// ?language=en-US shows the page in that language. A press
// looks in the top dialog first, a switch is pressed by its name, and a file
// of a dialog's list by its path. &pick=SFTP picks that row of the top
// dialog's first picker, and &pick=2:密钥 of its second. &fill=1:text
// types into the top dialog's first field, counted from 1. The scene waits
// for the page's first document, and each press and fill waits for the
// answers before it.
function when_drawn(then) {
  if (state) then();
  else setTimeout(() => when_drawn(then), 20);
}

// Resolves once the answers the page asked for are drawn.
function answered() {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

window.addEventListener("load", () => {
  const query = new URLSearchParams(location.search);
  when_drawn(async () => {
    if (query.has("signed_out")) {
      DEMO_STATE.sites.push(DEMO_SIGNED_OUT_SITE);
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("workflow_missing")) {
      DEMO_STATE.sites[0].is_workflow_scope_missing = true;
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("git_off")) {
      for (const site of DEMO_STATE.sites) site.is_used_by_git = false;
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("long_account")) {
      DEMO_STATE.sites[0].account = "acme-visual-effects-and-archive-studio";
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("no_identity")) {
      for (const site of DEMO_STATE.sites) {
        for (const repository of site.repositories) {
          repository.is_gluono_identity = Boolean(repository.folder);
        }
      }
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("leftover")) {
      for (const site of DEMO_STATE.sites) {
        for (const repository of site.repositories) {
          repository.leftover_files = repository.folder
            ? [".lfsconfig", ".gitattributes", ".git/gluono-convert-index-48213"] : [];
          repository.leftover_index_lock = repository.folder && query.get("leftover") === "lock"
            ? ".git/index.lock" : null;
        }
      }
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("push_due")) {
      for (const site of DEMO_STATE.sites) {
        for (const repository of site.repositories) {
          repository.is_push_due = Boolean(repository.folder);
        }
      }
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("lfs_settings")) {
      const notes = DEMO_STATE.sites[0].repositories
        .find((repository) => repository.name === "field-notes");
      notes.patterns = ["*.pdf"];
      notes.lfs_settings = [{ key: "lfs.url", value: "https://lfs.example.com/acme/field-notes" }];
      notes.lfs_server = "https://git.example.com/acme/field-notes.git/info/lfs";
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("not_set_up")) {
      DEMO_STATE.machine.init = { is_done: false, missing: [], job: null, failure: null,
        changes: demo_init_changes() };
      DEMO_STATE.machine.credential_helper = "unset";
      DEMO_STATE.machine.is_start_at_login = false;
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("configure")) {
      const [pushing, , , , converting] = DEMO_STATE.sites[0].repositories;
      const is_long = query.get("configure") === "long";
      pushing.job = { kind: "configure", percent: is_long ? 12 : 44, step: "push",
        transfer: is_long
          ? { objects: 1234567890, objects_total: 9876543210, bytes: 987.6 * 1024 * GB,
            rate: 123.4 * GB }
          : { objects: 4040, objects_total: 8984, bytes: 1.2 * GB, rate: 3.1 * MB } };
      converting.job = { kind: "configure", percent: null, step: "convert", transfer: null };
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("clone")) {
      const [downloading, cloning] = DEMO_STATE.sites[0].repositories
        .filter((repository) => !repository.folder);
      const is_long = query.get("clone") === "long";
      downloading.folder = "~/Projects/tide-gen";
      downloading.is_download_unfinished = true;
      downloading.job = { kind: "clone", percent: is_long ? 12 : 45, step: "download",
        transfer: is_long
          ? { objects: 1234567890, objects_total: 9876543210, bytes: 987.6 * 1024 * GB,
            rate: 123.4 * GB }
          : { objects: 900, objects_total: 2000, bytes: 1.2 * GB, rate: 3.1 * MB } };
      cloning.job = { kind: "clone", percent: 62, step: "clone", transfer: null };
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("resume")) {
      const [unfinished, continuing] = DEMO_STATE.sites[0].repositories
        .filter((repository) => repository.folder);
      const is_long = query.get("resume") === "long";
      unfinished.is_download_unfinished = true;
      continuing.is_download_unfinished = true;
      continuing.job = { kind: "clone", percent: is_long ? 12 : 45, step: "download",
        transfer: is_long
          ? { objects: 1234567890, objects_total: 9876543210, bytes: 987.6 * 1024 * GB,
            rate: 123.4 * GB }
          : { objects: 900, objects_total: 2000, bytes: 1.2 * GB, rate: 3.1 * MB } };
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("sftp")) {
      DEMO_STATE.storages.push(query.get("sftp") === "changed"
        ? { ...DEMO_SFTP_STORAGE, state: "unreachable", failure: { code: "ssh_host_key_changed",
          parameters: { name: DEMO_SFTP_STORAGE.name, host: "nas.local", ...DEMO_HOST_KEY } } }
        : DEMO_SFTP_STORAGE);
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("drive")) {
      DEMO_STATE.storages.push(query.get("drive") === "expired"
        ? { ...DEMO_DRIVE_STORAGE, state: "unreachable", failure: { code: "drive_sign_in_expired",
          parameters: { name: DEMO_DRIVE_STORAGE.name } } }
        : DEMO_DRIVE_STORAGE);
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.has("gitlab")) {
      if (query.has("resume")) {
        const deep = DEMO_GITLAB_SITE.repositories
          .find((repository) => repository.full_name === DEMO_GITLAB_LONG_PATH);
        deep.folder = "~/Projects/character-turntable-renders";
        deep.lfs = "storage";
        deep.storage = "r2-main";
        deep.patterns = ["*.exr"];
        deep.is_download_unfinished = true;
      }
      DEMO_STATE.sites.splice(1, 0, DEMO_GITLAB_SITE);
      DEMO_STATE.storages[0].prefixes.push(DEMO_GITLAB_PREFIX);
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.get("theme")) {
      DEMO_STATE.machine.theme = query.get("theme");
      present(JSON.parse(JSON.stringify(DEMO_STATE)));
    }
    if (query.get("language")) {
      DEMO_STATE.machine.language = query.get("language");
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
    // The parameters press, pick and fill act in their order in the address.
    for (const [name, value] of query) {
      if (name === "press" || name === "pick" || name === "fill") await answered();
      const layers = document.querySelectorAll(".overlay");
      const top = layers.length ? layers[layers.length - 1] : document;
      if (name === "press") {
        const target = [...top.querySelectorAll("button"), ...document.querySelectorAll("button")]
          .find((node) => node.textContent.trim() === value
            || (node.classList.contains("switch")
              && node.firstChild.firstChild.textContent === value)
            || (node.classList.contains("version_file") && node.firstChild.title === value));
        if (target) target.click();
      }
      if (name === "pick") {
        const [, place, row_name] = value.match(/^(?:(\d+):)?(.*)$/);
        const field = top.querySelectorAll(".picker_field")[Number(place || 1) - 1];
        if (field) field.click();
        const row = [...document.querySelectorAll(".picker_row")]
          .find((node) => node.title === row_name);
        if (row) row.click();
      }
      if (name === "fill") {
        const [index, ...text] = value.split(":");
        const target = top.querySelectorAll("input, textarea")[Number(index) - 1];
        if (target) {
          target.focus();
          target.value = text.join(":");
          target.dispatchEvent(new Event("input"));
        }
      }
    }
  });
});

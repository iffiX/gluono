// The demo's bridge: it answers the page's four requests from sample data,
// where the window's bridge answers from the service.
const GB = 1024 * 1024 * 1024;
const MB = 1024 * 1024;

const DEMO_STATE = {
  machine: {
    version: "0.1.0",
    git: "2.43.0",
    git_lfs: "3.4.1",
    credential_helper: "gluono",
    clone_parent: "~/Projects",
    port: 23245,
    config_dir: "~/.config/gluono",
    is_start_at_login: true,
    commit_name: "Gluono",
    commit_email: "gluono@noreply.invalid",
    language: "zh-CN",
    theme: "dark",
    update: { checked_at: new Date(2026, 11, 23, 9, 12).getTime() / 1000, latest: "0.1.0",
      address: null, is_newer: false, job: null, failure: null },
    failure: null,
    init: { is_done: true, changes: [], missing: [], job: null, failure: null },
  },
  sites: [
    {
      kind: "github",
      label: "GitHub",
      host: "github.com",
      account: "acme",
      state: "ok",
      is_workflow_scope_missing: false,
      is_used_by_git: true,
      repositories: [
        { name: "atlas-assets", full_name: "acme/atlas-assets", is_public: false,
          lfs: "storage", storage: "r2-main",
          prefix: "acme/atlas-assets", folder: "~/Projects/atlas-assets",
          patterns: ["*.blend", "*.png", "*.mp4"],
          matches: [
            { pattern: "*.blend", files: 3, size: 4.8 * GB },
            { pattern: "*.png", files: 2, size: 1.1 * GB },
            { pattern: "*.mp4", files: 1, size: 520 * MB },
          ],
          usage: { in_use: 6.4 * GB, obsolete: 29.7 * GB, trash: 1.5 * GB } },
        { name: "tide-data", full_name: "acme/tide-data", is_public: false,
          lfs: "storage", storage: "lab-nas",
          prefix: "acme/tide-data", folder: "~/Projects/tide-data",
          patterns: ["*.npz", "*.ckpt"],
          matches: [
            { pattern: "*.npz", files: 36, size: 0.8 * GB },
            { pattern: "*.ckpt", files: 1, size: 1.3 * GB },
          ],
          usage: { in_use: 2.1 * GB, obsolete: 0.4 * GB, trash: 0 } },
        { name: "press-kit", full_name: "acme/press-kit", is_public: true, lfs: "site",
          folder: "~/Projects/press-kit",
          patterns: ["*.png", "*.webp"],
          matches: [
            { pattern: "*.png", files: 58, size: 640 * MB },
            { pattern: "*.webp", files: 0, size: 0 },
          ] },
        { name: "field-notes", full_name: "acme/field-notes", is_public: false, lfs: "none",
          folder: "~/Projects/field-notes" },
        { name: "fox-models", full_name: "acme/fox-models", is_public: true, lfs: "none",
          folder: "~/Projects/fox-models",
          suggestions: [
            { pattern: "*.blend", count: 12, size: 2.6 * GB },
            { pattern: "*.exr", count: 48, size: 1.1 * GB },
            { pattern: "*.mp4", count: 3, size: 240 * MB },
          ] },
        { name: "tide-gen", full_name: "acme/tide-gen", is_public: false, lfs: "site",
          folder: null, patterns: ["*.ckpt"] },
        { name: "lantern", full_name: "acme/lantern", is_public: true, lfs: "none",
          folder: null },
      ],
    },
    {
      kind: "cnb",
      label: "CNB",
      host: "cnb.cool",
      account: "acme-lab",
      state: "ok",
      is_used_by_git: true,
      repositories: [
        { name: "atlas-assets", full_name: "acme-lab/atlas-assets", is_public: false,
          lfs: "storage", storage: "r2-main",
          prefix: "acme/atlas-assets", folder: "~/Projects/atlas-assets",
          patterns: ["*.blend", "*.png", "*.mp4"],
          usage: { in_use: 6.4 * GB, obsolete: 29.7 * GB, trash: 1.5 * GB } },
      ],
    },
  ],
  storages: [
    { name: "r2-main", kind: "s3", provider: "r2", state: "ok",
      address: "https://4f2a.r2.cloudflarestorage.com/gluono-main",
      size: 38.2 * GB, objects: 1204, trash: 2.1 * GB, obsolete: 29.7 * GB,
      prefixes: [
        { prefix: "acme/atlas-2025", size: 0, objects: 0,
          in_use: null, obsolete: null, trash: 0.6 * GB, files: [] },
        { prefix: "acme/atlas-assets", size: 36.1 * GB, objects: 1180,
          in_use: 6.4 * GB, obsolete: 29.7 * GB, trash: 1.5 * GB,
          files: [
            { path: "wolf/wolf_body.blend", pattern: "*.blend", in_use: 1.9 * GB,
              obsolete_count: 9, obsolete: 12.6 * GB },
            { path: "wolf/wolf_rig.blend", pattern: "*.blend", in_use: 1.2 * GB,
              obsolete_count: 4, obsolete: 5.8 * GB },
            { path: "wolf/scene_master.blend", pattern: "*.blend", in_use: 1.7 * GB,
              obsolete_count: 0, obsolete: 0 },
            { path: "wolf/textures/fur.png", pattern: "*.png", in_use: 640 * MB,
              obsolete_count: 2, obsolete: 1.1 * GB },
            { path: "wolf/textures/eye.png", pattern: "*.png", in_use: 460 * MB,
              obsolete_count: 0, obsolete: 0 },
            { path: "wolf/motions/run.mp4", pattern: "*.mp4", in_use: 520 * MB,
              obsolete_count: 9, obsolete: 10.2 * GB },
          ] },
      ] },
    { name: "lab-nas", kind: "directory", provider: null, state: "ok",
      address: "/mnt/nas/gluono",
      size: 2.5 * GB, objects: 39, trash: 0, obsolete: 0.4 * GB,
      prefixes: [
        { prefix: "acme/tide-data", size: 2.5 * GB, objects: 39,
          in_use: 2.1 * GB, obsolete: 0.4 * GB, trash: 0,
          files: [
            { path: "ckpt/vae64.ckpt", pattern: "*.ckpt", in_use: 1.3 * GB,
              obsolete_count: 0, obsolete: 0 },
            { path: "data/train.npz", pattern: "*.npz", in_use: 0.8 * GB,
              obsolete_count: 2, obsolete: 0.4 * GB },
          ] },
      ] },
    { name: "b2-archive", kind: "s3", provider: "b2", state: "ok",
      address: "https://s3.us-west-004.backblazeb2.com/gluono-archive",
      size: 3.4 * GB, objects: 88, trash: 0, obsolete: 0,
      prefixes: [
        { prefix: "acme/old-renders", size: 3.4 * GB, objects: 88,
          in_use: 3.4 * GB, obsolete: 0, trash: 0,
          files: [
            { path: "renders/v1_turntable.mp4", pattern: "*.mp4", in_use: 2.2 * GB,
              obsolete_count: 0, obsolete: 0 },
            { path: "renders/v1_stills.zip", pattern: "*.zip", in_use: 1.2 * GB,
              obsolete_count: 0, obsolete: 0 },
          ] },
      ] },
  ],
  sign_in: null,
};

// A storage on an SFTP server, empty. demo_scene.js adds it for ?sftp, and
// with its host showing another key for ?sftp=changed.
const DEMO_SFTP_STORAGE = { name: "nas-sftp", kind: "sftp", provider: null, state: "ok",
  address: "sftp://backup@nas.local:2222/volume1/gluono",
  size: 0, objects: 0, trash: 0, obsolete: 0, prefixes: [] };
const DEMO_HOST_KEY = { key_type: "ssh-ed25519",
  fingerprint: "SHA256:3vF8kq0mZ2XyLw1rT7uJpN4bC9dHsE6aGQoV5iYxKlM" };

// A storage in a folder of a Google Drive. demo_scene.js adds it for
// ?drive, and with its sign-in ended for ?drive=expired.
const DEMO_DRIVE_STORAGE = { name: "drive-iris", kind: "google_drive", provider: null,
  state: "ok", address: "iris@example.com/Gluono", size: 1.8 * GB, objects: 24, trash: 0,
  obsolete: 0.3 * GB,
  prefixes: [
    { prefix: "acme/field-notes", size: 1.8 * GB, objects: 24, in_use: 1.5 * GB,
      obsolete: 0.3 * GB, trash: 0,
      files: [
        { path: "scans/site_a.tif", pattern: "*.tif", in_use: 0.9 * GB,
          obsolete_count: 2, obsolete: 0.3 * GB },
        { path: "scans/site_b.tif", pattern: "*.tif", in_use: 0.6 * GB,
          obsolete_count: 0, obsolete: 0 },
      ] },
  ] };
// The account a Google sign-in of the demo names. With ?drive_sign_in=done
// the sign-in ends at once.
const DEMO_DRIVE_ACCOUNT = "iris@example.com";
const DEMO_DRIVE_SIGNED = new URLSearchParams(location.search).get("drive_sign_in") === "done";

// A site whose sign-in expired, with the list the machine last read.
// demo_scene.js adds it for ?signed_out.
const DEMO_SIGNED_OUT_SITE = {
  kind: "gitlab",
  label: "GitLab",
  host: "gitlab.com",
  account: "acme",
  state: "sign_in_expired",
  is_workflow_scope_missing: false,
  is_used_by_git: true,
  repositories: [
    { name: "kiln-textures", full_name: "acme/kiln-textures", is_public: false,
      lfs: "storage", storage: "lab-nas", prefix: "gitlab.com/acme/kiln-textures",
      folder: "~/Projects/kiln-textures", patterns: ["*.exr"] },
    { name: "glaze-notes", full_name: "acme/glaze-notes", is_public: false, lfs: "none",
      folder: null },
    { name: "pottery-scans", full_name: "acme/pottery-scans", is_public: true, lfs: "site",
      folder: null, patterns: ["*.ply"] },
  ],
};

// A site on GitLab beside GitHub: a project of the account's own namespace
// whose path GitHub's acme/atlas-assets shares, projects of subgroups whose
// LFS on GitLab is on, one of them five long parts deep, and one in GitLab's
// own LFS. demo_scene.js adds it for ?gitlab, with its prefix on r2-main.
const DEMO_GITLAB_LONG_PATH = "acme-visual-effects-studio/archive-department/"
  + "legacy-productions/season-two-materials/character-turntable-renders";
const DEMO_GITLAB_SITE = {
  kind: "gitlab",
  label: "GitLab",
  host: "gitlab.com",
  account: "acme",
  state: "ok",
  is_workflow_scope_missing: false,
  is_used_by_git: true,
  repositories: [
    { name: "atlas-assets", full_name: "acme/atlas-assets", is_public: false,
      is_site_lfs_check_on: false, lfs: "storage", storage: "r2-main",
      prefix: "gitlab.com/acme/atlas-assets", folder: "~/Projects/gitlab/atlas-assets",
      patterns: ["*.blend"],
      matches: [{ pattern: "*.blend", files: 2, size: 1.4 * GB }],
      usage: { in_use: 1.4 * GB, obsolete: 0.2 * GB, trash: 0 } },
    { name: "acme-studio/renders/turntables", full_name: "acme-studio/renders/turntables",
      is_public: false, is_site_lfs_check_on: true, lfs: "none",
      folder: "~/Projects/turntables",
      suggestions: [{ pattern: "*.exr", count: 64, size: 3.2 * GB }] },
    { name: DEMO_GITLAB_LONG_PATH, full_name: DEMO_GITLAB_LONG_PATH, is_public: false,
      is_site_lfs_check_on: true, lfs: "none", folder: null },
    { name: "acme-studio/press/brand-kit", full_name: "acme-studio/press/brand-kit",
      is_public: true, is_site_lfs_check_on: true, lfs: "site", folder: null,
      patterns: ["*.png"] },
  ],
};
const DEMO_GITLAB_PREFIX = { prefix: "gitlab.com/acme/atlas-assets", size: 1.6 * GB,
  objects: 9, in_use: 1.4 * GB, obsolete: 0.2 * GB, trash: 0,
  files: [
    { path: "wolf/wolf_body.blend", pattern: "*.blend", in_use: 0.9 * GB,
      obsolete_count: 1, obsolete: 0.2 * GB },
    { path: "wolf/wolf_rig.blend", pattern: "*.blend", in_use: 0.5 * GB,
      obsolete_count: 0, obsolete: 0 },
  ] };

const DAY = 86400;
// The time of the newest sample commit a clean moves, and of the newest one
// in the trash.
const DEMO_NEWEST_COMMIT = new Date(2026, 11, 12, 18, 40).getTime() / 1000;
const DEMO_NEWEST_TRASHED = new Date(2026, 10, 2, 11, 15).getTime() / 1000;
// The storages whose plan moves nothing: after the clean's fetch, every
// object the figures count obsolete is in use.
const DEMO_NOTHING_TO_MOVE = new Set(["lab-nas"]);
// The sample trash of a repository with a local folder here: older
// versions of its first two files with obsolete ones, two of the first and
// three of the second, its trash's bytes split 3 to 1. A repository with
// none holds 14 objects.
const DEMO_TRASH_COUNTS = [2, 3];
const DEMO_TRASH_SHARES = [0.75, 0.25];
const DEMO_TRASH_OBJECTS = 14;

// The sample versions of a file, newest commit first: a commit id made up
// from the path, its time, and sizes that add up to the file's total.
function demo_versions(path, count, total, newest) {
  let seed = 7;
  for (const character of path) seed = (Math.imul(seed, 31) + character.charCodeAt(0)) >>> 0;
  const versions = [];
  let left = total;
  for (let n = 0; n < count; n += 1) {
    let commit = "";
    let value = (seed + n * 40503) >>> 0;
    while (commit.length < 40) {
      value = (Math.imul(value, 1103515245) + 12345) >>> 0;
      commit += (value >>> 8).toString(16).padStart(6, "0");
    }
    const share = n === count - 1 ? left : Math.round(total / count * (n % 2 ? 1.1 : 0.9));
    left -= share;
    versions.push({ commit: commit.slice(0, 40), size: share,
      committed_at: newest - n * 3 * DAY - (n % 4) * 5400 });
  }
  return versions;
}

// A repository of a sample clean or trash: its files with their versions,
// largest first, its objects and its bytes.
function demo_repository(prefix, files, newest) {
  const listed = files.map(([path, count, total]) =>
    ({ path, count, size: total, versions: demo_versions(path, count, total, newest) }))
    .sort((a, b) => b.size - a.size || (a.path < b.path ? -1 : 1));
  return { prefix, files: listed,
    objects: listed.reduce((sum, file) => sum + file.count, 0),
    size: listed.reduce((sum, file) => sum + file.size, 0) };
}

// The clean a storage's sample prefixes plan: every obsolete version, or
// none.
function demo_clean(storage) {
  const repositories = DEMO_NOTHING_TO_MOVE.has(storage.name) ? [] : storage.prefixes.filter((prefix) => prefix.obsolete > 0)
    .map((prefix) => demo_repository(prefix.prefix, prefix.files
      .filter((file) => file.obsolete > 0)
      .map((file) => [file.path, file.obsolete_count, file.obsolete]), DEMO_NEWEST_COMMIT));
  return { repositories, refused: [],
    size: repositories.reduce((total, repository) => total + repository.size, 0),
    objects: repositories.reduce((total, repository) => total + repository.objects, 0) };
}

// What a storage's sample trash holds.
function demo_purge(storage) {
  const repositories = storage.prefixes.filter((prefix) => prefix.trash > 0)
    .map((prefix) => prefix.in_use == null
      ? { prefix: prefix.prefix, files: null, objects: DEMO_TRASH_OBJECTS, size: prefix.trash }
      : demo_repository(prefix.prefix, prefix.files.filter((file) => file.obsolete > 0)
        .slice(0, DEMO_TRASH_COUNTS.length)
        .map((file, index) => [file.path, DEMO_TRASH_COUNTS[index],
          Math.round(prefix.trash * DEMO_TRASH_SHARES[index])]), DEMO_NEWEST_TRASHED));
  return { repositories,
    size: repositories.reduce((total, repository) => total + repository.size, 0),
    objects: repositories.reduce((total, repository) => total + repository.objects, 0) };
}

// The actions the sample data follows. Any other answers the same document.
const DEMO_ACTIONS = {
  set_language: ({ language }) => { DEMO_STATE.machine.language = language; },
  set_theme: ({ theme }) => { DEMO_STATE.machine.theme = theme; },
  sign_in: ({ kind, storage }) => {
    if (kind === "google_drive") {
      const is_done = DEMO_DRIVE_SIGNED && !storage;
      DEMO_STATE.sign_in = { kind, label: "Google Drive", host: "google.com",
        user_code: "WXYZ-ABCD", address: "https://www.google.com/device", is_running: !is_done,
        account: is_done ? DEMO_DRIVE_ACCOUNT : null, storage: storage || null, failure: null };
      return;
    }
    DEMO_STATE.sign_in = kind === "gitlab"
      ? { kind, label: "GitLab", host: "gitlab.com", user_code: "GL7Q-K2MX",
        address: "https://gitlab.com/oauth/device", is_running: true, account: null,
        storage: null, failure: null }
      : { kind, label: "GitHub", host: "github.com", user_code: "WDJB-MJHT",
        address: "https://github.com/login/device", is_running: true, account: null,
        storage: null, failure: null };
  },
  cancel_sign_in: () => { DEMO_STATE.sign_in = null; },
  forget_storage: ({ storage }) => {
    DEMO_STATE.storages = DEMO_STATE.storages.filter((item) => item.name !== storage);
  },
  trust_host_key: ({ storage }) => {
    const found = DEMO_STATE.storages.find((item) => item.name === storage);
    if (found) Object.assign(found, { state: "ok", failure: null });
  },
  plan_clean: ({ storage }) => {
    const found = DEMO_STATE.storages.find((item) => item.name === storage);
    if (found) found.clean = demo_clean(found);
  },
  plan_purge: ({ storage }) => {
    const found = DEMO_STATE.storages.find((item) => item.name === storage);
    if (found) found.purge = demo_purge(found);
  },
  init: () => { Object.assign(DEMO_STATE.machine.init, { is_done: true, changes: [] }); },
  set_site_used_by_git: ({ host, is_on }) => {
    for (const site of DEMO_STATE.sites) if (site.host === host) site.is_used_by_git = is_on;
  },
};

// The plan of an init on an account that is not set up, as the service
// reads it: a new include, a new Gluono file and a new registration with
// its start at login.
function demo_init_changes() {
  const added = (lines) => lines.map((text) => ({ kind: "added", text }));
  const site = ["[credential \"https://github.com\"]", "\thelper =",
    "\thelper = /usr/bin/gluono credential", "[url \"https://github.com/\"]",
    "\tinsteadOf = git@github.com:", "\tinsteadOf = ssh://git@github.com/"];
  const head = (command) => "# Gluono's git configuration. Gluono rewrites this file, and `gluono "
    + command + "` deletes it.";
  const include = { place: "/home/acme/.gitconfig", lines: added(["", "[include]",
    "\tpath = \"/home/acme/.config/gluono/gluono.gitconfig\""]) };
  return [include,
    { place: "/home/acme/.config/gluono/gluono.gitconfig", lines: added([head("deinit"),
      "[filter \"lfs\"]", "\tclean = git-lfs clean -- %f", "\tsmudge = git-lfs smudge -- %f",
      "\tprocess = git-lfs filter-process", "\trequired = true",
      "[credential \"http://127.0.0.1:23245\"]", "\thelper =", "\thelper = /usr/bin/gluono credential",
      ...site]) },
    { place: "/home/acme/.config/systemd/user/gluono.service", lines: added([
      "# Gluono's service. `gluono init` writes this file, and `gluono deinit` deletes it.",
      "[Unit]", "Description=Gluono service on 127.0.0.1", "", "[Service]",
      "ExecStart=\"/usr/bin/gluono\" serve", "Restart=on-abnormal", "", "[Install]",
      "WantedBy=default.target"]) },
    { place: "/home/acme/.config/systemd/user/default.target.wants/gluono.service",
      lines: added(["enabled"]) }];
}

// The passphrase of the sample export, and the sample export: the sample
// sites and storages with made-up tokens and keys, written by gluono settings export.
const DEMO_PASSPHRASE = "Sample-Pass-2026";
const DEMO_EXPORT_TEXT =
  "-----BEGIN AGE ENCRYPTED FILE-----\n" +
  "YWdlLWVuY3J5cHRpb24ub3JnL3YxCi0+IHNjcnlwdCBIeVFMRGkrMWw4WmNxQkhr\n" +
  "YmpUSGJ3IDE5ClN4Z29iUEZ0ZzlXanZsZVJlSEZ1c3pUb2doZmF5MUZKS21wRDR4\n" +
  "UlJkTmcKLS0tIFM2Ui8zZXR5UncyMndrNXByc2QrSmk2a3BKeFpRbzJpTklNeVpv\n" +
  "RkxkbzgKb64uUIm9vPkCOahr7EZn+3QTuao0waESij0HfEfgHLxuuOhoBNPmtHOG\n" +
  "juQMYttneDrWhsEj/HY+7ArP7XZlwhjjHEEWwSpfAarrFod/9ypcQkEIQjpFApfo\n" +
  "uCmf588M8oQ3iWmkr8lno5rWFs6JA3rjeyjTv+qtxdQGtesunKrD7eoOr5wEQ2YJ\n" +
  "xcchMhuCKz7HZvxvJ5lH31nV4cKS2Zto6G03+qJ0qTqmgpe/k1IEvvsR0198t2vb\n" +
  "YrdE00KgaP5da2PlaB5xMUSnF/tkPju3oJNYSy+FBUfPW1I0TuvBmZwn+0gkbsvI\n" +
  "8ahmN2GdVw1eVdORzOk7oKgzvkkJVGpJlSiRC7ZkM7eRKuIG68a+pmdEmr4Wp/df\n" +
  "SoJmik24hPcAV4xgkf2/fPG9gMEZ+ZTwiWB470G6CBuirRltVCmioTcDG+WjtE9F\n" +
  "UTr47nlnr6TBAygEHUmzA1eJWtyr3/85YsXSs7oCEATaNEjiUQJDkevJaLoZBEgQ\n" +
  "TdeuBeFZPiqXMBxFUkETawcvbYd8j6RhK5xP1/99PQpqMkC1DjY8/Ia+nD8xXUMY\n" +
  "ueXw9YQrZjH+qDc4LYT9+X9JPMkl5ziCWLi+OTYYorIp+ngvOAmwPM6Tm3F0nNgp\n" +
  "fK/U+QcEYKfQAwcnv/ExZeyJ6A2CHrFX35MCNHluTYPsKgdWZKBifAMw8h8Vi0oR\n" +
  "lSnBjlNzK938PR0FVMjN/m1QtvKvubDjejojbXXBzyq3Kqe4KbWMzXBZNtEBuJ4m\n" +
  "Yo2J5Iq4lPuJPLPFcyhUr2a4RgH2LbSlqhBcLZHhe4/pxn8Jl2UaCIGsgGnBPzrn\n" +
  "92bGzt5zQxfTzEdlkBO5kCdul6ZaaigdIdemAvwYpS2U4r2olfoa5vaJZy2N0XQi\n" +
  "KhoJ8wdf/USCIzSve5Kl7N5DNf1aUhJ2UJIap7OFfMTgNsENOUEOU9rWY4B7j7HQ\n" +
  "72qOSoACxqIlTx6DLlyJn1Cj21Wkrv4XbTf/OoAqlTaS/nRrqZJFc0W/NPnEoSuJ\n" +
  "P4X6JQd1t+t1F+I5hLfjnigPpJjqkD5UpU5KrZAPoV/b5EnHBqCmTtgYOVqZqn/M\n" +
  "id46Q2jHwZjitMOfKbUhX1N+58+o7LASDkO+jnQZw8Nx\n" +
  "-----END AGE ENCRYPTED FILE-----\n";

// The actions whose answer is no document, each answered from the sample
// data. With ?hold in the address their answers never arrive, so a
// screenshot shows the button's job.
const DEMO_ANSWERS = {
  // ?sftp_answer=trust asks to trust the host's key once; another value is
  // the refusal of that code.
  add_storage: (parameters) => {
    if (parameters.provider === "google_drive") {
      DEMO_STATE.storages.push({ ...DEMO_DRIVE_STORAGE,
        name: parameters.name || DEMO_DRIVE_STORAGE.name,
        address: DEMO_DRIVE_ACCOUNT + "/" + (parameters.folder || "Gluono") });
      DEMO_STATE.sign_in = null;
      return JSON.parse(JSON.stringify(DEMO_STATE));
    }
    const answer = new URLSearchParams(location.search).get("sftp_answer");
    const refusal = (code, more) => ({ code, parameters: { name: "sftp-nas-local",
      host: parameters.host || "nas.local", ...more } });
    if (parameters.provider !== "sftp" || !answer) return JSON.parse(JSON.stringify(DEMO_STATE));
    if (answer === "trust") {
      return parameters.host_key ? JSON.parse(JSON.stringify(DEMO_STATE))
        : refusal("ssh_host_key_unknown", DEMO_HOST_KEY);
    }
    return refusal(answer, {});
  },
  export: () => ({ text: DEMO_EXPORT_TEXT, sites: 1, storages: 3 }),
  import: ({ text, passphrase }) => {
    if (!text.includes("BEGIN AGE ENCRYPTED FILE")) return { code: "export_invalid", parameters: {} };
    if (passphrase !== DEMO_PASSPHRASE) return { code: "export_passphrase_wrong", parameters: {} };
    return { added_sites: [{ host: "cnb.cool", account: "acme-lab" }], replaced_sites: [],
      skipped_sites: [{ host: "github.com", account: "acme" }],
      added_storages: [{ name: "b2-archive" }], replaced_storages: [],
      skipped_storages: [{ name: "r2-main" }, { name: "lab-nas" }], unreachable: ["b2-archive"] };
  },
};
const DEMO_HOLD = new URLSearchParams(location.search).has("hold");

window.gluono_bridge = {
  state: async () => JSON.parse(JSON.stringify(DEMO_STATE)),
  ask: async (action, parameters) => {
    if (DEMO_ANSWERS[action]) {
      if (DEMO_HOLD) return new Promise(() => {});
      return DEMO_ANSWERS[action](parameters || {});
    }
    if (DEMO_ACTIONS[action]) DEMO_ACTIONS[action](parameters || {});
    return JSON.parse(JSON.stringify(DEMO_STATE));
  },
  pick_folder: async () => null,
  pick_file: async () => "/home/user/.ssh/id_ed25519",
  open_url: (url) => window.open(url, "_blank", "noopener"),
  quit: () => {},
};

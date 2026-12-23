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
    language: "zh-CN",
    theme: "dark",
    update: { checked_at: new Date(2026, 11, 23, 9, 12).getTime() / 1000, latest: "0.1.0",
      address: null, is_newer: false, job: null, failure: null },
    failure: null,
  },
  sites: [
    {
      kind: "github",
      label: "GitHub",
      host: "github.com",
      account: "iffiX",
      state: "ok",
      repositories: [
        { name: "atlas-assets", full_name: "iffiX/atlas-assets", is_public: false,
          lfs: "storage", storage: "r2-main",
          prefix: "iffiX/atlas-assets", folder: "~/Projects/atlas-assets",
          patterns: ["*.blend", "*.png", "*.mp4"],
          matches: [
            { pattern: "*.blend", files: 3, size: 4.8 * GB },
            { pattern: "*.png", files: 2, size: 1.1 * GB },
            { pattern: "*.mp4", files: 1, size: 520 * MB },
          ],
          usage: { in_use: 6.4 * GB, obsolete: 29.7 * GB, trash: 2.1 * GB } },
        { name: "tide-data", full_name: "iffiX/tide-data", is_public: false,
          lfs: "storage", storage: "lab-nas",
          prefix: "iffiX/tide-data", folder: "~/Projects/tide-data",
          patterns: ["*.npz", "*.ckpt"],
          matches: [
            { pattern: "*.npz", files: 36, size: 0.8 * GB },
            { pattern: "*.ckpt", files: 1, size: 1.3 * GB },
          ],
          usage: { in_use: 2.1 * GB, obsolete: 0, trash: 0 } },
        { name: "press-kit", full_name: "iffiX/press-kit", is_public: true, lfs: "site",
          folder: "~/Projects/press-kit",
          patterns: ["*.png", "*.webp"],
          matches: [
            { pattern: "*.png", files: 58, size: 640 * MB },
            { pattern: "*.webp", files: 0, size: 0 },
          ] },
        { name: "field-notes", full_name: "iffiX/field-notes", is_public: false, lfs: "none",
          folder: "~/Projects/field-notes" },
        { name: "fox-models", full_name: "iffiX/fox-models", is_public: true, lfs: "none",
          folder: "~/Projects/fox-models",
          suggestions: [
            { pattern: "*.blend", count: 12, size: 2.6 * GB },
            { pattern: "*.exr", count: 48, size: 1.1 * GB },
            { pattern: "*.mp4", count: 3, size: 240 * MB },
          ] },
        { name: "tide-gen", full_name: "iffiX/tide-gen", is_public: false, lfs: "site",
          folder: null, patterns: ["*.ckpt"] },
        { name: "lantern", full_name: "iffiX/lantern", is_public: true, lfs: "none",
          folder: null },
      ],
    },
    {
      kind: "cnb",
      label: "CNB",
      host: "cnb.cool",
      account: "iffi-X",
      state: "ok",
      repositories: [
        { name: "atlas-assets", full_name: "iffi-X/atlas-assets", is_public: false,
          lfs: "storage", storage: "r2-main",
          prefix: "iffiX/atlas-assets", folder: "~/Projects/atlas-assets",
          patterns: ["*.blend", "*.png", "*.mp4"],
          usage: { in_use: 6.4 * GB, obsolete: 29.7 * GB, trash: 2.1 * GB } },
      ],
    },
  ],
  storages: [
    { name: "r2-main", kind: "s3", provider: "r2", state: "ok",
      address: "https://4f2a.r2.cloudflarestorage.com/gluono-main",
      size: 38.2 * GB, objects: 1204, trash: 2.1 * GB, obsolete: 29.7 * GB, public_url: null,
      prefixes: [
        { prefix: "iffiX/atlas-assets", size: 36.1 * GB, objects: 1180,
          in_use: 6.4 * GB, obsolete: 29.7 * GB, trash: 2.1 * GB,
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
      size: 2.1 * GB, objects: 37, trash: 0, obsolete: 0, public_url: null,
      prefixes: [
        { prefix: "iffiX/tide-data", size: 2.1 * GB, objects: 37,
          in_use: 2.1 * GB, obsolete: 0, trash: 0,
          files: [
            { path: "ckpt/vae64.ckpt", pattern: "*.ckpt", in_use: 1.3 * GB,
              obsolete_count: 0, obsolete: 0 },
            { path: "data/train.npz", pattern: "*.npz", in_use: 0.8 * GB,
              obsolete_count: 0, obsolete: 0 },
          ] },
      ] },
    { name: "b2-archive", kind: "s3", provider: "b2", state: "ok",
      address: "https://s3.us-west-004.backblazeb2.com/gluono-archive",
      size: 3.4 * GB, objects: 88, trash: 0, obsolete: 0, public_url: null,
      prefixes: [
        { prefix: "iffiX/old-renders", size: 3.4 * GB, objects: 88,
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

// A site whose sign-in expired, with the list the machine last read.
// demo_scene.js adds it for ?signed_out.
const DEMO_SIGNED_OUT_SITE = {
  kind: "gitlab",
  label: "GitLab",
  host: "gitlab.com",
  account: "iffiX",
  state: "sign_in_expired",
  repositories: [
    { name: "kiln-textures", full_name: "iffiX/kiln-textures", is_public: false,
      lfs: "storage", storage: "lab-nas", prefix: "iffiX/kiln-textures",
      folder: "~/Projects/kiln-textures", patterns: ["*.exr"] },
    { name: "glaze-notes", full_name: "iffiX/glaze-notes", is_public: false, lfs: "none",
      folder: null },
    { name: "pottery-scans", full_name: "iffiX/pottery-scans", is_public: true, lfs: "site",
      folder: null, patterns: ["*.ply"] },
  ],
};

// The clean a storage's sample prefixes plan: every obsolete version.
function demo_clean(storage) {
  const repositories = storage.prefixes.filter((prefix) => prefix.obsolete > 0)
    .map((prefix) => ({ prefix: prefix.prefix, size: prefix.obsolete,
      files: prefix.files.filter((file) => file.obsolete > 0).map((file) =>
        ({ path: file.path, count: file.obsolete_count, size: file.obsolete })) }));
  const size = repositories.reduce((total, repository) => total + repository.size, 0);
  const objects = repositories.reduce((total, repository) =>
    total + repository.files.reduce((sum, file) => sum + file.count, 0), 0);
  return { repositories, refused: [], size, objects };
}

// The actions the sample data follows. Any other answers the same document.
const DEMO_ACTIONS = {
  set_language: ({ language }) => { DEMO_STATE.machine.language = language; },
  set_theme: ({ theme }) => { DEMO_STATE.machine.theme = theme; },
  sign_in: ({ kind }) => {
    DEMO_STATE.sign_in = { kind, label: "GitHub", host: "github.com", user_code: "WDJB-MJHT",
      address: "https://github.com/login/device", is_running: true, failure: null };
  },
  cancel_sign_in: () => { DEMO_STATE.sign_in = null; },
  forget_storage: ({ storage }) => {
    DEMO_STATE.storages = DEMO_STATE.storages.filter((item) => item.name !== storage);
  },
  plan_clean: ({ storage }) => {
    const found = DEMO_STATE.storages.find((item) => item.name === storage);
    if (found) found.clean = demo_clean(found);
  },
};

window.gluono_bridge = {
  state: async () => JSON.parse(JSON.stringify(DEMO_STATE)),
  ask: async (action, parameters) => {
    if (DEMO_ACTIONS[action]) DEMO_ACTIONS[action](parameters || {});
    return JSON.parse(JSON.stringify(DEMO_STATE));
  },
  pick_folder: async () => null,
  open_url: (url) => window.open(url, "_blank", "noopener"),
};

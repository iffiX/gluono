// The demo's bridge: it answers the page from sample data, where the window's
// shell answers from the service.
const GB = 1024 * 1024 * 1024;
const MB = 1024 * 1024;

const DEMO_STATE = {
  machine: {
    version: "0.1.0",
    git: "2.43.0",
    git_lfs: "3.4.1",
    port: 47321,
    is_start_at_login: true,
    config_dir: "~/.config/gluono",
    update_checked: "今天 09:12",
  },
  sites: [
    {
      kind: "github",
      label: "GitHub",
      account: "iffiX",
      state: "ok",
      repositories: [
        { name: "atlas-assets", is_public: false, lfs: "storage", storage: "r2-main",
          prefix: "iffiX/atlas-assets", folder: "~/Projects/atlas-assets",
          patterns: ["*.blend", "*.png", "*.mp4"],
          matches: [
            { pattern: "*.blend", files: 3, size: 4.8 * GB },
            { pattern: "*.png", files: 2, size: 1.1 * GB },
            { pattern: "*.mp4", files: 1, size: 520 * MB },
          ],
          usage: { in_use: 6.4 * GB, old: 29.7 * GB, trash: 2.1 * GB } },
        { name: "tide-data", is_public: false, lfs: "storage", storage: "lab-nas",
          prefix: "iffiX/tide-data", folder: "~/Projects/tide-data",
          patterns: ["*.npz", "*.ckpt"],
          matches: [
            { pattern: "*.npz", files: 36, size: 0.8 * GB },
            { pattern: "*.ckpt", files: 1, size: 1.3 * GB },
          ],
          usage: { in_use: 2.1 * GB, old: 0, trash: 0 } },
        { name: "press-kit", is_public: true, lfs: "site", folder: "~/Projects/press-kit",
          patterns: ["*.png", "*.webp"],
          matches: [
            { pattern: "*.png", files: 58, size: 640 * MB },
            { pattern: "*.webp", files: 0, size: 0 },
          ] },
        { name: "field-notes", is_public: false, lfs: "none", folder: "~/Projects/field-notes" },
        { name: "fox-models", is_public: true, lfs: "none", folder: "~/Projects/fox-models" },
        { name: "tide-gen", is_public: false, lfs: "site", folder: null, patterns: ["*.ckpt"] },
        { name: "lantern", is_public: true, lfs: "none", folder: null },
      ],
    },
    {
      kind: "cnb",
      label: "CNB",
      account: "iffi-X",
      state: "ok",
      repositories: [
        { name: "atlas-assets", is_public: false, lfs: "storage", storage: "r2-main",
          prefix: "iffiX/atlas-assets", folder: "~/Projects/atlas-assets",
          patterns: ["*.blend", "*.png", "*.mp4"],
          usage: { in_use: 6.4 * GB, old: 29.7 * GB, trash: 2.1 * GB } },
      ],
    },
  ],
  storages: [
    { name: "r2-main", kind: "s3", state: "ok",
      address: "https://4f2a.r2.cloudflarestorage.com/gluono-main",
      size: 38.2 * GB, objects: 1204, trash: 2.1 * GB, public_url: null,
      prefixes: [
        { prefix: "iffiX/atlas-assets", in_use: 6.4 * GB, old: 29.7 * GB, trash: 2.1 * GB,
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
    { name: "lab-nas", kind: "directory", state: "ok",
      address: "/mnt/nas/gluono",
      size: 2.1 * GB, objects: 37, trash: 0, public_url: null,
      prefixes: [
        { prefix: "iffiX/tide-data", in_use: 2.1 * GB, old: 0, trash: 0,
          files: [
            { path: "ckpt/vae64.ckpt", pattern: "*.ckpt", in_use: 1.3 * GB,
              obsolete_count: 0, obsolete: 0 },
            { path: "data/train.npz", pattern: "*.npz", in_use: 0.8 * GB,
              obsolete_count: 0, obsolete: 0 },
          ] },
      ] },
    { name: "b2-archive", kind: "s3", state: "ok",
      address: "https://s3.us-west-004.backblazeb2.com/gluono-archive",
      size: 3.4 * GB, objects: 88, trash: 0, public_url: null,
      prefixes: [
        { prefix: "iffiX/old-renders", in_use: 3.4 * GB, old: 0, trash: 0,
          files: [
            { path: "renders/v1_turntable.mp4", pattern: "*.mp4", in_use: 2.2 * GB,
              obsolete_count: 0, obsolete: 0 },
            { path: "renders/v1_stills.zip", pattern: "*.zip", in_use: 1.2 * GB,
              obsolete_count: 0, obsolete: 0 },
          ] },
      ] },
  ],
  sign_in: { code: "WDJB-MJHT" },
  suggestions: {
    "fox-models": [
      { pattern: "*.blend", count: 12, size: 2.6 * GB },
      { pattern: "*.exr", count: 48, size: 1.1 * GB },
      { pattern: "*.mp4", count: 3, size: 240 * MB },
    ],
    gluono: [],
    lantern: [],
  },
};

window.gluono_bridge = {
  state: async () => DEMO_STATE,
};

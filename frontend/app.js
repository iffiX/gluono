// The window's page. It draws one state document, which the bridge returns,
// and every action goes back through the bridge.

// The words, Chinese alone until locales/ holds both catalogs.
const WORDS = {
  "page.repositories": "仓库",
  "page.storages": "存储",
  "page.settings": "设置",
  "page.storage_details": "存储详情",
  "page.repository_details": "仓库详情",
  "details.repository": "仓库",
  "details.site": "托管平台",
  "details.storage": "存储",
  "details.kind": "类型",
  "details.address": "地址",
  "details.state": "状态",
  "details.objects": "对象",
  "details.public": "公开下载",
  "match.files": "{count} 个文件 · {size}",
  "match.none": "没有匹配的文件",
  "group.pattern": "按规则",
  "group.file": "按文件",
  "bar.files": "{count} 个文件 · {size}",
  "bar.obsolete": "{count} 个版本 · {size}",
  "back": "‹ 返回",
  "filter": "按名称筛选",
  "visibility.public": "公开",
  "visibility.private": "私有",
  "site.ok": "已登录",
  "site.signed_out": "登录已失效",
  "lfs.none": "未使用 LFS",
  "lfs.site": "平台 LFS",
  "lfs.storage": "存储 {name}",
  "folder.none": "未选择本地仓库",
  "button.configure_lfs": "配置 LFS",
  "button.details": "详情",
  "button.add": "添加",
  "button.cancel": "取消",
  "button.commit": "提交",
  "button.close": "关闭",
  "button.choose": "选择",
  "button.clean": "清理",
  "button.forget": "忘记",
  "button.forget_armed": "再按一次忘记",
  "button.open_console": "打开控制台",
  "button.move_to_trash": "移入回收站",
  "button.test_and_add": "测试并添加",
  "button.export": "导出",
  "button.import": "导入",
  "button.check_update": "检查更新",
  "add_site.title": "添加托管平台",
  "add_site.kind": "类型",
  "button.sign_in": "登录",
  "button.open_browser": "打开浏览器",
  "sign_in.title": "登录",
  "sign_in.code": "验证码",
  "sign_in.code_hint": "在浏览器打开的页面里输入",
  "sign_in.waiting": "等待授权",
  "add_storage.title": "添加存储",
  "add_storage.note": "S3、R2、MinIO、B2、COS、OSS 或目录",
  "add_storage.name": "名称",
  "add_storage.name_hint": "写入每个仓库的 .lfsconfig，每台机器上必须相同",
  "add_storage.kind": "类型",
  "add_storage.connection": "连接",
  "add_storage.address": "地址",
  "add_storage.bucket": "存储桶",
  "add_storage.path": "路径",
  "add_storage.path_style": "路径风格地址",
  "add_storage.path_style_note": "地址写成 <地址>/<存储桶>，自建服务多用这种",
  "configure.title": "配置 LFS",
  "configure.storage": "存储",
  "configure.storage_hint": "提交后不能更改",
  "configure.patterns": "跟踪规则",
  "configure.patterns_hint": "符合规则的文件由 LFS 保存",
  "configure.patterns_found": "大于 10 MB 的文件有 {count} 种扩展名，已加入",
  "configure.patterns_none": "没有规则",
  "configure.pattern_add": "*.psd 或 assets/**",
  "configure.commit": "提交",
  "configure.files": "文件",
  "configure.message": "提交说明",
  "button.choose_folder": "选择本地仓库",
  "button.clone": "克隆",
  "details.folder": "本地仓库",
  "configure.storage_fixed": "已提交，不能更改",
  "configure.convert": "转换已有文件",
  "configure.convert_note": "符合规则的现有文件也交给 LFS，另起一个提交",
  "configure.push": "提交后推送",
  "details.title": "LFS",
  "usage.in_use": "在用",
  "usage.old": "过时",
  "usage.trash": "回收站",
  "storage.ok": "已连接",
  "storage.unreachable": "无法连接",
  "storage.objects": "{count} 个对象",
  "storage.public": "公开下载",
  "storage.public_off": "未开启",
  "storage.public_s3_only": "只有 S3 类型能公开下载",
  "storage.public_count": "公开下载 · {count} 个仓库",
  "public.title": "公开下载",
  "public.switch": "公开下载",
  "public.note": "装了 git-lfs 的任何人都能下载这个仓库的大文件",
  "public.private": "私有仓库不能公开下载",
  "public.not_s3": "只有 S3 类存储能公开下载",
  "public.site": "平台 LFS 由托管平台提供下载",
  "storage.used_by": "{names} 正在使用",
  "kind.s3": "S3",
  "kind.directory": "目录",
  "kind.sftp": "SFTP",
  "clean.title": "清理过时对象",
  "clean.note": "标签和分支最新提交用到的对象不在其中。30 天后从回收站删除。",
  "clean.total": "合计",
  "settings.git": "Git",
  "settings.helper": "git credential helper",
  "settings.helper_on": "已安装",
  "details.usage": "占用",
  "settings.service": "服务",
  "settings.running": "运行中",
  "settings.start_at_login": "登录时启动",
  "settings.transfer": "导出与导入",
  "settings.transfer_note": "托管平台和存储，用口令加密成一段文字",
  "settings.appearance": "外观",
  "settings.about": "关于",
  "settings.update": "更新",
  "settings.settings": "设置",
  "settings.version": "版本",
  "settings.config_dir": "配置目录",
  "settings.latest": "这台机器已经是最新版本。",
  "settings.this_machine": "这台机器",
  "settings.checked_at": "上次检查",
  "settings.language": "语言",
  "settings.theme": "主题",
  "theme.system": "跟随系统",
  "theme.dark": "深色",
  "theme.light": "浅色",
};

const PAGES = ["repositories", "storages", "settings"];
const SITE_KINDS = [
  { key: "github", name: "GitHub", detail: "github.com" },
  { key: "gitlab", name: "GitLab", detail: "gitlab.com" },
  { key: "gitea", name: "Gitea", detail: "自建" },
  { key: "cnb", name: "CNB", detail: "cnb.cool" },
];
const THEMES = ["system", "dark", "light"];
const LANGUAGES = [
  { key: "zh-CN", name: "简体中文" },
  { key: "en", name: "English" },
];
const ICONS = {
  repositories: "M4 5h16v4H4zM4 11h16v4H4zM4 17h16v2H4z",
  storages: "M4 7c0-1.7 3.6-3 8-3s8 1.3 8 3-3.6 3-8 3-8-1.3-8-3zm0 0v10c0 1.7 3.6 3 8 3s8-1.3 8-3V7M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3",
  settings: "M4 7h10M18 7h2M4 17h2M10 17h10M16 5v4M8 15v4",
};

const view = { page: "repositories", storage: null, repository: null, filter: "",
  theme: "dark", language: "zh-CN", site_kind: "github", grouping: {}, armed: null };

// A destructive button arms on its first press and acts on a second press
// within 5 s; a press anywhere else disarms it.
let armed_timer = null;
function arm(key) {
  view.armed = key;
  clearTimeout(armed_timer);
  armed_timer = setTimeout(() => { view.armed = null; draw(); }, 5000);
  draw();
}
document.addEventListener("mousedown", (event) => {
  if (view.armed && !event.target.closest("button.armed")) {
    view.armed = null;
    clearTimeout(armed_timer);
    draw();
  }
}, true);
let state = null;

function word(key, params) {
  let text = WORDS[key] || key;
  for (const name of Object.keys(params || {})) {
    text = text.replace("{" + name + "}", params[name]);
  }
  return text;
}

function size(bytes) {
  if (!bytes) return "0";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const text = value.toFixed(value >= 100 || unit === 0 ? 0 : 1).replace(/\.0$/, "");
  return text + " " + units[unit];
}

// One element: its tag with classes after dots, its attributes, its children.
function h(spec, attrs, ...children) {
  const [tag, ...classes] = spec.split(".");
  const node = document.createElement(tag || "div");
  if (classes.length) node.className = classes.join(" ");
  for (const [name, value] of Object.entries(attrs || {})) {
    if (name.startsWith("on")) node[name] = value;
    else if (value === true) node.setAttribute(name, "");
    else if (value !== false && value != null) node.setAttribute(name, value);
  }
  for (const child of children.flat(Infinity)) {
    if (child == null || child === false) continue;
    node.append(child.nodeType ? child : document.createTextNode(child));
  }
  return node;
}

function button(look, key, onclick, attrs) {
  return h("button" + (look ? "." + look : ""), { type: "button", onclick, ...attrs },
    word(key));
}

// A card: its header, the title in the card-title style with what it is
// about beside it in mono, and the card's own action at its right; then its
// contents. A dialog's title is the grey panel label instead.
function card(title, sub, ...children) {
  return card_with_action(title, sub, null, ...children);
}

function card_with_action(title, sub, action, ...children) {
  return h(".card", null,
    h(".card_header", null,
      h("h2", null, title, sub ? h("span.title_sub", null, sub) : null),
      action),
    ...children);
}

function row({ dot, title, badges, note, sub, reason, actions }) {
  const reasons = [].concat(reason || []);
  return h(".feat", null,
    dot ? h("span.dot." + dot) : null,
    h(".body", null,
      h(".title", null, title, (badges || []).map((b) =>
        h("span.badge" + (b.warn ? ".warn" : ""), null, b.text))),
      note ? h(".note", null, note) : null,
      sub ? h(".sub", null, sub) : null,
      reasons.map((line) => h(".reason", null, line))),
    actions && actions.length ? h(".row_actions", null, actions) : null);
}

function field(key, control, hint) {
  return h(".field", null, h("label", null, word(key)), control,
    hint ? h(".hint", null, word(hint)) : null);
}

function toggle(label, is_on, note, onclick, is_disabled) {
  return h("button.switch" + (is_on ? ".on" : ""),
    { type: "button", onclick, disabled: Boolean(is_disabled) },
    h("span", null, label, note ? h(".reason", null, note) : null),
    h("span.switch_track", null, h("span.switch_thumb")));
}

function figures(usage) {
  return h(".figures", null,
    h("span.muted", null, word("usage.in_use")), h("span.num", null, size(usage.in_use)),
    h("span.muted", null, word("usage.old")), h("span.num", null, size(usage.old)),
    h("span.muted", null, word("usage.trash")), h("span.num", null, size(usage.trash)));
}

// A framed block of a dialog: one step of what the dialog is for.
function block(title, ...children) {
  return h(".block", null, h(".block_title", null, title), ...children);
}

// A dialog over the whole window: its title, what it acts on, its blocks and
// its buttons at the bottom right. `render` returns {body, actions, is_dirty}
// and runs again after each choice made in the dialog.
function dialog(title, subject, render) {
  const body = h(".modal_body.form");
  const actions = h(".form_actions");
  const frame = h(".card.modal", null,
    h(".card_head", null, h("span.panel_title", null, title),
      h("span.sub", null, subject)),
    body, actions);
  const overlay = h(".overlay", null, frame);
  const close = () => overlay.remove();
  function redraw() {
    const parts = render(close, redraw);
    body.replaceChildren(...parts.body.filter(Boolean));
    actions.replaceChildren(...parts.actions);
    frame.classList.toggle("dirty", Boolean(parts.is_dirty));
  }
  redraw();
  document.querySelector(".wrap").append(overlay);
  return close;
}

// The tracked patterns of a draft: each one removable, and a field that
// adds one.
function patterns_editor(draft, redraw) {
  function add() {
    const pattern = draft.pattern_input.trim();
    if (!pattern || draft.patterns.some((item) => item.pattern === pattern)) return;
    draft.patterns.push({ pattern });
    draft.pattern_input = "";
    redraw();
  }
  return [
    draft.patterns.length
      ? h(".chips", null, draft.patterns.map((item) =>
        h("button.chip.on", { type: "button", onclick: () => {
          draft.patterns = draft.patterns.filter((other) => other !== item);
          redraw();
        } }, item.pattern,
        item.count ? h("span.count", null, item.count + " · " + size(item.size)) : null,
        h("span.count", null, "×"))))
      : h(".reason", null, word("configure.patterns_none")),
    h(".row", null,
      h("input", { placeholder: word("configure.pattern_add"), value: draft.pattern_input,
        oninput: (event) => { draft.pattern_input = event.target.value; },
        onkeydown: (event) => { if (event.key === "Enter") add(); } }),
      button("bordered", "button.add", add)),
  ];
}

function commit_message(draft) {
  if (draft.message != null) return draft.message;
  const patterns = draft.patterns.map((item) => item.pattern).join(", ");
  if (!patterns) return "LFS: use " + draft.storage;
  return "LFS: track " + patterns + (draft.storage ? " in " + draft.storage : "");
}

// The commit a dialog makes. With nothing to commit the block stays in its
// place, greyed, and nothing in it can be pressed.
function commit_block(draft, redraw, files, is_disabled) {
  const node = block(word("configure.commit"),
    field("configure.files", h(".sub", null, files.join("  "))),
    field("configure.message", h("input", { disabled: Boolean(is_disabled),
      value: is_disabled ? "" : commit_message(draft),
      oninput: (event) => { draft.message = event.target.value; } })),
    draft.is_convert != null ? toggle(word("configure.convert"), draft.is_convert,
      word("configure.convert_note"),
      () => { draft.is_convert = !draft.is_convert; redraw(); }, is_disabled) : null,
    toggle(word("configure.push"), draft.is_push, null,
      () => { draft.is_push = !draft.is_push; redraw(); }, is_disabled));
  if (is_disabled) node.classList.add("greyed");
  return node;
}

function lfs_word(repository) {
  if (repository.lfs === "storage") return word("lfs.storage", { name: repository.storage });
  return word("lfs." + repository.lfs);
}

function repositories_page() {
  const cards = [h("input", { placeholder: word("filter"), value: view.filter,
    oninput: (event) => { view.filter = event.target.value; draw_rows(); } })];
  const holder = h("div", { style: "display:contents" });
  cards.push(holder);
  function draw_rows() {
    holder.replaceChildren(...state.sites.map((site) => card(site.label, site.account,
      ...site.repositories
        .filter((repository) => repository.name.includes(view.filter))
        .map((repository) => row({
          dot: repository.lfs === "none" ? "off" : "ok",
          title: repository.name,
          badges: [{ text: word("visibility." + (repository.is_public ? "public" : "private")) }],
          note: lfs_word(repository),
          sub: repository.folder || word("folder.none"),
          actions: repository.folder
            ? [button("bordered", "button.details", () => {
              view.repository = { site: site.kind + "/" + site.account, name: repository.name };
              draw();
            }),
              button("bordered", "button.configure_lfs",
                () => configure_dialog(site, repository))]
            : [button("bordered", "button.choose_folder"), button("", "button.clone")],
        })))));
  }
  draw_rows();
  cards.push(card(word("add_site.title"), null,
    h(".form", null,
      field("add_site.kind", picker(SITE_KINDS, view.site_kind, (key) => {
        view.site_kind = key;
        draw();
      })),
      h(".form_actions", null, button("", "button.sign_in", sign_in_dialog)))));
  return cards;
}

// The sign-in of a site: the one-time code the person types into the site's
// own page in the browser, and the wait for the site's answer.
function sign_in_dialog() {
  dialog(word("sign_in.title"), "GitHub", (close) => ({ body: [
    field("sign_in.code", h(".code", null, state.sign_in.code), "sign_in.code_hint"),
    h(".row", null, h("span.dot.wait"), h("span.muted", null, word("sign_in.waiting"))),
  ], actions: [
    button("ghost", "button.cancel", close),
    button("", "button.open_browser"),
  ] }));
}

// Configure LFS, top to bottom: where the files go, which files, whether
// anyone may download them, and the one commit that records it. A
// repository already configured keeps its storage.
function configure_dialog(site, repository) {
  const is_new = repository.lfs === "none";
  const chosen = repository.lfs === "storage" ? repository.storage
    : repository.lfs === "site" ? word("lfs.site") : state.storages[0].name;
  const found = is_new ? state.suggestions[repository.name] || [] : [];
  const before = (repository.patterns || []).join("\n");
  const draft = { storage: chosen,
    patterns: is_new ? [...found] : repository.patterns.map((pattern) => ({ pattern })),
    is_public_download: Boolean(repository.is_public_download),
    pattern_input: "", message: null, is_convert: true, is_push: false };
  dialog(word("configure.title"), repository.folder, (close, redraw) => {
    const storage = state.storages.find((item) => item.name === draft.storage);
    const public_reason = !repository.is_public ? word("public.private")
      : !storage ? word("public.site")
        : storage.kind !== "s3" ? word("public.not_s3") : null;
    if (public_reason) draft.is_public_download = false;
    const is_patterns_changed =
      draft.patterns.map((item) => item.pattern).join("\n") !== before;
    const is_public_changed =
      draft.is_public_download !== Boolean(repository.is_public_download);
    const is_changed = is_new ? draft.patterns.length > 0
      : is_patterns_changed || is_public_changed;
    const files = is_new ? [".lfsconfig", ".gitattributes"]
      : [is_public_changed ? ".lfsconfig" : null,
        is_patterns_changed ? ".gitattributes" : null].filter(Boolean);
    return {
      body: [
        block(word("configure.storage"),
          picker([{ key: word("lfs.site"), name: word("lfs.site") },
            ...state.storages.map((item) => ({ key: item.name, name: item.name,
              detail: word("kind." + item.kind) }))],
          draft.storage, (key) => { draft.storage = key; redraw(); }, !is_new),
          h(".reason", null,
            word(is_new ? "configure.storage_hint" : "configure.storage_fixed"))),
        block(word("configure.patterns"),
          h(".reason", null, found.length
            ? word("configure.patterns_found", { count: found.length })
            : word("configure.patterns_hint")),
          ...patterns_editor(draft, redraw)),
        h(".block.block_switch", null,
          toggle(word("public.switch"), draft.is_public_download,
            public_reason || word("public.note"),
            () => { draft.is_public_download = !draft.is_public_download; redraw(); },
            Boolean(public_reason))),
        commit_block(draft, redraw, files.length ? files : [".gitattributes"], !is_changed),
      ],
      actions: [
        button("ghost", "button.cancel", close),
        button("commit", "button.commit", close, { disabled: !is_changed }),
      ],
      is_dirty: is_changed,
    };
  });
}

// Label and value pairs, read only: the names muted at the left, the values
// in mono at the right.
function facts(pairs) {
  return h(".about", null, pairs.map(([label, value]) => h(".about_row", null,
    h("span.about_key", null, word(label)), h("span.about_value", null, value))));
}

function usage_facts(usage) {
  return facts([["usage.in_use", size(usage.in_use)], ["usage.old", size(usage.old)],
    ["usage.trash", size(usage.trash)]]);
}

// A repository's details, read only, top to bottom: which repository and
// where its files go, how much they take, and which files each tracked
// pattern holds.
function repository_details_page(site, repository) {
  const matches = repository.matches || [];
  return [
    card(word("details.repository"), site.account + "/" + repository.name, facts([
      ["details.site", site.label],
      ["details.folder", repository.folder],
      ["details.storage", repository.lfs === "storage"
        ? repository.storage : word("lfs." + repository.lfs)],
    ])),
    repository.usage ? card(word("details.usage"), null, usage_facts(repository.usage)) : null,
    card(word("configure.patterns"), null, matches.length
      ? matches.map((item) => row({
        title: item.pattern,
        note: item.files
          ? word("match.files", { count: item.files, size: size(item.size) })
          : word("match.none"),
      }))
      : h(".reason", null, word("configure.patterns_none"))),
  ].filter(Boolean);
}

// The repositories of this machine, with a local folder, whose large files
// go to a storage.
function users_of(storage) {
  const names = new Set();
  for (const site of state.sites) {
    for (const repository of site.repositories) {
      if (repository.folder && repository.lfs === "storage"
        && repository.storage === storage.name) names.add(repository.name);
    }
  }
  return [...names];
}

// The repositories of this machine whose large files a storage serves to
// anyone.
function public_count(storage) {
  let count = 0;
  for (const site of state.sites) {
    for (const repository of site.repositories) {
      if (repository.storage === storage.name && repository.is_public_download) count += 1;
    }
  }
  return count;
}

function obsolete_of(storage) {
  return storage.prefixes.reduce((total, prefix) => total + prefix.old, 0);
}

function storages_page() {
  return [h(".card", null,
    ...state.storages.map((storage) => {
      const obsolete = obsolete_of(storage);
      const users = users_of(storage);
      const is_armed = view.armed === "forget:" + storage.name;
      return row({
        dot: storage.state === "ok" ? "ok" : "bad",
        title: storage.name,
        badges: [{ text: word("kind." + storage.kind) }],
        note: [word("storage." + storage.state), size(storage.size),
          word("usage.old") + " " + size(obsolete),
          word("usage.trash") + " " + size(storage.trash)].join(" · "),
        sub: storage.address,
        reason: [public_count(storage)
          ? word("storage.public_count", { count: public_count(storage) }) : null,
          users.length ? word("storage.used_by", { names: users.join("、") }) : null]
          .filter(Boolean),
        actions: [
          button("bordered", "button.details", () => {
            view.storage = storage.name;
            draw();
          }),
          button("danger", "button.clean", () => clean_dialog(storage),
            { disabled: obsolete === 0 }),
          button("danger" + (is_armed ? ".armed" : ""),
            is_armed ? "button.forget_armed" : "button.forget", () => {
              if (!is_armed) return arm("forget:" + storage.name);
              view.armed = null;
              state.storages = state.storages.filter((item) => item !== storage);
              draw();
            }, { disabled: users.length > 0 }),
        ],
      });
    }),
    row({
      dot: "off",
      title: word("add_storage.title"),
      note: word("add_storage.note"),
      actions: [button("", "button.add", add_storage_dialog)],
    }))];
}

// The files of one repository in a storage, summed by tracked pattern.
function by_pattern(files) {
  const groups = new Map();
  for (const file of files) {
    const group = groups.get(file.pattern) || { label: file.pattern, files: 0, in_use: 0,
      obsolete: 0, obsolete_count: 0 };
    group.files += 1;
    group.in_use += file.in_use;
    group.obsolete += file.obsolete;
    group.obsolete_count += file.obsolete_count;
    groups.set(file.pattern, group);
  }
  return [...groups.values()];
}

// One bar per item, longest first, each as long as its share of the
// largest; in use in the first colour, obsolete in the second.
function usage_bars(items) {
  const sorted = [...items].sort((a, b) => (b.in_use + b.obsolete) - (a.in_use + a.obsolete));
  const largest = Math.max(1, ...sorted.map((item) => item.in_use + item.obsolete));
  return h(".bars", null, sorted.map((item) => {
    const total = item.in_use + item.obsolete;
    return h(".bar_row", null,
      h(".bar_head", null,
        h("span.bar_label", { title: item.label }, item.label),
        h("span.bar_value", null, item.files
          ? word("bar.files", { count: item.files, size: size(total) }) : size(total))),
      h(".bar_track", { style: "width:" + (100 * total / largest) + "%" },
        item.in_use ? h("span.bar_in_use", { style: "flex:" + item.in_use }) : null,
        item.obsolete ? h("span.bar_obsolete", { style: "flex:" + item.obsolete }) : null),
      h(".bar_tip", null,
        h("div", null, h("span.swatch.in_use"), word("usage.in_use") + " ",
          h("span.num", null, size(item.in_use))),
        h("div", null, h("span.swatch.obsolete"), word("usage.old") + " ",
          h("span.num", null, word("bar.obsolete",
            { count: item.obsolete_count, size: size(item.obsolete) })))));
  }));
}

// A storage's details, read only, top to bottom: the storage itself, then
// one card per repository it holds, its files by tracked pattern or by file.
function storage_details_page(storage) {
  return [
    card(word("details.storage"), storage.name, facts([
      ["details.kind", word("kind." + storage.kind)],
      ["details.address", storage.address],
      ["details.state", word("storage." + storage.state)],
      ["details.objects", String(storage.objects)],
      ["details.public", storage.kind !== "s3" ? word("storage.public_s3_only")
        : storage.public_url || word("storage.public_off")],
    ])),
    ...storage.prefixes.map((prefix) => {
      const grouping = view.grouping[prefix.prefix] || "pattern";
      const files = prefix.files || [];
      const items = grouping === "pattern" ? by_pattern(files)
        : files.map((file) => ({ label: file.path, in_use: file.in_use,
          obsolete: file.obsolete, obsolete_count: file.obsolete_count }));
      return card(word("details.repository"), prefix.prefix,
        usage_facts({ in_use: prefix.in_use, old: prefix.old, trash: prefix.trash }),
        files.length ? [
          h(".seg_line", null, ["pattern", "file"].map((key) =>
            h("button.seg" + (key === grouping ? ".on" : ""), { type: "button",
              onclick: () => { view.grouping[prefix.prefix] = key; draw(); } },
            word("group." + key)))),
          h(".legend", null,
            h("span", null, h("span.swatch.in_use"), word("usage.in_use")),
            h("span", null, h("span.swatch.obsolete"), word("usage.old"))),
          usage_bars(items),
        ] : null);
    }),
  ];
}

// The clean of one storage: what moves to the trash, by repository and by
// file, and the total.
function clean_dialog(storage) {
  dialog(word("clean.title"), storage.name, (close) => ({ body: [
    ...storage.prefixes.filter((prefix) => prefix.old > 0).map((prefix) =>
      block(prefix.prefix, h(".figures", null,
        ...(prefix.files || []).filter((file) => file.obsolete > 0).flatMap((file) => [
          h("span", null, file.path,
            h("span.muted", null, "  ×" + file.obsolete_count)),
          h("span.num", null, size(file.obsolete))])))),
    h(".figures", null, h("span.muted", null, word("clean.total")),
      h("span.num", null, size(obsolete_of(storage)))),
    h(".reason", null, word("clean.note")),
  ], actions: [
    button("ghost", "button.cancel", close),
    button("danger", "button.move_to_trash", close),
  ] }));
}

// The kinds a storage is added as: each S3 provider by its own words and
// its own fields, then the general S3 kind, then a directory.
const PROVIDERS = [
  { key: "r2", name: "Cloudflare R2", detail: "r2.cloudflarestorage.com", short: "r2",
    console: "https://dash.cloudflare.com/?to=/:account/r2/api-tokens",
    fields: [["account", "账户 ID"], ["bucket", null],
      ["key_id", "Access Key ID"], ["secret", "Secret Access Key", true]],
    address: (v) => "https://" + (v.account || "<账户 ID>") + ".r2.cloudflarestorage.com/"
      + (v.bucket || "<存储桶>") },
  { key: "aws", name: "Amazon S3", detail: "amazonaws.com", short: "s3",
    console: "https://console.aws.amazon.com/iam/home#/security_credentials",
    fields: [["region", "区域", false, "us-east-1"], ["bucket", null],
      ["key_id", "Access Key ID"], ["secret", "Secret Access Key", true]],
    address: (v) => "https://s3." + (v.region || "<区域>") + ".amazonaws.com/"
      + (v.bucket || "<存储桶>") },
  { key: "b2", name: "Backblaze B2", detail: "backblazeb2.com", short: "b2",
    console: "https://secure.backblaze.com/app_keys.htm",
    fields: [["region", "区域", false, "us-west-004"], ["bucket", null],
      ["key_id", "keyID"], ["secret", "applicationKey", true]],
    address: (v) => "https://s3." + (v.region || "<区域>") + ".backblazeb2.com/"
      + (v.bucket || "<存储桶>") },
  { key: "cos", name: "腾讯云 COS", detail: "myqcloud.com", short: "cos",
    console: "https://console.cloud.tencent.com/cam/capi",
    fields: [["region", "地域", false, "ap-shanghai"], ["bucket", null, false, "name-1250000000"],
      ["key_id", "SecretId"], ["secret", "SecretKey", true]],
    address: (v) => "https://cos." + (v.region || "<地域>") + ".myqcloud.com/"
      + (v.bucket || "<存储桶>") },
  { key: "oss", name: "阿里云 OSS", detail: "aliyuncs.com", short: "oss",
    console: "https://ram.console.aliyun.com/manage/ak",
    fields: [["region", "地域", false, "oss-cn-hangzhou"], ["bucket", null],
      ["key_id", "AccessKey ID"], ["secret", "AccessKey Secret", true]],
    address: (v) => "https://" + (v.region || "<地域>") + ".aliyuncs.com/"
      + (v.bucket || "<存储桶>") },
  { key: "minio", name: "MinIO", detail: "自建", short: "minio",
    fields: [["endpoint", null, false, "http://nas.local:9000"], ["bucket", null],
      ["key_id", "Access Key"], ["secret", "Secret Key", true]],
    address: (v) => (v.endpoint || "<地址>") + "/" + (v.bucket || "<存储桶>") },
  { key: "s3", name: "通用 S3", detail: "S3 接口", short: "s3",
    fields: [["endpoint", null, false, "https://"], ["region", "区域", false, "auto"],
      ["bucket", null], ["key_id", "Access Key ID"], ["secret", "Secret Access Key", true]],
    is_path_style: true,
    address: (v) => (v.endpoint || "<地址>") + "/" + (v.bucket || "<存储桶>") },
  { key: "directory", name: "目录", detail: "本机或 NAS", short: "dir", is_apart: true,
    fields: [["path", null, false, "/mnt/nas/gluono"]],
    address: (v) => v.path || "<路径>" },
];

// A picker: a control shaped like an input, over a list fixed to the
// window. Each row is a name, and at its right the detail that tells two
// rows apart.
function picker(rows, chosen, on_pick, is_disabled) {
  const current = rows.find((item) => item.key === chosen);
  const control = h("button.picker_field", { type: "button", disabled: Boolean(is_disabled) },
    h("span", null, current.name), h("span.picker_caret", null, "▾"));
  control.onclick = () => {
    const frame = document.querySelector(".wrap");
    const box = control.getBoundingClientRect();
    const origin = frame.getBoundingClientRect();
    const panel = h(".picker_panel", { style: "left:" + (box.left - origin.left) + "px;top:"
      + (box.bottom - origin.top + 4) + "px;width:" + box.width + "px" },
    rows.map((item) => [
      item.is_apart ? h(".picker_rule") : null,
      h("button.picker_row" + (item.key === chosen ? ".on" : ""), { type: "button",
        onclick: () => { panel.remove(); on_pick(item.key); } },
      h("span", null, item.name), h("span.detail", null, item.detail || "")),
    ]));
    function dismiss(event) {
      if (event.type === "keydown" && event.key !== "Escape") return;
      if (event.type === "mousedown" && panel.contains(event.target)) return;
      panel.remove();
      document.removeEventListener("mousedown", dismiss, true);
      document.removeEventListener("keydown", dismiss, true);
    }
    document.addEventListener("mousedown", dismiss, true);
    document.addEventListener("keydown", dismiss, true);
    frame.append(panel);
  };
  return control;
}

// Add a storage, top to bottom: which kind, the fields that kind names in
// its own words with the address they make, and the name every repository
// will use.
function add_storage_dialog() {
  const draft = { provider: "r2", values: {}, name: "", is_path_style: true };
  dialog(word("add_storage.title"), "", (close, redraw) => {
    const provider = PROVIDERS.find((item) => item.key === draft.provider);
    const preview = h(".sub.address");
    // The address breaks after a slash and nowhere else.
    const show_address = () => preview.replaceChildren(...provider.address(draft.values)
      .split("/").flatMap((part, index, parts) => {
        const piece = h("span", { style: "white-space:nowrap" },
          index < parts.length - 1 ? part + "/" : part);
        return index < parts.length - 1 ? [piece, document.createElement("wbr")] : [piece];
      }));
    show_address();
    const default_name = () => provider.short + "-" + (draft.values.bucket || "main");
    const name_input = h("input", { value: draft.name, placeholder: default_name(),
      oninput: (event) => { draft.name = event.target.value; } });
    const inputs = provider.fields.map(([key, label, is_secret, placeholder]) =>
      h(".field", null,
        h("label", null, label || word("add_storage." + key)),
        h("input", { type: is_secret ? "password" : "text", placeholder: placeholder || "",
          value: draft.values[key] || "",
          oninput: (event) => {
            draft.values[key] = event.target.value;
            show_address();
            name_input.placeholder = default_name();
          } })));
    return {
      body: [
        block(word("add_storage.kind"), picker(PROVIDERS, draft.provider, (key) => {
          draft.provider = key;
          draft.values = {};
          redraw();
        })),
        h(".block", null,
          h(".block_head", null, h(".block_title", null, word("add_storage.connection")),
            provider.console ? button("bordered", "button.open_console") : null),
          ...inputs,
          provider.is_path_style ? toggle(word("add_storage.path_style"), draft.is_path_style,
            word("add_storage.path_style_note"),
            () => { draft.is_path_style = !draft.is_path_style; redraw(); }) : null,
          h(".field", null, h("label", null, word("add_storage.address")), preview)),
        block(word("add_storage.name"), name_input,
          h(".reason", null, word("add_storage.name_hint"))),
      ],
      actions: [
        button("ghost", "button.cancel", close),
        button("commit", "button.test_and_add", close),
      ],
    };
  });
}

// Settings, top to bottom: what this Gluono and the git it set up are
// (read only), its update, then what the person sets.
function settings_page() {
  const machine = state.machine;
  return [
    card(word("settings.about"), null,
      h(".section_label", null, "Gluono"),
      facts([
        ["settings.version", machine.version],
        ["settings.service", word("settings.running") + " · 127.0.0.1:" + machine.port],
        ["settings.config_dir", machine.config_dir],
      ]),
      h(".section_label", null, word("settings.git")),
      facts([
        ["git", machine.git],
        ["git-lfs", machine.git_lfs],
        ["settings.helper", "gluono credential"],
      ])),
    card(word("settings.update"), null,
      facts([["settings.this_machine", machine.version]]),
      h(".update_line", null, word("settings.latest")),
      h(".form_actions", null,
        h("button.bordered", { type: "button" }, "↻ " + word("button.check_update")))),
    card(word("settings.settings"), null,
      h(".form", null,
        field("settings.language", picker(LANGUAGES, view.language, (key) => {
          view.language = key;
          draw();
        })),
        field("settings.theme", picker(THEMES.map((key) => ({ key, name: word("theme." + key) })),
          view.theme, (key) => {
            view.theme = key;
            document.documentElement.dataset.theme = key === "light" ? "light" : "dark";
            draw();
          })),
        h(".field.field_switch", null,
          toggle(word("settings.start_at_login"), machine.is_start_at_login)),
        h(".field", null, h("label", null, word("settings.transfer")),
          h(".row", null, h("span.reason", { style: "flex:1" }, word("settings.transfer_note")),
            button("bordered", "button.export"), button("bordered", "button.import"))))),
  ];
}

function find_repository() {
  if (!view.repository) return null;
  const site = state.sites.find((item) => item.kind + "/" + item.account === view.repository.site);
  const repository = site && site.repositories.find((item) => item.name === view.repository.name);
  return repository ? { site, repository } : null;
}

function draw() {
  const storage = view.page === "storages" && view.storage
    ? state.storages.find((item) => item.name === view.storage) : null;
  const found = view.page === "repositories" ? find_repository() : null;
  // Refresh fetches what lies outside this machine: the sites' repository
  // lists on Repositories, the storages' objects on Storages. Settings has
  // nothing to fetch.
  document.getElementById("refresh").hidden = view.page === "settings";
  const back = document.getElementById("back");
  back.hidden = !storage && !found;
  back.textContent = word("back");
  back.onclick = () => { view.storage = null; view.repository = null; draw(); };
  document.getElementById("page_title").textContent = storage
    ? word("page.storage_details")
    : found ? word("page.repository_details") : word("page." + view.page);
  const content = document.getElementById("content");
  if (storage) content.replaceChildren(...storage_details_page(storage));
  else if (found) content.replaceChildren(...repository_details_page(found.site, found.repository));
  else if (view.page === "repositories") content.replaceChildren(...repositories_page());
  else if (view.page === "storages") content.replaceChildren(...storages_page());
  else content.replaceChildren(...settings_page());
  document.getElementById("tabs").replaceChildren(...PAGES.map((page) => {
    const tab = h("button.tab" + (page === view.page ? ".on" : ""), { type: "button",
      onclick: () => {
        view.page = page;
        view.storage = null;
        view.repository = null;
        draw();
      } });
    tab.innerHTML = '<svg class="icon" width="20" height="20" viewBox="0 0 24 24" '
      + 'fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" '
      + 'stroke-linejoin="round"><path d="' + ICONS[page] + '"/></svg>';
    tab.append(word("page." + page));
    return tab;
  }));
}

async function refresh() {
  state = await window.gluono_bridge.state();
  draw();
}

document.getElementById("refresh").onclick = refresh;
refresh();

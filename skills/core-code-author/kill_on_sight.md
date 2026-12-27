# Kill on sight

Kill on sight is the hygiene check run before any change is called done.
Remove each of these the moment you see it.

- **A panic path outside tests.** `unwrap`, `expect`, `panic!`, `todo!`,
  `unimplemented!`, or indexing that can panic. Return the fault. See
  [coding_style/rust.md](coding_style/rust.md).
- **An error kind outside `errors.rs`.** An `enum` or `struct` deriving
  `thiserror::Error` in any other file, an `anyhow`, a `Box<dyn Error>` or a
  `String` as an error, a kind named after a module (`S3Error`). See
  [coding_style/error.md](coding_style/error.md).
- **A sentence in a refusal.** A refusal built with `format!` for a person
  to read. A refusal is a code and its parameters, worded by the catalogs.
  See [coding_style/error.md](coding_style/error.md).
- **Execution in a library.** `std::env::args`, `std::env::var`,
  `std::process::exit` or a `clap` type outside `cli/`, or a `main.rs` that
  does more than call `cli::entry`. See
  [coding_style/layout.md](coding_style/layout.md).
- **An effect outside its one module.** A `Command` outside `system/`, a
  `cfg(target_os)` outside `platforms/`, a write of the person's git
  configuration outside `git_setup/applier.rs`, a move or deletion of a
  stored object outside `lfs/trash.rs`. See
  [design/general/architecture.md](design/general/architecture.md).
- **A key of Gluono's own at the top of a storage outside `_gluono/`.**
  Whatever Gluono keeps in a storage for itself, now or in a later version,
  is a folder of its own under `_gluono/`, with its line in the layout of
  [design/storage/storage.md](design/storage/storage.md), "The object layout".
- **An effect in a renderer.** A file write, a process or a clock read
  inside a `render` function or in `cleanup_plan.rs`. Rendering is pure. See
  [design/general/architecture.md](design/general/architecture.md).
- **A behaviour changed on one side alone.** A choice of what a
  repository, a storage or a site is offered, refused or shown, made in
  `cli/` or in `service/` and missing from the other, or a library function
  one of them skips. See [design/general/architecture.md](design/general/architecture.md).
- **A detached task.** A `tokio::spawn` whose handle is dropped. See
  [coding_style/rust.md](coding_style/rust.md).
- **Blocking work on an async thread.** `std::process::Command`, a hash of a
  whole object, or any other call that blocks, inside an `async fn` and
  outside `spawn_blocking`. See [coding_style/rust.md](coding_style/rust.md).
- **A secret that can be printed.** A derived `Debug` or a `Display` on a
  type that holds a key or a token, or a key or a token in a log line, a
  refusal's parameters, the state document or a committed file.
- **A developer's real git configuration written from a checkout.** Any
  path to `~/.gitconfig` under `--dev`. See
  [design/general/development.md](design/general/development.md).
- **`unsafe` in `gluono`**, or an `unsafe` block in `gluono_gui` without
  its `// SAFETY:` comment.
- **A crate that is no row of the dependency table.** See
  [design/general/min_support.md](design/general/min_support.md).
- **Speckled types.** One concept split into a configuration struct, a data
  struct, a renderer and an applier. Merge it into one type with an explicit
  constructor. Rendering and applying remain two concepts. See
  [design/general/type_design.md](design/general/type_design.md).
- **Opaque names.** `Manager`, `Handler`, `loader.rs`, `config_thing.rs`,
  or any name a reviewer cannot decode alone. See
  [design/general/type_design.md](design/general/type_design.md) and
  [coding_style/naming.md](coding_style/naming.md).
- **Grab-bag modules.** `utils/`, `helpers/`, `common/`, `misc/`, or a
  `helpers.rs` or `misc.rs` inside a module. See
  [coding_style/layout.md](coding_style/layout.md).
- **Scattered constants.** One value declared in two modules, or a value
  the person changes declared as a constant.
- **Bools without `is_` or `has_`** (or `can_` and `should_` where they read
  better), in Rust, in a JSON key of the
  configuration or state document, or in the page's JavaScript.
- **Shouting caps.** Uppercase words for emphasis in comments, doc comments
  or prose.
- **A comment that makes code act like a person, or hangs a tail on a
  fact.** `the service knows`, `the backend answers`, a `, which ...` tail,
  more than one `, so`, or more than three comma pieces in a sentence. See
  "Sentence shapes" in [coding_style/comment.md](coding_style/comment.md).
- **A comment, hint or error message that narrates reasoning** instead of
  stating the fact. See [coding_style/comment.md](coding_style/comment.md).
- **A behaviour on one system alone.** An install, an upgrade, an uninstall,
  a start at login, a command's output or a look of the window that differs
  between Linux, macOS and Windows with no row that names the difference
  and the system's fact behind it. See "One behaviour on every system" in
  [design/general/architecture.md](design/general/architecture.md).
- **Text that does not fit its box.** A box of the page that scrolls
  sideways, a name that sticks out of its row or is cut with no ellipsis,
  or entries of the bar of unequal width, with a name of 60 characters and
  no space in the field. See "Text that does not fit" in
  [design/ui/visual.md](design/ui/visual.md).
- **An `#[allow]` without its fact, or a gate not run.** `cargo fmt`,
  `clippy`, `cargo test`, `node --test` and both `gitleaks` scans pass on
  every change. See [agent_work_rule/commit.md](agent_work_rule/commit.md).
- **A person, a round or a real machine in a tracked file.** The owner's
  name outside the copyright line, the README's author line and the
  repository's address. A round's number, a decision's date, or who decided.
  A real host, home path, address, account or core list in an example, a
  test, a comment or a script. See
  [agent_work_rule/commit.md](agent_work_rule/commit.md).
- **Unasked survival machinery.** Persistence, reconciliation or migration
  added on nobody's request so that state outlives a restart, a reinstall
  or an upgrade of an unreleased version. Before a release, a clean
  reconfigure or a reinstall is the recovery path, and a released version
  gets a migration design when the user asks for it. It is never mixed into a
  commit that was asked to do something else.

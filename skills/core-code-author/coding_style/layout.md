# Layout

Layout is the set of rules that decide where a file goes and what it
holds. The tree itself, and why each directory is its kind, is
[../design/general/repository_tree.md](../design/general/repository_tree.md).

## Example: a library module carries no execution

```text
# BAD: a hyphen in the name, a grab-bag module, argument parsing in a library
gluono/core/src/git-setup/helpers.rs
    pub fn run() {
        let args: Vec<String> = std::env::args().collect();   // execution in a library
        let home = std::env::var("HOME").unwrap_or_default();  // environment in a library
        ...
        std::process::exit(1);
    }

# GOOD: the library takes explicit values, cli/ reads and exits
gluono/core/src/git_setup/renderer.rs
    pub struct GitConfigRenderer { ... }
    impl GitConfigRenderer {
        pub fn new(sites: &[Site], helper_path: &Path, service_port: u16) -> Self { ... }
        pub fn render(&self) -> String { ... }
    }
gluono/core/src/cli/init.rs
    pub fn run(arguments: &InitArguments, environment: &Environment) -> ExitCode { ... }
```

## Names of files and directories

| Rule | Reason |
| --- | --- |
| A file, a directory and a crate are named in `under_score`: `cleanup_plan.rs`, `git_setup/`, `gluono_gui`. Never a hyphen, never camelCase. | Rust's module names are already `under_score`, and one spelling across the tree leaves nothing to guess. |
| A directory names a role: `backends/`, `git_setup/`, `platforms/`. `utils/`, `helpers/`, `common/`, `misc/`, `new/` and `tmp/` do not exist as source directories. | A grab-bag directory collects code nobody can find by its name. |
| A module is one concept, named after it, so a reader guesses its contents from the file name. `utils.rs`, `helpers.rs` and `misc.rs` do not exist. | The same reason, one level down. |
| A directory module is `<name>/mod.rs`. A `<name>.rs` beside a `<name>/` directory does not exist. | A directory then holds the whole of its module, and moving it moves everything. |

## The library and `cli/`

The crate `gluono` is a library and one program. Every module of it is a
library, except `cli/`, which holds all the execution.

| Rule | Reason |
| --- | --- |
| `main.rs` calls `cli::entry` and does nothing else. | The program's whole behaviour is then in modules a test can call. |
| `cli/entry.rs` parses the command line with `clap` and dispatches. Each other file of `cli/` is one subcommand of `gluono`, with a `run` function. | A reader finds a subcommand from its name, and a new subcommand is a new file. |
| Only `cli/` reads the command line or the environment, or exits the process. A test reads the environment where it needs a fact of the machine it runs on, and never sets it. | A library that reads `HOME` or exits cannot be tested in a process shared with other tests. |
| A library module takes every value it needs as an explicit argument, or reads it from the configuration document through `config/`. | A hidden input is a value nobody can set in a test or see in a review. |
| A new tool is a new file in `cli/` and a new subcommand, never a flag on an unrelated subcommand. | A flag that changes what a subcommand does is a second subcommand nobody can find. |

The principle behind the split is in
[../design/general/architecture.md](../design/general/architecture.md).

## The two crates

| Rule | Reason |
| --- | --- |
| The window, the tray and every web view call are in the crate `gluono_gui` under `gluono/gui/`. The crate `gluono` depends on no window or web view crate. | `gluono` is git's credential helper and starts on every git operation, on machines with no display and no web view library. |
| The crate `gluono` never depends on `gluono_gui`. | The dependency on a web view would then reach `gluono` through it. |
| Each crate keeps its own `constants.rs` and its own `errors.rs` at the top of its `src/`. | A reader of either crate looks in one place for its constants and its error kinds. |

## Constants have one home per crate

Every constant of a crate is declared in its `constants.rs` and nowhere
else, and no value is declared twice. A value the person changes at run time
is a field of the configuration document, never a constant.

```rust
// BAD: the port declared in two modules, free to drift
// service/server.rs
const PORT: u16 = 23245;
// git_setup/renderer.rs
const SERVICE_PORT: u16 = 23245;

// GOOD: constants.rs declares it, both modules use it
use crate::constants::SERVICE_PORT;
```

## Files embedded in the program

The page under `gluono/frontend/`, the unit templates under
`gluono/core/data/services/` and the command line's catalog under
`gluono/core/data/words/` are embedded with `include_str!` or
`include_bytes!` from where they lie. No build step copies them, and no
`data/gui/` exists. One file then has one place, and the page a developer
edits is the page the program serves.

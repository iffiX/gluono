# Architecture

Gluono's architecture is three principles that decide where logic sits.
The logic is in libraries and the execution in `cli/`, the configuration
document is the one source of truth, and rendering is separate from
applying. Each mechanism built on them has its own page in this folder, or
its draft in the work file `tmp-docs/0.1.0.md` until that page exists.

## The logic is in libraries, the execution in `cli/`

Every module of the crate `gluono` is a library of types and functions,
except `cli/`. A library module takes its inputs as explicit arguments and
returns its results. It reads no command line, no environment variable, and
never exits the process. `cli/` reads those, builds the library's values
from them, calls the library and turns the result into words and an exit
code.

| Consequence | Reason |
| --- | --- |
| The service, the command line and the window call the same library functions. | The window and the command line do the same things ([product.md](product.md)), and one function behind both keeps them equal. |
| A test calls a library function with the values it chooses, in a process shared with other tests. | A function that read `HOME` or exited would reach the developer's machine or end the test run. |
| A new subcommand is a new file in `cli/`, and its logic is a library function. | The subcommand file stays a thin wiring a reader checks at a glance. |
| What a repository, a storage or a site is offered, refused or shown is decided by one library function, and `cli/` and `service/` both call it. Neither decides it for itself, and a change of the behaviour reaches both in the same round. | The window and the command line do the same things ([product.md](product.md)). A difference between the two is a branch only one of them tests. |

The file rules that hold this split are in
[../coding_style/layout.md](../coding_style/layout.md).

## The configuration document is the one source of truth

Everything Gluono sets up on a machine is a function of two files. The
configuration document `config.json` holds the sites, the storages, each
repository's local folder and the appearance. The secrets file
`secrets.json` holds each site's token, each storage's key and the
machine's own key. State flows one way:

```text
config.json, secrets.json  ->  render (pure)  ->  the lines of git's global configuration,
                                                  the service registration
                           ->  apply  ->  the person's git configuration, the system's service manager
```

| Rule | Reason |
| --- | --- |
| A change made in the window or on the command line is a write to the configuration document, followed by a render and an apply. No second path edits git's configuration or the service registration by hand. | An uninstall removes exactly what a render names, and a line written by any other path is a line it misses. |
| What a repository uses is in the repository: its committed `.lfsconfig` and `.gitattributes`. The configuration document records only where its local folder is. | A clone has its own configuration on every machine, and the machine's document holds what is the machine's. |
| The state document the page reads is derived from the configuration document and the probes of the moment. It is never written back. | One source cannot disagree with itself. |
| An export contains the sites and the storages of the two files, and an import on another machine sets that machine up from them. | The configuration document is what makes a machine a Gluono machine, so it is what moves. |

## Render and apply are separate layers

A renderer is a pure function from the configuration document to an
artifact: a text, a list of lines, a file's contents. It starts no program,
writes no file and reads no clock. A thin apply layer checks the artifact
and then changes the system.

```rust
// BAD: the renderer writes the person's git configuration
impl GitConfigRenderer {
    pub fn render(&self) -> Result<(), io::Error> {
        let lines = self.build_lines();
        std::fs::write(home.join(".gitconfig"), lines)   // an effect inside render
    }
}

// GOOD: render is pure, apply writes
impl GitConfigRenderer {
    pub fn render(&self) -> String { self.build_lines() }   // configuration -> lines
}
// git_setup/applier.rs
impl GitConfigApplier {
    pub fn apply(&self, lines: &str) -> Result<(), io::Error> { ... }
}
```

| Pair | Pure | Effects |
| --- | --- | --- |
| Git setup | `git_setup/renderer.rs`: the configuration document in, the lines of the global git configuration out | `git_setup/applier.rs`, the only code that writes the person's git configuration |
| Cleaning | `lfs/cleanup_plan.rs`: the objects in a storage and the objects each branch and tag uses in, the objects to move out | `lfs/trash.rs`, the only code that moves or deletes a stored object |

A dry run prints what a render returns and changes nothing. An uninstall
removes exactly the lines the renderer names. The decision to delete data is
a pure function, and it is tested without a storage.

The test of the split: if git and every storage vanished, every renderer and
`cleanup_plan.rs` still compile, run and pass their tests unchanged. A
renderer that fails this has an effect in it.

## One behaviour on every system

What Gluono does is the same on Linux, macOS and Windows: what an install
writes and an uninstall leaves, what an upgrade does to a running service
and an open window, what starts at login, what a command prints and what
the window shows.

| Rule | Reason |
| --- | --- |
| A behaviour is designed for the three systems at once, as one table with a column for each. | iffi's rule of 2026-12-24: the three systems being the same is necessary. A person with two machines learns the product once. |
| A difference a system forces is a row of the page that owns the behaviour, with the system's fact as its reason. | A difference nobody wrote down is a fault found late: on 2026-12-24 an upgrade stopped an open window on Windows alone, and a package of the same version was replaced on Windows alone. |
| A change to one system's side of a behaviour checks the other two in the same round, and the lab proves each. | The code of a system is in `platforms/` alone ([coding_style/rust.md](../coding_style/rust.md)), so one side changes without the others noticing. |


# Rust style

Rust style is the language surface of the two crates, `gluono` and
`gluono_gui`. The intent behind it is shared with
[naming.md](naming.md), [comment.md](comment.md) and [error.md](error.md),
and the crates the two programs are built from are in
[../design/general/min_support.md](../design/general/min_support.md).

## Example

```rust
// BAD: a grab-bag file, a noun bool, a panic on a missing storage, a sentence as an error
// util.rs
pub struct Manager { reachable: bool }

impl Manager {
    pub fn storage(&self, name: &str) -> &Storage {
        self.storages.get(name).unwrap()
    }

    pub fn put(&self, name: &str) -> Result<(), String> {
        Err(format!("No storage named {name} on this machine."))
    }
}

// GOOD: a file named after its concept, an is_ bool, the miss returned as a refusal
// storage_table.rs
pub struct StorageTable { storages: BTreeMap<String, Storage>, is_reachable: bool }

impl StorageTable {
    /// Returns the storage configured under a name.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] with the code `storage_unknown` when this machine
    /// has no storage of that name.
    pub fn storage(&self, name: &str) -> Result<&Storage, Refusal> {
        self.storages.get(name).ok_or_else(|| Refusal::storage_unknown(name))
    }
}
```

## Toolchain, formatting and lints

| Rule | Reason |
| --- | --- |
| Both crates are edition 2024. The toolchain is the one `rust-toolchain.toml` pins, and a checkout, a container and CI all build with it. | One compiler gives one set of warnings, and a lint that appears in CI alone is a red build nobody saw coming. |
| `rustfmt` with its defaults formats every file, and `cargo fmt --all -- --check` passes before every commit. | A default has no settings to argue over. |
| `clippy` runs with warnings as errors. The lints and their levels are set once, in `[workspace.lints]` of the workspace's `Cargo.toml`, and each crate takes them with `lints.workspace = true`. | One list holds every lint, and no crate drifts from it. |
| An `#[allow]` names one lint on one item and has a comment with the fact that makes the lint wrong there. A finding is never silenced to hide a real problem. | An `allow` without its fact reads as a hidden fault. |

## No panics outside tests

`unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!` and indexing that can
panic (`v[i]`, `&s[a..b]`) appear in tests alone. `[workspace.lints]` denies
`clippy::unwrap_used`, `clippy::expect_used`, `clippy::panic`,
`clippy::todo`, `clippy::unimplemented` and `clippy::indexing_slicing`. A
test module and a file under `gluono/core/tests/` open with one `#![allow]` or
`#[allow]` that lists these six, under the comment
`// A test fails by panicking.`, and no other code allows them.

A fault is returned to the code that can act on it. A service that panics
stops every repository's transfers on the machine, and a credential helper
that panics leaves git with no credential and no reason.

`.get(i)`, `.first()`, `.split_first()` and an `Option` matched by hand take
the place of indexing.

## No `unsafe` in `gluono`

`lib.rs` and `main.rs` of the crate `gluono` open with
`#![forbid(unsafe_code)]`. Nothing that crate does needs it, and a
`forbid` cannot be lifted further down.

In `gluono_gui`, `unsafe` appears only where a platform API leaves no other
way. Each block has a `// SAFETY:` comment with the precondition it
relies on, and `clippy::undocumented_unsafe_blocks` is denied.

## Errors

Each crate declares its error kinds in its one `errors.rs`, with
`thiserror`. A signature never holds `anyhow`, a `Box<dyn Error>` or a
`String` as its error. A refusal a person reads is a code and its
parameters, never a formatted sentence. The rules and the reasons are in
[error.md](error.md).

## Async and blocking work

| Rule | Reason |
| --- | --- |
| The async runtime is `tokio`. | One runtime, one set of timers and one I/O driver. |
| Every spawned task is owned: its `JoinHandle` is kept, or it runs in a `JoinSet`, and at shutdown the owner awaits it or aborts it. No handle is dropped to detach a task. | A detached task outlives the shutdown that was meant to stop it, and its failure reaches nobody. |
| Work that blocks does not run on the async threads. A git process started from async code is `tokio::process::Command`, and hashing or reading a whole object runs in `tokio::task::spawn_blocking`. | A blocked async thread stalls every request the service carries, the LFS transfers of every repository among them. |
| A stream hashed chunk by chunk as it arrives, such as a relayed upload, is hashed on the task that reads it. | A chunk is at most a few hundred KiB, and its SHA-256 takes a fraction of a millisecond ([../design/repository/lfs.md](../design/repository/lfs.md), "What the service checks"). |
| A wait, a timeout or a retry interval counts on `Instant`, and `tokio::time` counts on it already. `SystemTime` is for a date stored or shown, such as the moment an object entered the trash. | The wall clock can be set back, and a wait counted on it stretches by the same amount. |

## Where each effect happens

In the crate `gluono`, each kind of effect has one module, and no other
module performs it.

| Effect | Module | Reason |
| --- | --- | --- |
| Starting another program (`git`, `git-lfs`, a package manager) | `system/` | One place holds every command line Gluono builds, its timeout and its environment. |
| Asking which operating system this is. `cfg(target_os)` appears nowhere else. | `platforms/` | A check of the platform spread through the crate is a branch nobody tests. |
| Reading the command line or the environment, and exiting the process | `cli/` | A library with a hidden input cannot be tested or reused ([layout.md](layout.md)). |

## Secrets

A type that holds a key or a token has no `Debug` or `Display` that shows
the value. It derives neither, or its hand-written `Debug` prints a mask. A
type with such a field derives `Debug` freely, since the field prints its
mask, and a test searches the formatted text for the value. A key or a
token is never an argument of a log line, a refusal's parameters or the
state document.

A log line is the first place a person pastes into an issue, and a derived
`Debug` prints every field.

## Order of items in a file

A file has one order, so a reader finds an item by its kind:

1. The `//!` module comment.
1. `mod` lines, in a `mod.rs`.
1. `use` lines in three groups, a blank line between them: `std`, other
   crates, this crate.
1. Functions, `pub` before private.
1. Types, `pub` before private, each followed by its `impl` blocks. The
   inherent `impl` comes first, with `new`, then `pub` methods, then private
   ones. The trait `impl` blocks follow it.
1. The `#[cfg(test)] mod tests` module, last.

A file declares no constant of its own: every constant is in the crate's
`constants.rs` ([layout.md](layout.md)). A value only a test uses is
declared in that test module. A closure used as a named helper (`let tag = |n|
...;` called from several places) is a named function instead.

## Visibility

An item is private unless another module uses it. `pub` marks what `cli/`,
another module or a test under `gluono/core/tests/` calls. A reader then knows
from the declaration how far a change to the item reaches.

## Doc comments

Every `pub` item has a `///` comment, and `missing_docs` is denied. The
comment's shape:

- The first line is one sentence that names what the item is or does, and
  stops.
- A function whose parameters have a meaning beyond their names and types has
  `# Arguments`, one bullet per parameter. A per-parameter fact never sits
  in the opening prose.
- A `pub` function that returns `Result` has `# Errors`, one bullet per
  error kind or variant with the condition that returns it.
  `clippy::missing_errors_doc` is denied.
- A module has one `//!` comment at its top: what the module is, in at most
  five lines.
- A private item gets one line, or none when its name says it.

The sentences follow [comment.md](comment.md): the shortest sentence that
names the mechanism, and no narrated reasoning.

## Other rules

- No uppercase words for emphasis in a comment or a message. Acronyms and
  identifiers keep their own case.
- No commented-out code.
- Tests are placed and written as [../design/general/tests.md](../design/general/tests.md)
  says.

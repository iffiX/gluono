# Errors

An error kind is the type a function returns in its `Err`. This page decides
which kind a failure uses, and the one place a crate declares a kind of its
own. The doc comment that names a function's kinds is in
[rust.md](rust.md), "Doc comments".

## Example

```rust
// BAD: an error type declared in a module and named after it
// backends/s3.rs
pub enum S3Error { Failed(String) }

// BAD: a sentence as the error, a boxed error in the signature
pub fn put(&self, oid: &str) -> Result<(), Box<dyn std::error::Error>> {
    Err(format!("Storage {} is not reachable, check your network.", self.name).into())
}

// GOOD: the standard library's kind says it
pub fn read_pointer(path: &Path) -> Result<String, std::io::Error> {
    std::fs::read_to_string(path)
}

// GOOD: a kind from errors.rs, because the caller acts on it
// errors.rs
#[derive(Debug, thiserror::Error)]
pub enum ObjectPutError {
    #[error("refused: {0}")]
    Refused(#[from] Refusal),
    #[error("storage request failed")]
    Request(#[from] reqwest::Error),
}

// lfs/batch.rs
return Err(Refusal::storage_unknown(name).into());
```

## Rules

| Rule | Reason |
| --- | --- |
| A function whose failures are all of one existing type returns that type: `std::io::Error` for a file, a process or a socket, `serde_json::Error` for a document that does not parse, `reqwest::Error` for an HTTP request. | When the standard library or a dependency already says it, a new kind is a second name for one thing. |
| A crate declares its own kinds in one file, `errors.rs` at the top of its `src/`, with `thiserror`. Never in another module, never per module, never in a test. | A reader finds every kind a crate can return in one file, and two modules never declare the same kind twice. |
| A kind of the crate's own exists because a caller acts on it differently, or because a function fails in more than one way. When every caller does the same thing, the existing type is returned. | A kind nobody matches on is noise in every signature. |
| A kind is named after what happened or what failed: `ObjectPutError`, `Refusal`. Never after a module: `S3Error`, `LfsError`, `GitSetupError`. A variant follows the same rule. | The name tells the caller what to do, and a module's name tells it nothing. |
| A variant that wraps a standard or dependency error keeps it as its `#[source]` or `#[from]`. | The cause chain still reaches the `io::Error`, and a log shows the whole chain. |
| A signature never holds `anyhow::Error`, a `Box<dyn Error>` or a `String` as its error. | A caller cannot match on any of them, and the error becomes a sentence nobody can translate. |
| Every `pub` function that returns `Result` names each kind or variant it returns on purpose under `# Errors`, with the condition. | The caller reads the contract without reading the body. |
| `gluono` and `gluono_gui` keep two `errors.rs`. | Each crate is complete on its own ([layout.md](layout.md), "The two crates"). |

## A refusal is a code

A refusal is a failure a person reads and can act on. A storage this machine
does not have is one, and so are a folder that is no clone of the repository and a
`.gitattributes` with changes nobody committed. It is the type `Refusal` in
`errors.rs`: a code, a `snake_case` word such as `storage_unknown`, and its
named parameters. It never holds a sentence.

The page and the command line each word a refusal from their own catalog.
The page's are `gluono/frontend/locales/`, one per language, and the window's
tray and screens take theirs from them too. The command line's is
`gluono/core/data/words/en.json`, in English alone. A sentence built in Rust
cannot be reworded without a release. Every code has an entry in every
catalog, and a test checks it
([../design/general/tests.md](../design/general/tests.md), "What a change owes").

The `#[error]` text of a kind is for a developer reading a log, in English.
In `gluono`, these places turn an error into the words a person reads:

| Rule | Reason |
| --- | --- |
| `cli/` turns an error into the line the command line prints and into an exit code. | `cli/` is the one module that exits ([rust.md](rust.md), "Where each effect happens"). |
| The service words a refusal for the `message` of an LFS answer from the command line's catalog `gluono/core/data/words/en.json`, in English whatever the window's language. | git-lfs prints that message in the person's terminal as it is, and a terminal shows the command line's words ([../design/repository/lfs.md](../design/repository/lfs.md), "The errors a person reads"). |

## Choosing the kind

At the return site, ask who can fix the failure:

| Who fixes it | Kind |
| --- | --- |
| The person, with what the window or the command line shows | A `Refusal` with its code |
| Nobody in this process: a file, a process, the network, a storage | The existing type of that source, or a variant of `errors.rs` that wraps it |
| The code itself: a value the caller could have checked | The type system first: a parameter type that cannot hold the bad value, or an `Option` the caller matches. A panic is never the answer ([rust.md](rust.md), "No panics outside tests"). |

When no kind fits, the message needs to be better, and the list of kinds
stays as it is.

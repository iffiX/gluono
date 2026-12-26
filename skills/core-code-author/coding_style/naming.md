# Naming

Naming is the set of surface rules for identifiers, so that a reviewer
understands each one without its context. How a type's name is built from
its domain, its thing and its role is
[../design/general/type_design.md](../design/general/type_design.md).

## Example: booleans

```rust
// BAD
fn valid(name: &str) -> bool { ... }       // reads as a getter
let reachable = probe(&storage);           // a noun, unclear that it is a bool
struct Repository { public: bool }         // unclear that it is a bool

// GOOD
fn is_valid(name: &str) -> bool { ... }
let is_reachable = probe(&storage);
struct Repository { is_public: bool }
```

## Rules

| Rule | Reason |
| --- | --- |
| Rust's own casing: `snake_case` for modules, functions, fields and variables, `UpperCamelCase` for types, traits and enum variants, `SCREAMING_SNAKE_CASE` for constants and statics. | `rustc` warns on every other casing, and a warning fails the gate. |
| A boolean starts with `is_` or `has_`: a variable, a field, a function that returns `bool`, and a key of the configuration document or the state document (`is_public`, `has_local_folder`). `can_` and `should_` are allowed where they read better. | The name then reads as a question, and the JSON key matches the field. |
| A module's name says what it holds: `s3_signature.rs`, `cleanup_plan.rs`, `credential_helper.rs`. `manager.rs`, `handler.rs` and `loader.rs` do not exist. | A reader decides from the file name whether to open it. |
| A constant starts with the domain it belongs to: `SERVICE_PORT`, `TRASH_DAYS`, `GITHUB_CLIENT_ID`. | One `constants.rs` holds every constant of a crate, and the prefix groups them. |
| A name says the concrete role: `storage_backend`, `git_operator`. Never `mgr`, `ctx` for something that is no context, or `db` for something that is no database. | A vague or wrong name sends the reader to the definition. |
| A thing of the product has the name `design/general/product.md` fixes for it, in the code as in the window: `site`, `repository`, `storage`, `storage_kind`, `prefix`, `tracked_patterns`, `in_use`, `obsolete`, `trash`. A synonym (`bucket` for a storage, `host` for a site, `remote` for a repository) does not appear. | One name per thing across the code, the page, the command line and the documents ([product.md](../design/general/product.md), "Names that are fixed"). |

## Files and directories

Files and directories are `under_score`, and a file names the one concept it
holds ([layout.md](layout.md)). The page's files under `gluono/frontend/` follow
[javascript.md](javascript.md).

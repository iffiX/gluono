---
name: core-code-author
description: The Gluono engineering standard. Read before writing or changing
  any code in this repository, Rust or JavaScript. Covers where a file goes,
  naming, the order of a file, comments and doc comments, the one errors.rs
  each crate keeps, the configuration document as the source of truth, the
  render and apply split, the window's page and its rules, tests, the
  dependency table and commits. Use when writing a type, reviewing a diff,
  naming anything, choosing an error kind, adding a crate, or planning a
  change before implementing it.
---

# Gluono engineering standard

The Gluono engineering standard is the set of rules every person and every
coding agent follows when changing this repository. Each rule is written
once, in one page of this folder, with its reason.

Read this file first, then the pages your change touches.

## The pages

The standard has three folders and two pages beside them.

**`coding_style/`**, the surface rules: where a file goes, how a thing is
named, how a file is laid out.

| Page | Settles |
| --- | --- |
| [coding_style/layout.md](coding_style/layout.md) | Where a file goes: `under_score` names, no grab-bag directories, library modules versus `cli/`, the two crates, one `constants.rs` and one `errors.rs` per crate, the embedded files. |
| [coding_style/naming.md](coding_style/naming.md) | Rust's casing, `is_` and `has_` booleans, constant prefixes, the product's fixed names in the code. |
| [coding_style/rust.md](coding_style/rust.md) | The toolchain, `rustfmt` and `clippy`, no panics, no `unsafe` in `gluono`, async and blocking work, where each effect happens, secrets, the order of a file, visibility, doc comments. |
| [coding_style/error.md](coding_style/error.md) | Existing error types first, the crate's own kinds in its one `errors.rs`, a refusal as a code and its parameters, `# Errors` on every public function that returns `Result`. |
| [coding_style/comment.md](coding_style/comment.md) | A comment names the thing and stops. The sentence shapes, no narrated reasoning, UI copy, the smallest change. |
| [coding_style/javascript.md](coding_style/javascript.md) | The page's code under `frontend/`: no toolchain, the order of a file, how state reaches the page, how a string reaches the screen, its tests. |

**`design/`**, the judgment: how the program is cut and why.

| Page | Settles |
| --- | --- |
| [design/product.md](design/product.md) | What Gluono is, every settled decision with its reason, the fixed names, what it is not. |
| [design/repository_tree.md](design/repository_tree.md) | The tree, and why each directory is its kind. |
| [design/architecture.md](design/architecture.md) | Library versus `cli/`, the configuration document as the one source of truth, render versus apply. |
| [design/type_design.md](design/type_design.md) | One concept per type, explicit construction, the naming families of Gluono's types. |
| [design/tests.md](design/tests.md) | The four blocks, parallel runs, the mirror rule, what cleaning's tests pin, what a change owes. |
| [design/development.md](design/development.md) | Running from a checkout: `--dev` against `gluono_dev_root/`, port 23246, `GIT_CONFIG_GLOBAL`. |
| [design/min_support.md](design/min_support.md) | The pinned toolchain, Tauri 2, the dependency rule and its table. |
| [design/window.md](design/window.md) | The window: the one state document, the frame, the row, the buttons, the dialogs, refresh, and each page and dialog as approved. |
| [design/visual.md](design/visual.md) | What the accent means, the button tiers, frames, the colour variables. |
| [design/ui_text.md](design/ui_text.md) | How a name and a hint are worded. |
| [design/ui_behavior.md](design/ui_behavior.md) | Which idiom a screen reuses, effect timing, the two-press confirmation, asking before inventing an interaction. |

**`agent_work_rule/`**, how work enters the repository.

| Page | Settles |
| --- | --- |
| [agent_work_rule/commit.md](agent_work_rule/commit.md) | One answerable author, one line `Section: text`, the sections, the checks before a commit, where a change lands. |

[kill_on_sight.md](kill_on_sight.md) is the check to run before any change
is called done. [../doc-author/SKILL.md](../doc-author/SKILL.md) is how every
`.md` in the repository is written.

A mechanism (git setup, LFS, a storage kind, cleaning, a site kind) has its
page in `design/` once it is built. Until then its design is the draft in
the work file `tmp-docs/0.1.0.md`.

## Where a rule comes from

Most rules here were carried from the Neutrino standard,
`/home/iffi/Projects/neutrino/skills/`, and reworded for Rust and for
Gluono. Neutrino's pages are read in place and never edited from here. When
a Gluono page is silent on a question, the Neutrino page it was carried from
is read next. Where the two disagree, the Gluono page holds.

## How the standard reaches every agent

Each rule is written once, in this folder.

- `AGENTS.md` at the top of the repository is the index every agent reads:
  what Gluono is, the commands, the tree, and a table pointing at the page
  that settles each question. It states no rule it does not point to.
- `CLAUDE.md` is one line, `@AGENTS.md`, so Claude Code reads the same index
  and no second copy drifts.

A rule changes here, and `AGENTS.md` only points at it.

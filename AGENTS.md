# AGENTS.md

Gluono: a program for one person's machines that sets up the git already
installed there, so that a repository's large files live in a storage the
person chose (S3, R2, MinIO, a directory, SFTP) through standard Git LFS, and
plain `git add`, `git commit` and `git push` keep working. One Python
distribution, `gluono`: a service on `127.0.0.1:47321`, a command line, and a
window with a tray. The window's page is plain HTML, CSS and JavaScript under
`frontend/`, and the public download is one Cloudflare Worker under `worker/`.

This file is the index. It states no rule it does not point to.

## Reading order

**Must read before any work:**

| Document | What it settles |
| --- | --- |
| [design/product.md](skills/core-code-author/design/product.md) | What Gluono is, every settled decision with its reason, the fixed names, what it is not. |
| [design/repository_tree.md](skills/core-code-author/design/repository_tree.md) | The tree, and why each directory is its kind. |
| `tmp-docs/0.1.0.md` | The work file of the version in flight, in Chinese: the mechanisms drafted so far, the experiments to run first, the task list, and the decisions waiting for iffi. Gitignored, on this machine. |

**The standard.** Gluono follows the Neutrino engineering standard, read in
place and never edited from here: `/home/iffi/Projects/neutrino/skills/`.
Gluono has no copy yet; a copy is a task iffi has not ordered. Until then:

| Neutrino page | Holds for Gluono |
| --- | --- |
| `core-code-author/coding_style/layout.md`, `naming.md`, `python.md`, `exception.md`, `comment.md` | In full, with `gluono/cli/` in the place of `neutrino_hub/cli/` and the command `gluono` in the place of `nhub`. |
| `core-code-author/design/class_design.md`, `class_hierarchy.md` | The rules. The class families are Gluono's own, named as that page names them. |
| `core-code-author/design/architecture.md` | The principles: library versus `cli/`, configuration as the one source of truth, render versus apply. |
| `core-code-author/design/visual.md`, `ui_text.md`, `ui_behavior.md` | The general rules. Neutrino's page-by-page tables do not apply. |
| `core-code-author/design/client.md` | "One state, pushed", the row, "The button rule", "Refresh" and the dialog rules of "The layout": Gluono's window is built as the Neutrino client's is. |
| `core-code-author/design/tests.md`, `development.md`, `min_support.md` | The principles and the client's parts. |
| `core-code-author/agent_work_rule/commit.md` | In full. |
| `core-code-author/kill_on_sight.md` | In full. |
| `doc-author/` | In full, for every `.md` written here. |

Where a Neutrino page and a Gluono page disagree, Gluono's page holds.

## The tree

```
gluono/        The distribution: cli/, config/, sites/, backends/, lfs/,
               git_setup/, system/, platforms/, control/, public/, gui/,
               data/, constants.py, exceptions.py, words.py.
frontend/      The window's page: index.html, style.css, app.js.
worker/        The public download Worker.
demo/          The page over sample data: open demo/index.html.
tests/         Mirrors the tree.
packaging/     build/, install/, ci/, lab/.
skills/        Gluono's design pages.
tmp-docs/      The work file. Gitignored.
```

Only `frontend/`, `demo/` and `skills/` exist so far. The interface design was
approved by iffi on 2026-12-23: `demo/index.html` is the reference, and a change
to it is asked first. Full tree:
[design/repository_tree.md](skills/core-code-author/design/repository_tree.md).

## Conventions that bite

- **Never commit unasked.** When work looks done, ask. One answerable author,
  no agent co-author trailer.
- **English only** in code, comments and the design pages. The work file and
  reports to iffi are Chinese, in the plainest words.
- **Gluono never writes a developer's real git configuration from a
  checkout.** Development runs with `--dev` against `gluono_dev_root/`, and
  git reads the rendered lines through `GIT_CONFIG_GLOBAL`.
- **Nothing deletes a stored object but `gluono/lfs/trash.py`.** What a clean
  moves is decided by the pure `cleanup_plan.py`, and a tag's objects are
  never in it.
- **A storage's key never enters a repository, a log or the state document
  the page reads.**
- **A settled row of product.md is not reopened by an agent.** A change to it
  is asked of iffi first.
- **UI names are the field's technical terms as nouns, and hints carry no
  filler.** The names are fixed in product.md.

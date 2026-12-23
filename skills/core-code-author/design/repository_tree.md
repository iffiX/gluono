# Repository tree

How the repository is arranged, and why each directory is the kind of thing it
is. The rest of this standard governs what goes inside a package; this page
governs the tree itself.

## One package, one page, one Worker

The repository ships one Python distribution, `gluono`, which is the service,
the command line, the window and the tray of one machine. The window's page is
plain HTML, CSS and JavaScript with no toolchain, and the public download is
one Cloudflare Worker in plain JavaScript. The three share no code: the page
reaches the package over the local HTTP API, and the Worker and the package
agree on the object layout of a storage, which is data.

The package is standard library alone, Python 3.9 and later, as the Neutrino
client is. What the window draws through is imported by the shells alone, at
the moment a window opens, and the packaging build vendors those per platform.

```
gluono/              The `gluono` distribution.
  cli/               Every entry point behind `gluono`: entry.py, and one
                     file per subcommand.
  config/            The configuration document and the secrets file: their
                     models, the reader and the writer.
  sites/             One module per site kind (github.py, gitlab.py,
                     gitea.py, cnb.py) behind the interface of site.py.
  backends/          One module per storage kind (s3.py, directory.py,
                     sftp.py) behind the interface of backend.py, and
                     s3_signature.py, the SigV4 signer.
  lfs/               The LFS side: batch.py the Batch API, pointer.py the
                     pointer file, relay.py the transfers the service
                     carries itself, usage.py what each ref uses,
                     cleanup_plan.py what a clean moves, trash.py.
  git_setup/         What Gluono writes into the person's git: renderer.py
                     the lines of the global config, applier.py, and
                     credential_helper.py, git's credential protocol.
  system/            Wrappers around the programs Gluono invokes: git.py,
                     git_lfs.py, package_manager.py.
  platforms/         What differs between Linux, macOS and Windows: the
                     roots, the service registration, the opener.
  control/           The local HTTP server: server.py, routes.py the page's
                     API, lfs_routes.py, page.py, state.py the state
                     document.
  public/            The public download: deploying the Worker and keeping
                     its list of public prefixes.
  gui/               The window's shells and the tray, one file per toolkit.
  data/              Ships inside the package: gui/ the page, copied in at
                     build time, services/ the unit templates, worker/ the
                     Worker's file.
  constants.py       Every constant of the package.
  exceptions.py      Every exception kind of the package.
  words.py           The catalog reader of the command line.
frontend/            The window's page: index.html, style.css, app.js,
                     locales/en.json and locales/zh-CN.json.
worker/              The public download Worker: one JavaScript file and
                     its wrangler.toml.
demo/                The page over sample data, opened in a browser.
tests/               Mirrors gluono/, one directory per package directory,
                     and frontend/ and worker/ beside them.
packaging/           build/ one script per release target, install/ the
                     one-command install scripts, ci/ the post-install
                     checks, lab/ the containers and the MinIO the
                     experiments and the integration suite run against.
skills/core-code-author/   Gluono's own design pages. The rule pages are
                     Neutrino's, read in place (AGENTS.md).
images/              Source artwork and README screenshots; packaging copies
                     images/icons in at build time.
tmp-docs/            Notes about this machine and the work in flight.
                     Gitignored.
pyproject.toml       The distribution: no dependencies, the `gluono` script.
```

## Why each directory is its kind

| Rule | Reason |
| --- | --- |
| `gluono/cli/` holds all execution: `main()`, `argparse` and the wiring. Every other directory of the package is a library of classes and functions with explicit keywords. | The two-tier split of the standard's `coding_style/layout.md`: a library that runs things cannot be tested or reused. |
| A site kind is one file in `sites/`, a storage kind one file in `backends/`, and neither is named anywhere else in the package but the one table that maps a kind's name to its class. | A kind is added by adding a file. A kind's name in a route or in the page is a second place to change. |
| `git_setup/renderer.py` is pure: the configuration document in, the lines of the global git config out. `applier.py` is the only code that writes the person's git config. | Render and apply are separate, as in the standard's `design/architecture.md`: a dry run prints what an install changes, and an uninstall removes exactly the lines the renderer names. |
| `lfs/cleanup_plan.py` is pure: the objects in a storage and the objects each ref uses in, the list of objects to move out. `trash.py` is the only code that moves or deletes an object. | The decision to delete data is the part that is tested hardest, and a pure function is tested without a storage. |
| `system/` is the only directory that starts another program. | One place holds every command line Gluono builds, its timeout and its environment. |
| `platforms/` is the only directory that asks which operating system this is. | A check of the platform spread through the package is a branch nobody tests. |
| `frontend/` is outside the package, and the build copies it into `gluono/data/gui/`. | The page is edited and opened without building anything, as the Neutrino client's page is. |
| `demo/` reads `frontend/` in place and adds one file that answers the page's API from sample data. | The demo shows the real page. A copy of the page drifts. |
| `worker/` is outside the package, and the build copies its one file into `gluono/data/worker/`. | The Worker is deployed from an installed Gluono, which has no checkout. |
| `tests/` mirrors the tree. | A reader finds a module's tests from its path, the mirror rule of the standard's `design/tests.md`. |
| `tmp-docs/` is gitignored. | It holds the work file of the version in flight and notes about one machine. A design that is settled moves into `skills/core-code-author/design/`. |

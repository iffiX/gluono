# Repository tree

The repository tree is the arrangement of Gluono's top-level directories and
of the modules inside the crate `gluono`. This page gives the reason each is
the kind of thing it is. What goes inside a file is the rest of this standard.

## Two crates and one page

The repository is one Cargo workspace of two crates. `gluono` is a library
and the program `gluono`: the service, the command line, and git's
credential helper. `gluono_gui` is the program `gluono_gui`: the window and
the tray on Tauri 2, which `gluono gui` starts. The window's page is plain
HTML, CSS and JavaScript with no toolchain. The public download, planned for
0.3.0, is one Cloudflare Worker in plain JavaScript.

The page reaches the service over the local HTTP API. The Worker and the
service share the object layout of a storage, which is data. Neither
shares code with the crates.

```text
README.md              What Gluono is, the comparison, the install commands.
README.zh-CN.md        The same page in Chinese.
SECURITY.md            The private report, its handling, the known
                       limitations, in English and Chinese.
PRIVACY.md             What Gluono keeps and where, what it contacts, and
                       how it uses Google user data, in English and Chinese.
Cargo.toml             The workspace: the two crates, the shared lints, the
                       release profile, and the version of a release.
.github/workflows/     ci.yml the gates on every push, release.yml the
                       packages of a release (packaging.md).
.github/ISSUE_TEMPLATE/
                       The forms of a bug report, a wish and a question.
rust-toolchain.toml    The pinned Rust version.
gluono/                The program's parts, side by side.
  core/                The crate `gluono`.
    src/
      main.rs          Calls cli::entry and nothing else.
      lib.rs           Declares the modules.
      cli/             entry.rs, and one file per subcommand.
      config/          The configuration document and the secrets file:
                       document.rs and secrets.rs their types, reader.rs,
                       writer.rs, machine_config.rs the two read together,
                       known_entries.rs the entries of unknown kinds,
                       older_shape.rs the reading of an older shape,
                       config_lock.rs the lock between processes;
                       config_export.rs an export of the sites and
                       storages, config_import.rs its import,
                       export_passphrase.rs the passphrase's rule.
      sites/           The site kinds behind the trait of site.rs, github.rs
                       and gitlab.rs, site_http.rs what both send alike;
                       site_registry.rs the sites of this
                       machine, site_token.rs a token kept usable,
                       site_cache.rs what each site returned,
                       repository_listing.rs a site's repositories,
                       repository_clone.rs a clone, local_folder.rs a
                       repository's local folder.
      backends/        One module per storage kind (s3.rs, directory.rs,
                       sftp.rs, google_drive.rs) behind the trait of
                       backend.rs; object_body.rs an object's stream,
                       object_layout.rs the keys; s3_signature.rs the SigV4
                       signer, s3_provider.rs the providers, s3_xml.rs and
                       s3_date.rs what S3 writes and reads;
                       sftp_connection.rs one SFTP connection,
                       sftp_packet.rs its packets; google_oauth.rs Google's
                       sign-in, google_drive_api.rs the Drive API's requests,
                       google_drive_setup.rs a new storage's folder.
      lfs/             The LFS side: batch.rs the Batch API, pointer.rs the
                       pointer file, relay.rs the transfers that pass
                       through the service; lfs_config.rs `.lfsconfig`,
                       git_attributes.rs the LFS lines of `.gitattributes`,
                       attribute_files.rs every attributes file git applies
                       and its tracked patterns, lfs_state.rs a
                       repository's LFS state,
                       lfs_suggestion.rs the suggested patterns,
                       pattern_matches.rs what each pattern matches;
                       usage.rs what each ref uses, cleanup_plan.rs what a
                       clean moves, trash.rs, storage_clean.rs the clones of
                       a storage and its clean, storage_figures.rs the
                       figures of a storage, file_versions.rs the versions
                       of a file, version_list.rs what a clean moves or a
                       trash holds by version; configure_plan.rs what
                       configuring writes and commits, configure_applier.rs
                       the commits.
      git_setup/       What Gluono writes into the person's git: renderer.rs
                       the lines of the global configuration, applier.rs,
                       and credential_helper.rs, git's credential protocol.
      system/          Wrappers around the programs Gluono starts:
                       program.rs a run with a timeout, git.rs, git_lfs.rs,
                       package_manager.rs, systemctl.rs, launchctl.rs,
                       lsof.rs, kill.rs, reg.rs, netstat.rs,
                       powershell.rs, taskkill.rs, whoami.rs, icacls.rs,
                       ssh.rs.
      platforms/       What differs between Linux, macOS and Windows:
                       platform.rs the interface, linux.rs, macos.rs,
                       windows.rs, unix.rs what Linux and macOS share;
                       roots.rs and environment.rs the roots,
                       service_unit.rs the rendered unit of each system.
      service/         The local HTTP server: server.rs, routes.rs the
                       page's API, lfs_routes.rs, basic_auth.rs, page.rs,
                       state.rs the state document, state_model.rs,
                       state_store.rs, jobs.rs, configure_progress.rs a
                       running configure's step and transfer, actions.rs,
                       failure_codes.rs,
                       service_config.rs what the service serves,
                       service_lock.rs the lock of the running service,
                       service_log.rs, service_probe.rs what listens on the
                       port, trash_purge.rs, start_at_login.rs,
                       update_check.rs.
      constants.rs     Every constant of the crate.
      errors.rs        Every error kind of the crate.
      words.rs         The catalog reader of the command line.
    data/              Embedded at compile time: services/ the unit
                       templates, words/ the command line's catalog.
    tests/             Tests that drive the library's public API or the
                       built program; data/ the files released versions
                       wrote, which the tests read.
  gui/                 The crate `gluono_gui`: the window and the tray on
                       Tauri 2. src/ with main.rs, entry.rs the arguments,
                       window.rs, host_request.rs the page's requests,
                       service_events.rs the stream, service_start.rs,
                       screen.rs, tray.rs, window_words.rs the tray's and
                       the screens' words from the page's catalogs,
                       platforms/, constants.rs, errors.rs; data/ host.js
                       and the screens' template;
                       tests/ the window against a fake service;
                       binaries/ the gluono a package build places beside
                       it, and icons/ the icon sizes it scales, both
                       gitignored.
  frontend/            The window's page: index.html, style.css, app.js,
                       bridge.js, locales/en.json and locales/zh-CN.json;
                       tests/ the JavaScript tests, run with `node --test`.
demo/                  The page over sample data, opened in a browser:
                       index.html, demo_bridge.js, demo_scene.js,
                       demo_words.js.
packaging/             build/ one script per release target, the
                       windowless link of the Windows program, the Linux
                       build machine, the icon sizes, the bundler's
                       settings, the MSI's WiX source and the deb's and
                       the rpm's script that ends the running programs;
                       install/
                       install.sh and install.ps1, the one-command install
                       scripts; ci/ the post-install checks; lab/ the
                       containers and the MinIO the experiments and the
                       integration suite run against, the fresh systems the
                       packages are installed on, and the container that
                       builds and checks the window.
skills/                core-code-author/ this standard, with misc/ the
                       definition of the configuration; doc-author/ how
                       every .md is written.
images/                icons/ the program's icons, which gluono/gui/ reads at
                       build time; readme/ the README's pictures.
tmp-docs/              The work file of the version in flight, and notes
                       about this machine. Gitignored.
```

Planned, and absent from the tree:

- For 0.2.0, the site kinds `sites/gitlab.rs` and `cnb.rs`. `gitea.rs`
  has no version yet.
- For 0.3.0, `gluono/core/src/public/`, the public download: deploying the
  Worker and keeping its list of public prefixes.
- For 0.3.0, `worker/`, the public download Worker: one JavaScript file and
  its `wrangler.toml`, with its tests in `worker/tests/`.

## Why each directory is its kind

| Rule | Reason |
| --- | --- |
| The workspace has two crates, and `gluono_gui` is the only one that links a web view. | git starts `gluono` as its credential helper on every operation, so it must start in milliseconds. It must also run on a machine with no display and no web view library. |
| `cli/` holds all execution: `clap`, the dispatch, the reading of the environment and the exit. Every other module of `gluono` is a library of types and functions with explicit arguments. | The split of [../coding_style/layout.md](../../coding_style/layout.md): a library that runs things cannot be tested or reused. |
| A directory module is `<name>/mod.rs`. | A directory then holds the whole of its module. |
| A site kind is one file in `sites/`, a storage kind one file in `backends/`, and neither is named anywhere else in the crate but the one table, in `site.rs` or `backend.rs`, that maps a kind's name to its type. | A kind is added by adding a file. A kind's name in a route or in the page is a second place to change. |
| `git_setup/renderer.rs` is pure: the configuration document in, the lines of the global git configuration out. `applier.rs` is the only code that writes the person's git configuration. | Render and apply are separate ([architecture.md](architecture.md)): a dry run prints what an init changes, and a deinit removes exactly the lines the renderer names. |
| `lfs/cleanup_plan.rs` is pure: the objects in a storage and the objects each ref uses in, the objects to move out. `trash.rs` is the only code that moves or deletes an object. | The decision to delete data is the part tested hardest, and a pure function is tested without a storage. |
| `system/` is the only module that starts another program. | One place holds every command line Gluono builds, its timeout and its environment. |
| `platforms/` is the only module that asks which operating system this is. | A check of the platform spread through the crate is a branch nobody tests. |
| The crate `gluono` in `gluono/core/`, the crate `gluono_gui` in `gluono/gui/` and the page in `gluono/frontend/` sit side by side under `gluono/`, and the page is outside both crates. | Grouped, a part added later has a place, and the parts are not spread over the top of the repository. The page is edited and opened without building anything. |
| `gluono/frontend/`, `gluono/core/data/services/`, `gluono/core/data/words/` and `gluono/gui/data/` are embedded into the program at compile time from where they lie. Nothing copies them, and no `data/gui/` exists. | One file has one place. The page a developer edits is the page the service serves. |
| `demo/` reads `gluono/frontend/` in place and adds the files that answer the page's API from sample data. | The demo shows the real page. A copy of the page drifts. |
| The tests of a part are in that part: `gluono/core/tests/`, `gluono/gui/tests/` and `gluono/frontend/tests/`. The repository has no top-level `tests/`. | Cargo finds a crate's tests in the crate's `tests/` alone. Outside it, each test file needs a line in the manifest, and a file without its line is neither run nor reported. |
| A unit test is in the `tests` module at the foot of the file it tests. `gluono/core/tests/` holds the tests that drive the public API or the built program. | A reader finds a module's tests from its path ([tests.md](tests.md)). |
| The JavaScript tests are in `gluono/frontend/tests/`. | The page has no toolchain, and `node` alone runs its tests. |
| `tmp-docs/` is gitignored. | It holds the work file of the version in flight and notes about one machine. A design that is settled moves into `skills/core-code-author/design/`. |

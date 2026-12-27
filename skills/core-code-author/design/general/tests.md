# Tests

Gluono's tests are four blocks, split by what each touches. The unit, the
program and the page blocks run on the development machine in seconds and
touch nothing outside their own scratch directories. The lab block runs
real git-lfs against real storages in containers, because the seams it
exists for are what the other blocks fake.

| Block | Lives in | Runs | Touches |
| --- | --- | --- | --- |
| unit | the `tests` module at the foot of each file of `gluono/core/src/` | `cargo test -p gluono`, every commit | scratch directories from `tempfile`, and sockets on loopback |
| program | `gluono/core/tests/` | `cargo test -p gluono`, every commit | the same, the built program `gluono` run with `--dev` against a scratch root, and the system's `git` and `git-lfs` with `GIT_CONFIG_GLOBAL` set to a file in the scratch directory |
| page | `gluono/frontend/tests/` | `node --test 'gluono/frontend/tests/**/*.test.js'`, every commit | Node alone: no browser and no network |
| lab | `packaging/lab/` | in containers: two machines, a MinIO and an OpenSSH server | the containers, networks and volumes it creates |

The unit tests of the SFTP kind run OpenSSH's `sftp-server` on a scratch
directory, the program speaking SFTP on its standard input and output, and
pass with no check on a system without it. The kind's tests through `ssh`
are in `gluono/core/tests/backends_sftp.rs`, ignored in a plain run:
`packaging/lab/storage_check.sh` runs them against the lab's server, and
`packaging/ci/sftp_check.sh` against a server on each CI runner.

The tests of the Google Drive kind are in
`gluono/core/tests/backends_google_drive.rs`, against the fake of Google's
sign-in and of the Drive API in `gluono/core/tests/fakes/google_drive.rs`.
Its tests against a real account are ignored in a plain run, and
`packaging/lab/storage_check.sh drive` and `trash_check.sh drive` run them
with a client and a sign-in the environment names.

The tests of the GitLab kind are in `gluono/core/tests/sites_gitlab.rs` and
`cli_repo_gitlab.rs`, against the fake of gitlab.com's sign-in, REST and
GraphQL API and project LFS in `gluono/core/tests/fakes/gitlab.rs`.

No test of the first three blocks writes outside its scratch directory,
reads the developer's git configuration, or connects to an address other
than loopback. The developer's own repositories and storages stay out of
reach of a test run.

## Parallel runs

`cargo test` runs the tests of one binary on several threads of one
process, and `node --test` runs its files in parallel. A test that runs
beside others holds to these rules:

| Rule | Reason |
| --- | --- |
| It listens on a port the system picks (`127.0.0.1:0`), never on a fixed number. | Two tests on one fixed port fail at random. |
| It sets an environment variable on the `Command` it starts, never on its own process. | The environment is shared by every thread, and `std::env::set_var` is `unsafe` in edition 2024. |
| It proves an order of events with a channel or a fake clock, never with a sleep. | A sleep that is long enough on one machine is too short on a loaded runner. |
| No thread, task or child process it starts outlives it. | A leftover task changes the next test's world. |
| It hands no state to the next test. | Tests run in any order, and in any thread. |

## The mirror rule

A reader finds a module's tests from its path.

- A unit test is in the `#[cfg(test)] mod tests` module at the foot of the
  file it tests, and only there. Rust's own form keeps a module and its
  tests at one path and reaches the module's private items with no `#[path]`
  attribute.
- A file under `gluono/core/tests/` drives one surface, and its name is that
  surface: `cli_init.rs` drives `gluono init` through the built
  program, `lfs_routes.rs` drives `service/lfs_routes.rs` over HTTP.
- A scenario that crosses modules belongs to the surface the person
  touches. `gluono settings show` against a live service is a case of
  `cli_settings_show.rs`, because the thing under test is what the person
  typed.
- The fakes shared by `gluono/core/tests/` are in
  `gluono/core/tests/fakes/mod.rs`, never copied into files.
- `gluono/frontend/tests/` mirrors `gluono/frontend/`. A test file is named
  after the file it tests and ends in `.test.js`:
  `gluono/frontend/tests/app.test.js` tests `gluono/frontend/app.js`.

## Cleaning is tested hardest

The decision to delete data is `lfs/cleanup_plan.rs`, a pure function, and
its unit tests are the most detailed of the crate. They pin at least these:

- An object a branch tip or a tag uses is in use, and is never in a plan.
- An object only older commits use is obsolete.
- An object a tag uses is never in a plan, whatever its age.
- An obsolete object stored a second ago is in a plan, and an object in
  neither set is in none.
- A plan lists, for each repository, the objects it moves and the bytes they
  free.

`lfs/trash.rs` is tested against a directory storage in a scratch
directory: a move, a restore, and a deletion after 30 days on a fake clock,
with an object a local tip uses taken back before the purge and before an
emptying.

## What a change owes

- A new module, subcommand or route arrives with its tests in the same
  commit, and every new test holds to the rules of "Parallel runs".
- A new refusal code adds its entry to every catalog of the page and of the
  command line. A unit test fails when a code the crate returns has no entry
  in a catalog.
- A change to `cleanup_plan.rs` adds the case that shows the change.
- The lab block gains a case only when the behaviour needs a real git-lfs,
  a real storage or two machines to exist.

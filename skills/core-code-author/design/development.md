# Running Gluono from a checkout

Development runs Gluono from a checkout with `--dev`. The program is built
by `cargo` and runs against a root of its own inside the working copy, on a
port of its own. A checkout changes nothing in the developer's own git configuration.

## `--dev` runs against `gluono_dev_root/`

```bash
cargo run -p gluono -- --dev settings show
cargo run -p gluono -- --dev serve
```

`--dev` comes before the subcommand. It moves everything Gluono writes about
itself into `gluono_dev_root/` at the top of the working copy, which
`.gitignore` names:

| What | Installed | Under `--dev` |
| --- | --- | --- |
| `config.json` and `secrets.json` | Linux `~/.config/gluono/`, macOS `~/Library/Application Support/Gluono/`, Windows `%APPDATA%\Gluono\` | `gluono_dev_root/` |
| Logs and caches | the system's state directory | `gluono_dev_root/` |
| The port repositories name | 23245 | 23246 |
| The lines of git's global configuration | the person's global git configuration | a file in `gluono_dev_root/` |
| The service's registration | the system's service manager | none: the service is started by hand |

| Rule | Reason |
| --- | --- |
| Under `--dev`, Gluono never writes the developer's `~/.gitconfig` or any other git configuration of the developer's own. | The developer's repositories keep working with whatever they used before, and a fault in a checkout's uninstall removes nothing from them. |
| Git reads the rendered lines through `GIT_CONFIG_GLOBAL`, set to the file in `gluono_dev_root/`. Every git process that `system/` starts under `--dev` has it in its environment. A terminal that runs git against the development service exports it in that terminal alone. | `GIT_CONFIG_GLOBAL` replaces the global file for one process, and git then reads the rendered lines and nothing of the developer's. |
| The service listens on 23246 under `--dev`. When 23246 is held, it moves to the first free spare port, 23247 to 23254. It records that port in the `--dev` root's `config.json`, and its `gluono.gitconfig` rewrites 23246 to it. | A checkout and an installed Gluono then run side by side on one machine. The `--dev` root has a lock of its own, so a checkout's service runs beside the account's installed one. |

Deleting `gluono_dev_root/` removes the configuration, the secrets, the
rendered git lines, the logs and the caches of the checkout.

## The window from a checkout

`gluono_gui` links a web view, and its build needs the web view's
development files. `gluono --dev gui` starts the `gluono_gui` built beside
`gluono`, on the checkout's root and port:

```bash
cargo build -p gluono -p gluono_gui
target/debug/gluono --dev gui
```

A machine without the development files builds and checks `gluono_gui` in a
container. `packaging/lab/gui_check.sh` runs its `clippy`, its tests, the
window under a virtual display, and `clippy` for Windows. It reads
`RUSTUP_HOME` and `CARGO_HOME`, and its first argument is a three-digit
number that names the image and the container:

```bash
packaging/lab/gui_check.sh 001 clippy test window windows build
```

The page alone opens with no build: `demo/index.html` in a browser shows it
over sample data.

## The toolchain

`cargo` reads the Rust version from `rust-toolchain.toml` and uses it in a
checkout, in a container and in CI alike
([min_support.md](min_support.md)). The commands every change passes are in
[../agent_work_rule/commit.md](../agent_work_rule/commit.md), "Before you
ask, run the checks".

# Running Gluono from a checkout

Development runs Gluono from a checkout with `--dev`. The program is built
by `cargo` and runs against a root of its own inside the working copy, on a
port of its own. A checkout changes nothing in the developer's own git configuration.

## `--dev` runs against `gluono_dev_root/`

```bash
cargo run -p gluono -- --dev status
cargo run -p gluono -- --dev serve
```

`--dev` comes before the subcommand. It moves everything Gluono writes about
itself into `gluono_dev_root/` at the top of the working copy, which
`.gitignore` names:

| What | Installed | Under `--dev` |
| --- | --- | --- |
| `config.json` and `secrets.json` | Linux `~/.config/gluono/`, macOS `~/Library/Application Support/Gluono/`, Windows `%APPDATA%\Gluono\` | `gluono_dev_root/` |
| Logs and caches | the system's state directory | `gluono_dev_root/` |
| The service's port | 47321 | 47322 |
| The lines of git's global configuration | the person's global git configuration | a file in `gluono_dev_root/` |

| Rule | Reason |
| --- | --- |
| Under `--dev`, Gluono never writes the developer's `~/.gitconfig` or any other git configuration of the developer's own. | The developer's repositories keep working with whatever they used before, and a fault in a checkout's uninstall removes nothing from them. |
| Git reads the rendered lines through `GIT_CONFIG_GLOBAL`, set to the file in `gluono_dev_root/`. Every git process that `system/` starts under `--dev` has it in its environment. A terminal that runs git against the development service exports it in that terminal alone. | `GIT_CONFIG_GLOBAL` replaces the global file for one process, and git then reads the rendered lines and nothing of the developer's. |
| The service listens on 47322 under `--dev`. | A checkout and an installed Gluono then run side by side on one machine. |

Deleting `gluono_dev_root/` removes the configuration, the secrets, the
rendered git lines, the logs and the caches of the checkout.

## The window from a checkout

`gluono_gui` links a web view, and its build needs the web view's
development files. A machine without them builds and checks `gluono_gui` in
a container. The page alone opens with no build: `demo/index.html` in a
browser shows it over sample data.

## The toolchain

`cargo` reads the Rust version from `rust-toolchain.toml` and uses it in a
checkout, in a container and in CI alike
([min_support.md](min_support.md)). The commands every change passes are in
[../agent_work_rule/commit.md](../agent_work_rule/commit.md), "Before you
ask, run the checks".

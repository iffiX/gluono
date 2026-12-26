# Files

Gluono's files are what it writes about itself on a machine. They sit
under three roots, and each root answers one question. Two of the files
make a machine a Gluono machine: the configuration document `config.json`
and the secrets file `secrets.json`. What they hold follows from
[architecture.md](architecture.md), "The configuration document is the one
source of truth".

## The roots

Each root is one directory, placed on each system as follows:

| Root | Question | Linux | macOS | Windows |
| --- | --- | --- | --- | --- |
| configuration | What has the person set up on this machine? | `$XDG_CONFIG_HOME/gluono`, else `~/.config/gluono` | `~/Library/Application Support/Gluono` | `%APPDATA%\Gluono` |
| state | What happened? The logs. | `$XDG_STATE_HOME/gluono`, else `~/.local/state/gluono` | `~/Library/Logs/Gluono` | `%LOCALAPPDATA%\Gluono\state` |
| cache | What can be fetched again? | `$XDG_CACHE_HOME/gluono`, else `~/.cache/gluono` | `~/Library/Caches/Gluono` | `%LOCALAPPDATA%\Gluono\cache` |

| Rule | Reason |
| --- | --- |
| `platforms/` places the roots, in one file per system that compiles on that system alone. `cli/` reads the environment variables and passes them in as one `PlatformEnvironment`. | Only `platforms/` asks which system this is, and only `cli/` reads the environment ([../coding_style/rust.md](../../coding_style/rust.md), "Where each effect happens"). |
| An XDG variable that holds a relative path is ignored, and the default under `HOME` is used. | The XDG base directory specification says so. |
| A system with no home directory set (`HOME`, or `USERPROFILE` on Windows) is refused with the code `home_unknown`. | A root made up from a guess is a root nobody finds again. |
| Each root is created when Gluono first writes a file into it. | An empty directory tells nobody anything. |

## The two files

`config.json` and `secrets.json` both lie in the configuration root.
`config.json` holds the sites, the storages with the address of each one's
kind, and the local folder of each repository. It also holds the parent
folder of the last clone, the appearance, start at login, and the port the
service moved to when the port repositories name was held:

```json
{
  "version": 1,
  "sites": [{ "kind": "github", "host": "github.com", "account": "sample-account",
              "scopes": ["repo", "workflow"] }],
  "storages": [
    { "name": "r2-main",
      "address": { "kind": "s3", "provider": "r2",
                   "endpoint": "https://4f2a.r2.cloudflarestorage.com",
                   "bucket": "gluono-main", "region": "auto", "is_path_style": true } },
    { "name": "lab-nas", "address": { "kind": "directory", "path": "/mnt/nas/gluono" } },
    { "name": "sftp-nas-local",
      "address": { "kind": "sftp", "host": "nas.local", "user": "backup", "port": 2222,
                   "path": "/volume1/gluono", "sign_in": "key",
                   "host_key": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA..." } }
  ],
  "repositories": [
    { "host": "github.com", "name": "sample-account/atlas-assets", "folder": "/home/sample/atlas-assets" }
  ],
  "clone_parent": "/home/sample",
  "appearance": { "language": "system", "theme": "system" },
  "is_start_at_login": true,
  "service_port": 23247
}
```

`secrets.json` holds the machine key, each site's token and each storage's
key, keyed as `config.json` keys the site or the storage. An S3 storage's key
is its key id and secret, and an SFTP storage's key is its password, or its
private key file's text and the passphrase when it has one:

```json
{
  "version": 1,
  "machine_key": "<64-hex-digits>",
  "sites": [{ "host": "github.com", "account": "sample-account", "token": "<token>",
              "refresh_token": "<refresh-token>", "expires_at": 1798000000 }],
  "storages": [
    { "name": "r2-main", "access_key_id": "<key-id>", "secret_access_key": "<secret>" },
    { "name": "sftp-nas-local", "private_key": "<key file's text>", "passphrase": "<passphrase>" }
  ]
}
```

| Rule | Reason |
| --- | --- |
| A key or a token is in `secrets.json` alone. | The state document the window reads, a log and an issue report all draw on `config.json`. One file is then the one to protect. |
| `secrets.json` is owner-only from its creation. On Linux and macOS it is created with mode 600. On Windows it is created empty. Before the first byte is written, `icacls` removes its inherited entries and its explicit entries for SYSTEM and Administrators, and grants the account full control. | A file restricted after its write is readable by others in between. |
| A write replaces the whole file. The new text goes into a file beside it, is flushed to the disk and is renamed over the old file. | A crash then leaves the old file or the new one, never half of either. |
| When a file's `version` is greater than the one this Gluono writes, Gluono stops with an error that names the file. It does the same for a file with an unknown field or invalid JSON. None of these files is rewritten. | An older Gluono that rewrites a newer file drops every field it does not know. |
| When a file is missing, as on a new machine, Gluono writes it before going on. The new document is empty. The new secrets hold a machine key of 32 random bytes from the system, in hex. | git signs in to the service with the machine key. Another account of the machine cannot read `secrets.json`, so it cannot use the service. |
| A key or a token is the type `Secret`. Its `Debug` prints `Secret(***)`, and it has no `Display`. | A derived `Debug` of a document prints every field into a log line, a key among them. |
| A site's `refresh_token` and `expires_at` are present for a token that expires, and absent for one that does not. Their life is in [sites.md](../repository/sites.md). | A site stores what its sign-in answered. |
| A site's `scopes` in `config.json` are the scopes its sign-in granted, and absent for a sign-in of Gluono 0.1.0 ([sites.md](../repository/sites.md), "Signing in"). A new sign-in replaces them. | They are no secret, and an issue report that draws on `config.json` shows them. |
| Every change to the sites or the storages takes the lock `config.lock` of the configuration root, and reads both files again inside it. | Without it, a refresh in one process and a write in another lose a token or a storage ([sites.md](../repository/sites.md), "The lock"). |
| A storage's `address` is its kind's. An S3 address keeps the `provider` and the `endpoint`, `region` and `is_path_style` composed from the provider's fields, as [storage.md](../storage/storage.md) says. | The S3 kind reads the composed fields alone, and the provider names the fields the window shows. |
| An SFTP address keeps the `host`, the `user`, the `port`, the `path`, the sign-in method `sign_in`, `password` or `key`, and the `host_key` the person accepted, in the form of a line of `known_hosts` with no host and no comment. Its entry in `secrets.json` holds `password`, or `private_key` and `passphrase` when the key has one. | A public key is no secret, and an issue report that draws on `config.json` shows which key the machine trusts. What signs in stays in the one file to protect ([storage.md](../storage/storage.md), "The SFTP kind"). |
| A `config.json` that holds an SFTP storage fails to read in a Gluono older than 0.2.0, with `config_file_invalid`. | The kind is a variant of `address` that 0.1.x does not know, and the file's `version` stays 1. |
| `service_port` is absent while the service listens on the port repositories name. The service writes it, inside the lock `config.lock`, when it moves to a spare port ([lfs.md](../repository/lfs.md), "Starting and stopping"). | Another account of the machine can hold the port. A machine with one account has a `config.json` with no such field. |

The configuration root also holds `gluono.gitconfig`, Gluono's own git
configuration file ([git_setup.md](git_setup.md)). It holds no key and no
token.

The state root holds `service.lock`, the lock the running service holds for
its life ([lfs.md](../repository/lfs.md), "Starting and stopping"). The file is empty, and
the system releases the lock when the service's process ends. Rust's
`File::try_lock` takes it on the three systems alike, so `platforms/` has no
part of it.

The cache root holds `webview/`, the data the window's web view keeps
([window_program.md](../ui/window_program.md)). On macOS the system's WebKit
places that data itself. It also holds `sites/<host>.json`, what each site
answered, and `site_lfs.json`, what each site's LFS answered about a local
clone ([sites.md](../repository/sites.md), "The cache").

The service's registration is outside the roots, where each system's service
manager reads it ([window_program.md](../ui/window_program.md)). `--dev` writes none.

| System | Registration |
| --- | --- |
| Linux | `$XDG_CONFIG_HOME/systemd/user/gluono.service`, else `~/.config/systemd/user/gluono.service` |
| macOS | `~/Library/LaunchAgents/com.gluono.service.plist` |
| Windows | the value `Gluono` of `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, and its start at log on in the value `Gluono` of `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run` |

## The programs

The programs lie where the package of each system puts them
([packaging.md](packaging.md)).

| System | Package | `gluono` | `gluono_gui` |
| --- | --- | --- | --- |
| Linux | deb, rpm | `/usr/bin/gluono` | `/usr/bin/gluono_gui` |
| Linux | tar | `~/.local/bin/gluono` | none |
| macOS | dmg | `/Applications/Gluono.app/Contents/MacOS/gluono`, linked as `/usr/local/bin/gluono` | `/Applications/Gluono.app/Contents/MacOS/gluono_gui` |
| Windows | MSI | `C:\Program Files\Gluono\gluono.exe`, on the system `Path`, and `gluonow.exe` beside it, the service's program | `C:\Program Files\Gluono\gluono_gui.exe` |

## The `--dev` root

`--dev` places every root inside one directory, the `--dev` root. The rest
of what `--dev` changes is in [development.md](development.md).

| Inside the `--dev` root | Is |
| --- | --- |
| `config.json`, `secrets.json` | the configuration root itself |
| `state/` | the state root |
| `cache/` | the cache root |
| `gitconfig` | the file git reads as its global configuration, through `GIT_CONFIG_GLOBAL` |
| `gluono.gitconfig` | Gluono's own git configuration file, which `gitconfig` includes ([git_setup.md](git_setup.md)) |

| Rule | Reason |
| --- | --- |
| The `--dev` root is `GLUONO_DEV_ROOT` when it is set. | A test of the built program then runs it against a scratch directory. |
| Without it, the `--dev` root is `gluono_dev_root/` at the top of the checkout. `cargo run` sets `CARGO_MANIFEST_DIR` to `gluono/core/` of the checkout, and the checkout is two levels above it. A test of the built program removes that variable. | A path compiled into the program puts the build machine's folders into every released program. |
| With neither, `--dev` is refused with the code `dev_root_unknown`. | A `--dev` root guessed from the current directory scatters `gluono_dev_root/` over the working copy. |

# The configuration

Gluono's configuration is the two files of the configuration root,
`config.json` and `secrets.json`. It is everything a machine knows about the
person's sites, storages and repositories. The command line, the service and
the window write both files through `config/` alone. The configuration root
of each system is in [files.md](../design/general/files.md). Why every setup
follows from the two files is in
[architecture.md](../design/general/architecture.md), "The configuration
document is the one source of truth".

## The two files

`config.json` is the configuration document. It holds the sites, the
storages with the address of each one's kind, and the local folder of each
repository. It also holds the parent folder of the last clone, the
appearance, start at login, and the port the service moved to when the port
repositories name was held:

```json
{
  "gluono": "0.2.0",
  "sites": [{ "kind": "github", "host": "github.com", "account": "sample-account",
              "scopes": ["repo", "workflow"] }],
  "storages": [
    { "name": "r2-main",
      "address": { "kind": "s3", "provider": "r2",
                   "endpoint": "https://4f2a.r2.cloudflarestorage.com",
                   "bucket": "gluono-main", "region": "auto", "is_path_style": true } },
    { "name": "nas", "address": { "kind": "directory", "path": "/mnt/nas/gluono" } },
    { "name": "sftp-nas-local",
      "address": { "kind": "sftp", "host": "nas.local", "user": "backup", "port": 2222,
                   "path": "/volume1/gluono", "sign_in": "key",
                   "host_key": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA..." } },
    { "name": "drive-iris",
      "address": { "kind": "google_drive", "account": "iris@example.com",
                   "folder": "Gluono", "folder_id": "<folder-id>" } }
  ],
  "repositories": [
    { "host": "github.com", "name": "sample-account/atlas-assets", "folder": "/home/iris/atlas-assets" }
  ],
  "clone_parent": "/home/iris",
  "appearance": { "language": "system", "theme": "system" },
  "is_start_at_login": true,
  "service_port": 23247
}
```

`secrets.json` is the secrets file. It holds the machine key, each site's
token and each storage's key, keyed as `config.json` keys the site or the
storage:

```json
{
  "gluono": "0.2.0",
  "machine_key": "<64-hex-digits>",
  "sites": [{ "host": "github.com", "account": "sample-account", "token": "<token>",
              "refresh_token": "<refresh-token>", "expires_at": 1798000000 }],
  "storages": [
    { "kind": "s3", "name": "r2-main", "access_key_id": "<key-id>", "secret_access_key": "<secret>" },
    { "kind": "sftp_private_key", "name": "sftp-nas-local", "private_key": "<key file's text>",
      "passphrase": "<passphrase>" },
    { "kind": "google_drive", "name": "drive-iris", "refresh_token": "<refresh-token>" }
  ]
}
```

| Rule | Reason |
| --- | --- |
| A storage's `address` is its kind's. An S3 address keeps the `provider` and the `endpoint`, `region` and `is_path_style` composed from the provider's fields, as [storage.md](../design/storage/storage.md) says. | The S3 kind reads the composed fields alone, and the provider names the fields the window shows. |
| An SFTP address keeps the `host`, the `user`, the `port`, the `path` and the sign-in method `sign_in`, `password` or `key`. It also keeps the `host_key` the person accepted, as a line of `known_hosts` with no host and no comment. Its key is an `sftp_password`, or an `sftp_private_key` with its `passphrase` when the key has one. | A public key is no secret, and an issue report that draws on `config.json` shows which key the machine trusts. What signs in stays in the one file to protect ([storage.md](../design/storage/storage.md), "The SFTP kind"). |
| A Google Drive address keeps the `account` its sign-in named, the `folder`'s name and the `folder_id` every request names the folder by. Its key is a `google_drive` key, the sign-in's `refresh_token`. | The account and the folder are no secret, and the row shows them. The access token is held in a process's memory alone ([storage.md](../design/storage/storage.md), "The Google Drive kind"). |
| A site's `scopes` are the scopes its sign-in granted, and absent for a sign-in of Gluono 0.1.0 ([sites.md](../design/repository/sites.md), "Signing in"). A new sign-in replaces them. | They are no secret, and an issue report shows them. |
| A site's `refresh_token` and `expires_at` are present for a token that expires, and absent for one that does not. Their life is in [sites.md](../design/repository/sites.md). | A site stores what its sign-in returned. |
| `service_port` is absent while the service listens on the port repositories name. The service writes it, inside the lock `config.lock`, when it moves to a spare port ([lfs.md](../design/repository/lfs.md), "Starting and stopping"). | Another account of the machine can hold the port. A machine with one account has a `config.json` with no such field. |

## The rules of the format

From 0.2.0 on, a Gluono reads a file a later Gluono wrote, and every Gluono
reads every file an earlier one wrote. The rules below hold the two
directions together.

| Rule | Reason |
| --- | --- |
| Each file, and an export's payload, holds `gluono`: the version of the Gluono that last wrote it, `MAJOR.MINOR.PATCH`. It has no format number. `gluono` is read to tell a shape older than today's, and an issue report prints it. | A format number that never rose while fields were added made an older Gluono call a newer file invalid. The version that wrote a file answers both questions a number was meant for. |
| Every field is a row of "The field reference" with its meaning and the version it exists since. A field's meaning never changes. A change of meaning is a new field, and a new feature adds a field or a section. | A field read by two versions means one thing to both. |
| A field or a section this Gluono does not know is not read, and the next write keeps it with its value. This holds in every object Gluono writes. These are the top of each file, each site, each storage and its `address`, each repository and `appearance`, and each site's token and storage's key. The service's log names each such field once per start, by its path and never by its value. | An older Gluono that dropped what it does not know at a write loses what a newer one wrote. A field of `secrets.json` it does not know can hold a secret. |
| Every site, every storage's `address` and every storage's key names its `kind`, one value per shape: a key is `s3`, `sftp_password`, `sftp_private_key` or `google_drive`. Nothing is told apart by which fields are present. | Kinds with the same fields, as two cloud drives, are otherwise one shape. |
| An entry of a kind this Gluono does not know is kept whole and never used. An S3 address of a provider it does not know and an SFTP address of a sign-in it does not know are such entries too. A storage whose address or key is such an entry is listed by its name and its kind with **Needs a newer Gluono**, and has no button. Every use of it is refused with `storage_kind_unknown`, an LFS request with status 404 and words git-lfs prints ([lfs.md](../design/repository/lfs.md), "What the service checks"). A site of such a kind shows the same line and no repository, and git's setup renders nothing for it. Every other site, storage and repository works as if the entry were not there. | A newer machine's configuration copied or exported to an older Gluono keeps working for everything the older one knows. |
| `MachineConfig::storage_kind_unknown` and `Storage::unknown_kind` of `config/` tell such a storage, and the command line, the service and the export call them. | The window and the command line decide nothing alone ([architecture.md](../design/general/architecture.md)). |
| The window shows a `language` or a `theme` this Gluono does not know as `system`. A write keeps the value until the person chooses another. | A language a later Gluono adds is no reason to refuse the file. |
| A file that is no JSON, or whose known field holds a value of the wrong type, is refused with `config_file_invalid`, which names the file and the line. Gluono writes no such file. | The person corrects a file Gluono cannot read, and a write loses what it holds. |
| Existing fields keep their names and their places. A sample in this page and the order Gluono writes are the same. | A person who compares two files reads one shape. |

### Reorganizing a shape

A stored shape only grows, until the user asks for a reorganization.

| Rule | Reason |
| --- | --- |
| A reorganization of `config.json`, `secrets.json` or an export's payload comes only in a release that raises a version part. That part is the major version once it is 1 or more, and the minor version while the major version is 0. A patch release never reorganizes. | The major and minor part of `gluono` then tells every shape apart. |
| A file's shape is the major and minor part of its `gluono`. A file of Gluono 0.1.x is the one with `"version": 1` and no `gluono`. | 0.1.x wrote a format number and no version. |
| `gluono/core/src/config/older_shape.rs` holds every reading of a shape older than today's. `read_stored` takes a file's text, and `OlderShape::of` tells its shape from the parsed JSON. `OlderShape::read` brings the JSON of an older shape into today's shape and reads today's document from it. A reorganization adds one case of `OlderShape` there and nowhere else. | The reader, `gluono settings import` and the window's import reach every older shape through one function. |
| A release reads every shape since 0.1.0, until the user says otherwise. Each case has a test with a file the released program of its version wrote, under `gluono/core/tests/data/`. | A machine left on an old version for a long time still upgrades in one step. |

## Secrets

A secret is a key or a token: the machine key, a site's `token` and
`refresh_token`, a storage's `secret_access_key`, an SFTP `password`,
`private_key` and `passphrase`, and a Google Drive storage's
`refresh_token`. A field of `secrets.json` this Gluono does
not know counts as a secret.

| Rule | Reason |
| --- | --- |
| A secret is in `secrets.json` alone. | The state document the window reads, a log and an issue report all draw on `config.json`. One file is then the one to protect. |
| A secret is the type `Secret`, whose `Debug` prints `Secret(***)` and which has no `Display`. The fields a file keeps unread are `UnknownFields`, whose `Debug` prints their names alone. | A derived `Debug` of a document prints every field into a log line, a key among them. |
| A secret is never in a log line, a refusal's parameters or the state document. The service's log names a field it does not know by its path. | A log line is the first place a person pastes into an issue. |
| `secrets.json` is owner-only from its creation. On Linux and macOS it is created with mode 600. On Windows it is created empty. Before the first byte is written, `icacls` removes its inherited entries and its explicit entries for SYSTEM and Administrators, and grants the account full control. | A file restricted after its write is readable by others in between. |

## Writing

| Rule | Reason |
| --- | --- |
| A write replaces the whole file. The new text goes into a file beside it, is flushed to the disk and is renamed over the old file. | A crash then leaves the old file or the new one, never half of either. |
| Every change to the sites or the storages takes the lock `config.lock` of the configuration root, and reads both files again inside it. | Without it, a refresh in one process and a write in another lose a token or a storage ([sites.md](../design/repository/sites.md), "The lock"). |
| A write that adds a storage or imports writes `secrets.json` before `config.json`. | A crash between the two leaves a key with no storage, never a storage with no key. |
| When a file is missing, as on a new machine, Gluono writes it before going on. The new document is empty. The new secrets hold a machine key of 32 random bytes from the system, in hex. | git signs in to the service with the machine key. Another account of the machine cannot read `secrets.json`, so it cannot use the service. |

## Moving a machine's configuration

An export is one passphrase-encrypted text of the sites and the storages
with their tokens and keys, and an import adds them to another machine. The
payload follows the rules of this page, and an import skips an entry of a
kind this Gluono does not know and counts it. What an export holds, its
format and what an import does are in
[export.md](../design/general/export.md).

## Files of Gluono 0.1.x

Gluono 0.1.0 and 0.1.1 wrote `"version": 1` in place of `gluono`, and a
storage key with no `kind`. Every key they wrote is an S3 key: 0.1.x had the
S3 and the directory kinds, and a directory storage has no key.

```json
{
  "version": 1,
  "machine_key": "<64-hex-digits>",
  "sites": [],
  "storages": [{ "name": "r2-main", "access_key_id": "<key-id>", "secret_access_key": "<secret>" }]
}
```

The case `OlderShape::Gluono0_1` reads such a file, or an export of 0.1.x,
with `kind` `s3` on each key, and the first write gives today's shape.
`gluono` holds `0.1` until then. A file with `"version": 1` whose key has
another shape, which only unreleased builds wrote, is refused with
`config_file_invalid`. A Gluono 0.1.x reads `"version": 1` alone. It refuses a
file a later Gluono wrote as invalid, and an export of one as no export of
Gluono's.

## The field reference

Each table lists every field Gluono reads, with the version it exists
since. A field marked `[]` is a list of objects, and the rows after it name
their fields.

### `config.json`

| Field | Is | Since |
| --- | --- | --- |
| `gluono` | the version of the Gluono that last wrote the file | 0.2.0 |
| `sites[]` | the sites, in the order they were added; a site of a kind this Gluono does not know is written after the others | 0.1.0 |
| `sites[].kind` | the site's kind: `github` | 0.1.0 |
| `sites[].host` | the site's host, as `github.com` | 0.1.0 |
| `sites[].account` | the account's name on the host | 0.1.0 |
| `sites[].scopes` | the scopes the sign-in granted, absent for a sign-in of Gluono 0.1.0 | 0.1.1 |
| `sites[].is_used_by_git` | whether git uses the site's sign-in; absent means on, and only off is written | 0.1.1 |
| `storages[]` | the storages, in the order they were added | 0.1.0 |
| `storages[].name` | the name `.lfsconfig` addresses the storage by | 0.1.0 |
| `storages[].address` | the storage's kind and the address of that kind | 0.1.0 |
| `storages[].address.kind` | `s3` and `directory`; `sftp` and `google_drive` since 0.2.0 | 0.1.0 |
| `storages[].address.provider` | of `s3`: `r2`, `aws`, `b2`, `cos`, `oss`, `minio` or `s3` | 0.1.0 |
| `storages[].address.endpoint` | of `s3`: the service's address | 0.1.0 |
| `storages[].address.bucket` | of `s3`: the bucket | 0.1.0 |
| `storages[].address.region` | of `s3`: the region the requests are signed for | 0.1.0 |
| `storages[].address.is_path_style` | of `s3`: whether the bucket is addressed as `<endpoint>/<bucket>` | 0.1.0 |
| `storages[].address.path` | of `directory`: the directory, an absolute path; of `sftp`: the directory on the server | 0.1.0 |
| `storages[].address.host` | of `sftp`: the server's host name or address | 0.2.0 |
| `storages[].address.user` | of `sftp`: the account on the server | 0.2.0 |
| `storages[].address.port` | of `sftp`: the server's port | 0.2.0 |
| `storages[].address.sign_in` | of `sftp`: `password` or `key` | 0.2.0 |
| `storages[].address.host_key` | of `sftp`: the server's public key the person accepted | 0.2.0 |
| `storages[].address.account` | of `google_drive`: the e-mail address of the account the sign-in named | 0.2.0 |
| `storages[].address.folder` | of `google_drive`: the folder's name in My Drive when the storage was added | 0.2.0 |
| `storages[].address.folder_id` | of `google_drive`: the folder's id | 0.2.0 |
| `repositories[]` | the repositories with a local folder on this machine | 0.1.0 |
| `repositories[].host` | the host of the repository's site | 0.1.0 |
| `repositories[].name` | the repository, as `owner/name` | 0.1.0 |
| `repositories[].folder` | the local clone's folder, as it was given; another spelling of the same folder matches it | 0.1.0 |
| `clone_parent` | the parent folder of the last clone, absent before the first | 0.1.0 |
| `appearance.language` | `system`, `en` or `zh-CN` | 0.1.0 |
| `appearance.theme` | `system`, `light` or `dark` | 0.1.0 |
| `is_start_at_login` | whether the service starts when the person logs in | 0.1.0 |
| `service_port` | the port the service moved to, absent while it listens on the port repositories name | 0.1.0 |

### `secrets.json`

| Field | Is | Since |
| --- | --- | --- |
| `gluono` | the version of the Gluono that last wrote the file | 0.2.0 |
| `machine_key` | the key git signs in to the service with, 64 hex digits | 0.1.0 |
| `sites[]` | each site's token | 0.1.0 |
| `sites[].host` | the site's host, as in `config.json` | 0.1.0 |
| `sites[].account` | the site's account, as in `config.json` | 0.1.0 |
| `sites[].token` | the token the site's sign-in returned | 0.1.0 |
| `sites[].refresh_token` | the token that renews `token`, for a token that expires | 0.1.0 |
| `sites[].expires_at` | when `token` expires, in seconds since the Unix epoch | 0.1.0 |
| `storages[]` | each storage's key, keyed by the storage's name | 0.1.0 |
| `storages[].kind` | `s3`, `sftp_password`, `sftp_private_key` or `google_drive` | 0.2.0 |
| `storages[].name` | the storage's name, as in `config.json` | 0.1.0 |
| `storages[].access_key_id` | of `s3`: the key's id, as the provider's console names it | 0.1.0 |
| `storages[].secret_access_key` | of `s3`: the key's secret | 0.1.0 |
| `storages[].password` | of `sftp_password`: the account's password | 0.2.0 |
| `storages[].private_key` | of `sftp_private_key`: the key file's text | 0.2.0 |
| `storages[].passphrase` | of `sftp_private_key`: the key's passphrase, absent for a key without one | 0.2.0 |
| `storages[].refresh_token` | of `google_drive`: the refresh token of the storage's sign-in | 0.2.0 |

### An export's payload

A site, a storage, a token and a key of the payload have the fields of the
same entry in the two files.

| Field | Is | Since |
| --- | --- | --- |
| `format` | `gluono-export` | 0.1.0 |
| `gluono` | the version of the Gluono that wrote the export | 0.2.0 |
| `sites[]` | the sites of `config.json` | 0.1.0 |
| `storages[]` | the storages of `config.json` | 0.1.0 |
| `site_tokens[]` | the token of each site that has one, as `secrets.json` holds it | 0.1.0 |
| `storage_keys[]` | the key of each storage that has one, as `secrets.json` holds it | 0.1.0 |

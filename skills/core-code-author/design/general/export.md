# Export and import

An export is one text that moves a machine's sites and storages, with
their tokens, keys and passwords, to another machine. A passphrase the person types
encrypts it in age's format, and an import on the other machine adds what
that machine lacks. This page gives what an export holds, its format, the
passphrase's rule, what an import does, the two commands and the two
dialogs. The files an export is read from, and the rules its payload
follows with them, are in [misc/config.md](../../misc/config.md).

## What an export holds

`ConfigExport` of `config/config_export.rs` is the payload under the
encryption: JSON of the parts of `config.json` and `secrets.json` that move.

```json
{
  "format": "gluono-export",
  "gluono": "0.2.0",
  "sites": [{ "kind": "github", "host": "github.com", "account": "sample-account", "scopes": ["repo", "workflow"], "is_used_by_git": false }],
  "storages": [{ "name": "r2-main", "address": { "kind": "s3", "provider": "r2", "...": "..." } }],
  "site_tokens": [{ "host": "github.com", "account": "sample-account", "token": "<token>" }],
  "storage_keys": [{ "kind": "s3", "name": "r2-main", "access_key_id": "<key-id>", "secret_access_key": "<secret>" }]
}
```

| Rule | Reason |
| --- | --- |
| An export holds every site with its scopes, whether git uses its sign-in when that is off, token, refresh token and expiry, and every storage with its address and its key. An SFTP storage's address carries the host key the person accepted, and its key the password, or the private key's text and its passphrase. | A storage's name is the one thing every machine holds equal ([product.md](product.md)). A site's token signs git in on the new machine with no sign-in, and an SFTP storage connects there with no key file and no question about the host's key. |
| It holds no machine key, no local folder, no parent folder of a clone, no appearance, no start at login and no service port. | Each of these belongs to one machine. |
| It leaves out every site and storage of a kind this Gluono does not know, and `gluono settings export` and the dialog show how many. | Such an entry is kept for the later Gluono that wrote it ([misc/config.md](../../misc/config.md), "The rules of the format"). A text of it is one more place its key lies. |
| The payload names its format, `gluono-export`, and the version of the Gluono that wrote it in `gluono`, where an export of 0.1.x has `"version": 1` (iffi, 2026-12-26). A payload of another format, or one whose known field holds a value of the wrong type, is refused with `export_invalid`. A payload of a later Gluono opens, and an import reads what it knows of it. | Every Gluono reads every export since 0.1.0, through the reading of older shapes of `config/older_shape.rs`. |
| The passphrase and the decrypted payload are held in `Secret` or a type whose `Debug` prints a mask. Neither enters a log, a refusal's parameters or the state document. | The passphrase opens every key the export holds. |

An export holds a site's token in the shape its sign-in stored
([sites.md](../repository/sites.md), "The token's life"). A token that does not expire,
as GitHub's is, works on both machines until the site rejects
it. An expiring token of an earlier sign-in is refreshed by the first
machine that needs it, and the refresh ends the old pair. The other
machine's refresh is then refused. An imported token the site rejects
leaves the site `sign_in_expired` at its first use, by the rule of
[sites.md](../repository/sites.md), "A sign-in that ended", until `gluono repo site add` signs
in again.

## The format

An export is age's passphrase encryption in its ASCII armor
([age-encryption.org/v1](https://age-encryption.org/v1)): scrypt derives the
key from the passphrase, and ChaCha20-Poly1305 encrypts the payload. The
text begins `-----BEGIN AGE ENCRYPTED FILE-----`. The crate `age` writes and
reads it, and the lab checks it against the `age` program
(`packaging/lab/export_check.sh`).

| Rule | Reason |
| --- | --- |
| The scrypt work factor is the one age picks: about one second on the machine that exports. | It is the cost age sets for a passphrase a person types. |
| The `age` command opens an export with `age -d`, and an import opens a file `age -p -a` wrote when its contents are an export. | The person can read and write the text with no Gluono. |
| Space around the text and at the end of each line is dropped before it is read. | A text pasted from a mail or a terminal gains spaces and Windows line ends. |
| A passphrase that does not open the text is `export_passphrase_wrong`. An armor, a header or a payload that does not read is `export_damaged`. A text with no armor, or encrypted to a key, is `export_invalid`. | The person retypes a passphrase and copies a damaged text again. A damaged salt or wrapped key of the header reads as a wrong passphrase: age cannot tell the two apart. |

## The passphrase's rule

The person types the passphrase at each export, twice, and Gluono keeps it
nowhere and generates none. `passphrase_strength` in
`config/export_passphrase.rs` is the rule's one home, and every refusal of
a passphrase comes from it. The page's estimate in `gluono/frontend/app.js` is
pinned to it by the table of cases in that file's tests.

| Part | Rule |
| --- | --- |
| Length | at least 8 characters |
| Classes | a lowercase letter, an uppercase letter and a digit. A symbol is allowed and counts for the strength. |
| Shortfall | the first part missed, in the order length, lowercase, uppercase, digit, as one code: `passphrase_too_short`, `passphrase_lowercase_missing`, `passphrase_uppercase_missing`, `passphrase_digit_missing` |
| Estimate | the bits a guesser searches who knows which classes are present: the characters times `log2` of their pool, of 26 lowercase, 26 uppercase, 10 digits and 33 symbols |
| Grade | too short, too plain, then by the estimate: weak under 60 bits, fair from 60, good from 80, strong from 100 |

A class is ASCII: a letter of another script counts as a symbol.

## What an import does

`MachineConfig::import` writes an import inside the configuration lock,
after reading both files again. `ConfigImport` of `config/config_import.rs`
is its plan.

1. The export is opened with the passphrase. A refusal writes nothing.
1. A site whose host this machine lacks is added, and a storage whose name
   it lacks is added, each with its token or key. A site or a storage of a
   kind this Gluono does not know, or whose key is of such a kind, is
   skipped and counted.
1. A site or a storage the machine has is skipped and named. With
   `--replace`, it is replaced by the export's, with the export's token or
   key.
1. `secrets.json` is written, then `config.json`.
1. Gluono's git configuration file is rendered again from the sites, when
   `gluono init` wrote it ([git_setup.md](git_setup.md)).
1. Each storage written is checked as `storage add` checks one. A storage
   that fails the check stays imported, and its failure is printed.

| Rule | Reason |
| --- | --- |
| A site is matched by its host and a storage by its name. | A machine has one site per host ([sites.md](../repository/sites.md)), and `.lfsconfig` names a storage by its name. |
| An import adds and skips by default. | An import never drops a token or a key the machine has unless the person asks. |
| A storage that fails its check is imported. | The person can be offline, and the storage answers once the network does. |
| The secrets file is written before the document. | A crash between the two writes leaves a key without a storage, never a storage without its key ([storage.md](../storage/storage.md)). |

## The commands

| Command | Does |
| --- | --- |
| `gluono settings export [--output <file>]` | Asks the passphrase twice with no echo, and refuses it with the sentence of its shortfall. It prints the text on standard output, and one line per site and storage on standard error, then the number it left out, when it left one out. `--output` writes the text to a file only the account reads. |
| `gluono settings import [<file>] [--replace] [--yes]` | Reads the text from the file, or from standard input up to the armor's last line. It asks the passphrase once, prints what it adds, replaces and skips, and the number of entries of a kind it does not know, asks one `[y/N]` question, then imports. |

| Rule | Reason |
| --- | --- |
| The passphrase is read from standard input when standard input is no terminal: for `export` always, for `import` when the text is in a file. It is never an argument and never in the environment. | A test and a script drive both commands, and an argument shows in the process list. |
| A passphrase read from standard input is read once. | The second prompt catches a typing error the person cannot see. |
| An export of a machine with no site and no storage is refused with `export_empty`. | Such a text holds nothing to import. |

## In the window

**导出** and **导入** on **设置** ([window.md](../ui/window.md), "Export" and
"Import") ask the service's actions `export` and `import`
([state_document.md](../ui/state_document.md), "An action's own answer"). The
service does what the two commands do, with the press of the dialog's
button in place of the question.

| Rule | Reason |
| --- | --- |
| `export` refuses a passphrase by the same rule as the command, and the dialog enables its button only once the rule passes. | The service is the rule's one judge, and the dialog's estimate only shows it early. |
| `export` answers the text to the page and to nothing else. The page shows it for **复制**, and the service keeps it nowhere. | Whoever holds the text and its passphrase holds every token and key. |
| The dialog of `export` shows the number left out on a line under the counts, and the dialog of `import` shows the number of entries of a kind this Gluono does not know under the groups, each only when it is not 0. | The person learns at the export what the other machine does not receive, and at the import what this one cannot use. |
| `import` writes, rewrites Gluono's git configuration file and checks each storage as the command does, then starts the refresh of the sites and of the storages it wrote. | The rows show the imported sites and storages in the frame of the press. |

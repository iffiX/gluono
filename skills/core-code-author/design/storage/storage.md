# Storage

A storage is one configured place for LFS objects, and `gluono/core/src/backends/`
is the code that reads and writes it. Each storage kind implements the trait
`Backend` of `backends/backend.rs`, and the service, the trash and the
command line call that trait without knowing the kind. The kinds are `s3`,
`directory`, `sftp` and `google_drive`. The S3 kind takes several providers,
signs its requests with SigV4, and times out and retries by the rules here.
The SFTP kind speaks SFTP version 3 over an SSH connection that Gluono opens
itself, signed in with a password or a private key. The Google Drive kind
keeps its objects in a folder of the person's Drive, signed in to Google
with a one-time code.

The fields of a storage in `config.json` and its key in `secrets.json` are
in [misc/config.md](../../misc/config.md). Why the product has storages at all is in
[product.md](../general/product.md).

## The interface

`open_backend` in `backend.rs` is the one table from a storage's address to
its kind. It matches on the address's `kind` and returns a
`Box<dyn Backend>`.

| Operation | Does |
| --- | --- |
| `put` | Writes an object from an `ObjectBody`, a stream of chunks of a known total length. A reader sees the old object or the new one whole. |
| `get` | Returns an object, or a range of its bytes, as an `ObjectBody`. |
| `stat` | Returns an object's size and the moment it was stored. |
| `list` | Returns one page of at most 1,000 objects under a key prefix, and the position the next page starts at. |
| `delete` | Deletes an object. A missing object is a success. |
| `copy` | Writes a new object at a target key with a source's bytes. |
| `probe` | Checks that the storage is reachable with its key. `storage list` shows the result. |
| `signed_address` | Returns an address for one GET or PUT, valid for a lifetime, that anyone sends without the storage's key. The directory, SFTP and Google Drive kinds return `SigningUnsupported`. |

| Rule | Reason |
| --- | --- |
| An object's bytes move as a stream from end to end. No operation collects a body in memory. | A process then stays at a few MiB for an object of any size. The lab measured a peak of 15 MiB while it put and read back 5.5 GB. |
| An `ObjectBody` yields exactly its declared length. A source that ends early or runs over fails the stream. | A truncated upload fails before the storage keeps it, and the put leaves the old object. |
| A key is an `ObjectKey`: components joined by `/`, each one a portable name. A portable name is not `.` or `..`, ends in no `.` or space, and is no Windows device name such as `CON` or `nul.txt`. It contains no control character and none of `\ : < > " | ? *`. | The directory kind joins the components under its root, so no key names a path outside it. Windows strips a final `.` and refuses the other names, so a key names the same one file on every system. |
| Every failure is a `StorageRequestError`. A missing object is `ObjectMissing`, a range past the end is `RangeInvalid`, and a provider's error keeps its HTTP status and its S3 code. | The service returns 404 or 416 to git-lfs from the variant, and a person reads `AccessDenied` as the provider wrote it. |
| No operation moves or deletes an object on its own. | Only `lfs/trash.rs` deletes a stored object ([architecture.md](../general/architecture.md)). The backend is the tool it calls. |

## The kinds

| Kind | Stores an object as | Signed address |
| --- | --- | --- |
| `s3` | An object of a bucket at its key, every request signed with SigV4 by `s3_signature.rs`. | Yes |
| `directory` | A file under the root at the path its key names. | No. The service relays the bytes. |
| `sftp` | A file under a directory of an SFTP server at the path its key names. | No. The service relays the bytes. |
| `google_drive` | A file of a Drive folder at the path its key names, one Drive folder per component. | No. The service relays the bytes. |

| Rule | Reason |
| --- | --- |
| A directory write goes to a temporary file in the target's directory, is flushed to the disk, then renamed over the target. | A rename within one directory replaces a file in one step, and a crash leaves no half object. |
| A directory or SFTP write flushes its bytes to the disk after each 16 MiB as they arrive, and once more at its end. The SFTP kind does so on a server that offers `fsync@openssh.com`, and on any other server it sends no flush. | The flush at the end then covers 16 MiB at most, so a slow disk slows the write and not its answer. A relayed upload's answer waits for that flush, and git-lfs drops a request after 30 s with no byte. With the lab's writes capped at 20 MB/s, one flush of 1 GiB at the end ran past 30 s. The push then sent the object 9 times and failed. With a flush each 16 MiB, it sent the object once, in 53 s for 1 GiB and 210 s for 4 GiB. At 1 MB/s, a flush each 64 MiB ran past 30 s, and 16 MiB did not. |
| The directory kind never creates its root. A missing root fails every operation with `RootMissing`. | Writing under the mount point of a share that is not mounted fills the local disk. |
| A delete removes the file, then each folder above it that is left empty, up to the root and never the root. A write that fails removes the folders it made. | The check of `storage add` left `_gluono/check/` empty, and a move to the trash, a move out of it and the purge each left a folder of the layout empty. |
| A write or a copy creates its folder and its file again after any error of that step, up to 3 attempts. A list passes a folder removed during its walk. | A delete removes a folder the moment it is empty, and a write or a list of that folder can run in the same instant. Each system fails the step with an error of its own: Linux with `ENOENT` or `EEXIST`, macOS also with `EINVAL`, Windows also with `ERROR_ACCESS_DENIED`. |
| A directory list walks the tree in key order by component and leaves out the temporary files. A full page ends with its last key as the next position. | One directory of the tree is read at a time, and a bucket of any size never sits in memory. |
| The order of a list differs by provider and kind, and no code of Gluono assumes byte order. | AWS lists in byte order. MinIO and the directory kind list in directory-walk order, which the lab saw. |
| An S3 object over 5,000,000,000 bytes is written by a multipart upload, and copied by `UploadPartCopy`. Each part but the last is at least 64 MiB, and large enough for 10,000 parts to contain the object. | B2's 5 GB is the lowest single PUT limit of the providers. 10,000 is the most parts S3 takes. |
| A failed multipart transfer is aborted, and the error of the failed part is returned. | Parts of an unfinished upload stay in the bucket and are billed until an abort removes them. |
| Every request body that is an object is sent with `UNSIGNED-PAYLOAD` and a `Content-Length`, never in chunks. | Hashing a stream before sending it reads it twice. OSS refuses `Transfer-Encoding: chunked`. |
| A copy and a completed upload check the answer's body for an `<Error>` even after a status 200. | S3 starts those answers before the work is done, and an error then arrives in a 200. |
| The S3 kind follows no redirect. | A redirect means a wrong region or endpoint, and its S3 code, such as `PermanentRedirect`, tells the person which. |

## The SFTP kind

`backends/sftp.rs` holds the operations, `sftp_connection.rs` one
connection and `sftp_packet.rs` the packets of SFTP version 3.
`ssh_session.rs` opens the SSH connection with the crate `russh`, checks
the host's key, signs in, and opens the channel of the subsystem `sftp`.
`sftp_setup.rs` holds what `storage add` and the window's add share: the
key a sign-in stores and the host key an add accepts. The timeouts and
repeats of its requests are in "Requests, timeouts and retries".

An address is a host, a user, a port that defaults to 22, a path, the name
of the sign-in method and the host's public key. The password or the
private key is the storage's key in `secrets.json`
([misc/config.md](../../misc/config.md)).

| Rule | Reason |
| --- | --- |
| Gluono opens every connection with `russh`, in its own process. No `ssh` program runs. | The person names a password or a key file, and the same code runs on the three systems with nothing to install. |
| A storage signs in with one method: `password`, or `key`, a private key file the person names with its passphrase when it has one. | A server or a NAS takes one of the two. An agent, `~/.ssh/config`, its aliases and jump hosts are not read: a host and a user are typed as the server knows them. |
| `secrets.json` keeps the password, or the key file's text as it was read and its passphrase. The file is read once, at the add. | A storage keeps working when the file moves, and an export carries everything that signs in. |
| The key is decoded once, when the storage first connects, off the async threads. | A key with a passphrase costs a key derivation of seconds, too long for each connection. |
| The add accepts the host's key when `~/.ssh/known_hosts` holds it for the host and port, hashed entries among them. Otherwise it is refused with `ssh_host_key_unknown` and the key's type and SHA256 fingerprint, and the person trusts that fingerprint in a second step. | The person confirms the key once, as `ssh` asks once. A key their own `ssh` already trusts needs no question. |
| `config.json` keeps the accepted public key, and each later connection accepts that key alone. Gluono never writes `known_hosts` or any file of `~/.ssh`. | The service has no terminal to ask on, and the person's SSH files stay theirs. |
| A host that shows another key fails with `ssh_host_key_changed`, its type and fingerprint, on the storage's row. Trusting it is a deliberate step: the row's two-press button, or `gluono storage trust` with `--host-key` or a `[y/N]` question. | A changed key is a reinstalled server or another machine at the address, and only the person can tell which. |
| A failure to connect is one of the library's typed errors, mapped to a refusal code with its parameters. An error with no code of its own is `ssh_failed` with the library's message. | No text of a program is read. |
| A server that has no subsystem `sftp` fails with `ssh_sftp_missing`. | Some servers take SSH but serve no SFTP, and the person reads that, not a refused key. |
| A host or a user that starts with `-` or holds a space, `@` or `/` is refused with `storage_field_invalid`, and a user is required. | An address keeps one reading in `sftp://user@host:port/path`. |
| A write goes to a temporary file beside the target, named after it with `.gluono-partial` at its end, is flushed with `fsync@openssh.com` when the server offers it, and is renamed over the target with `posix-rename@openssh.com`. A list leaves these files out. | A reader sees the old object or the new one whole, as with the directory kind. |
| On a server without `posix-rename@openssh.com`, or one that refuses it, the write removes an existing target and then renames. Of two writes of one key at once, one can then fail, and the key keeps one whole object. | SFTP version 3 renames onto no existing file. Between the removal and the rename, a reader finds no object at the key, and never a part of one. The lab's OpenSSH server, set up to refuse the extension, passed every suite. |
| A copy runs on the server with `copy-data` when the server offers it, and reads and writes through the connection otherwise. | The lab copied 1 GiB in 0.3 s with `copy-data` and in 3.4 s through the connection. OpenSSH offers `copy-data` from 9.0. |
| The kind never creates its root, and a missing root fails every operation with `RootMissing`. A delete removes each folder above the file left empty, up to the root, and a write that fails removes the folders it made. | The rules of the directory kind, for the same reasons. |
| A temporary file whose connection dropped before its removal is removed through the storage's next connection. | A dropped connection takes the removal's request with it, and the lab saw the file stay. |
| A storage keeps up to 4 connections open. A connection serves 2 operations at once before the storage opens another, and a connection that ends is opened again. The reads or writes of one transfer keep 2 MiB sent and not answered. | Small requests share a connection, and transfers spread over a few. Against a server that kept its files in memory, the lab moved 1 GiB at 620 to 650 MiB/s up and 710 to 720 MiB/s down with a peak of 16 MiB, and 16 objects of 64 MiB at once at 800 to 840 MiB/s up and 1,130 to 1,190 MiB/s down. The system's `ssh` carried the same at 615 to 650 and 665 to 670 MiB/s. |
| A list walks the folders in key order by component, as the directory kind does, and reads up to 32 folders at once. | Each folder costs three requests, and reading them one by one costs one round trip each. |

The kind is the same on the three systems. Only where `known_hosts` is read
from differs: `~/.ssh/known_hosts` under `HOME` on Linux and macOS, and
under `USERPROFILE` on Windows, where OpenSSH keeps it. CI runs the suite of
the kind against an OpenSSH server on Linux, macOS and Windows, with a
password and with a key.

## The Google Drive kind

`backends/google_drive.rs` holds the operations and
`google_drive_api.rs` their requests to the Drive API v3.
`google_oauth.rs` is Google's sign-in: the device flow with its one-time
code, and the refresh of an access token. `google_drive_setup.rs` holds what
`storage add`, `storage sign-in` and the window's add share: the folder's
name, the default name, the account and the folder of a new storage. The
timeouts and repeats of its requests are in "Requests, timeouts and
retries".

An address is the account's e-mail address, the folder's name and the
folder's id. The refresh token of the storage's sign-in is its key in
`secrets.json` ([misc/config.md](../../misc/config.md)). The access token it
renews is held in the memory of a process alone.

| Rule | Reason |
| --- | --- |
| A storage signs in through Google's device flow with the scope `drive.file` and no other. The person enters a one-time code on Google's page, as for a site ([sites.md](../repository/sites.md), "Signing in"). | `drive.file` reaches the files Gluono made alone, is a scope Google grants an app without a review, and is one of the two Drive scopes the device flow takes. |
| Each Google Drive storage has its own sign-in, so two storages can be two accounts. | The key belongs to the storage, as every other kind's does. |
| The app's client id and client secret are compiled in from the build's environment, `GLUONO_GOOGLE_CLIENT_ID` and `GLUONO_GOOGLE_CLIENT_SECRET`, read in `constants.rs`. A build without them adds and opens no Google Drive storage, and refuses with `drive_client_missing`. | Google refuses a refresh without the client secret. The secret is in no file of the repository. |
| A process refreshes the access token at its first request and when the token ends within 5 minutes. A refresh writes nothing. A 401 refreshes once and repeats the request once. | Google returns no new refresh token, and an access token lasts an hour. |
| A refresh Google refuses with `invalid_grant` ends the sign-in. Every request of that storage in that process is refused with `drive_sign_in_expired`, and nothing tries the refresh again. The storage's row shows the code and **登录** in place of **清理** and **清空回收站**. `gluono storage sign-in` and the row's **登录** sign in again, and the new sign-in must name the storage's account, else `drive_account_mismatch`. | A refused refresh token is final. While Google's app for Gluono is in Testing, Google refuses it 7 days after the sign-in. The folder's files belong to that account, so another account finds none of them. |
| `storage add` finds the folder of the name given, `Gluono` by default, at the top of My Drive among the folders Gluono made, or makes one. Every request names the folder by its id. | Under `drive.file` Gluono sees the folders it made alone, so a second machine of the same account finds the first one's folder. A folder renamed in Drive keeps working. |
| A key is found by a walk of its components by name and parent. The ids of the folders found are kept for the life of the process, and a request that finds a kept folder gone reads the folders again once. | Drive names a file by its id, and a folder's name is no path. A lookup costs 0.14 s, and each kept folder saves one. |
| Drive holds two files of one name in one folder, which two writers at one moment make. A read takes the one made first, by `createdTime` then by id, and a list shows that one alone. A write keeps that one and deletes the others. Two folders of one name are read the same way, and a write moves the later folders' files into the first one and deletes each later folder once it is empty. | Two creates of one name at one moment both succeed. A read that takes one rule gives one object on every machine. A folder is deleted with everything under it, and Drive refuses a `drive.file` sign-in the delete of a folder of many files with `appNotAuthorizedToChild`, so it is deleted empty alone. |
| A write uploads the object's bytes in one request of a resumable session, the stream read once. An existing file at the key gets the new bytes and keeps its id. The answer names the `size` and the `sha256Checksum` Drive stored, and both must equal the bytes sent, else the write fails with `AnswerInvalid`. | The lab measured the checksum in the upload's answer equal to the local SHA-256 at once, so nothing is downloaded to check an object. An upload cut before its end leaves nothing at the key, or the old bytes. |
| The session's address is the upload's credential and goes into no error, log line or document. The request that sends the bytes has no token. | Anyone with the address can finish the upload for a week. An access token that ends during a long upload stops nothing. |
| A copy is Drive's `files.copy` into the target's folder, made first. A delete is a permanent delete, and a missing file is a success. | Drive's trash is no place for Gluono's objects: Gluono has a trash in the storage, and Drive's trash counts against the account's space. |
| A list walks the folders in key order by component, reading the children of up to 50 folders in one request and up to 4 requests at once. A page ends with its last key as the next position. | A folder costs one request, and an object's key has four folders above it. Drive's page tokens expire within hours. |
| A probe reads the storage's folder by its id. A folder gone or in Drive's trash fails with `drive_folder_missing`. | A folder the person deleted in Drive fails every write later. |
| 403 `storageQuotaExceeded` is refused with `drive_quota_exceeded`. | The person frees space or buys more, and a repeat gets the same answer. |

Two machines that write one new path at one moment can each make its folder
and its file. The rules above give one reading, and the next write removes
the extra file. Nothing stops the two writes themselves.

The kind is the same on the three systems. CI runs its tests against a fake
of the Drive API on each system. `gluono/core/tests/backends_google_drive.rs`
also holds a suite ignored in a plain run, which
`packaging/lab/storage_check.sh drive` runs against a real account, and
`packaging/lab/trash_check.sh drive` runs the trash's suite there.

## The providers

`s3_provider.rs` composes an S3 address from the fields a person types, as the
page's `PROVIDERS` table in `gluono/frontend/app.js` shows them. The configuration
keeps the composed `endpoint`, `region` and `is_path_style` with the
`provider`.

| Provider | Fields | Endpoint | Style | Signing region | Source |
| --- | --- | --- | --- | --- | --- |
| Cloudflare R2 (`r2`) | account ID, bucket | `https://<account-id>.r2.cloudflarestorage.com` | path | `auto` | [R2 S3 API](https://developers.cloudflare.com/r2/api/s3/api/) |
| Amazon S3 (`aws`) | region, bucket | `https://s3.<region>.amazonaws.com` | virtual-hosted | the region | [Virtual hosting](https://docs.aws.amazon.com/AmazonS3/latest/userguide/VirtualHosting.html) |
| Backblaze B2 (`b2`) | region, bucket | `https://s3.<region>.backblazeb2.com` | path | the region | [B2 S3 API](https://www.backblaze.com/apidocs/introduction-to-the-s3-compatible-api) |
| 腾讯云 COS (`cos`) | region, bucket | `https://cos.<region>.myqcloud.com` | virtual-hosted | the region | [COS with AWS SDKs](https://www.tencentcloud.com/document/product/436/32537) |
| 阿里云 OSS (`oss`) | region, bucket | `https://s3.oss-<region>.aliyuncs.com` | virtual-hosted | the region without `oss-` | [OSS with AWS SDKs](https://www.alibabacloud.com/help/en/oss/developer-reference/use-aws-sdks-to-access-oss) |
| MinIO (`minio`) | endpoint, bucket | as given | path | `us-east-1` | the lab |
| S3 (`s3`) | endpoint, region, bucket, path style | as given | as given | as given | none |

| Rule | Reason |
| --- | --- |
| R2 is signed for the region `auto`, and addressed by path. | R2's page names `auto`, and its local development examples address by path. A path keeps a bucket name with a dot valid under the endpoint's certificate. |
| COS and OSS are addressed by virtual host. | COS's own SDK page sets the virtual-hosted style, and OSS takes no other ([OSS compatibility](https://www.alibabacloud.com/help/en/oss/developer-reference/compatibility-with-amazon-s3)). |
| OSS takes its region as `cn-hangzhou` or `oss-cn-hangzhou`. `s3_provider.rs` strips the `oss-`, and signs and composes the endpoint with `cn-hangzhou`. | The OSS page names the endpoint `s3.oss-<region>.aliyuncs.com` and the region `cn-hangzhou`. The OSS console writes `oss-cn-hangzhou`. |
| A field a provider does not take is refused with `storage_field_invalid`, and a missing one with `storage_field_missing`. | An R2 account ID given to Amazon S3 is a mistake the person sees before the test runs. |

The R2 limits page gives R2's single PUT as 4.995 GiB and its parts as
10,000 ([R2 limits](https://developers.cloudflare.com/r2/platform/limits/)).
AWS gives parts of 5 MiB to 5 GiB
([multipart limits](https://docs.aws.amazon.com/AmazonS3/latest/userguide/qfacts.html)).
COS gives a single PUT of at most 5 GB. Whether B2 and COS accept
`UNSIGNED-PAYLOAD` is in neither provider's page. The lab tests MinIO
alone, and `packaging/lab/storage_check.sh env` tests a real provider.

The TLS library `reqwest` uses compiles C code for each target. The static
release program is built for musl in a container,
since a musl C compiler is part of that container.

## The object layout

`object_layout.rs` builds every key of the layout. The public download's
Worker, planned for 0.3.0, reads objects by the same keys. The layout is
the only contract between the two, and a change to it breaks every
repository published through the Worker.

```text
<prefix>/<oid 1-2>/<oid 3-4>/<oid>                  an object
_gluono/trash/<prefix>/<oid>                        an object in the trash
_gluono/check/<random number>                       the object storage add checks a storage with

<prefix> = <account>/<repository>                   a repository of GitHub
         | <host>/<group>/.../<project>             a project of any other site
```

| Rule | Reason |
| --- | --- |
| `_gluono/` is the one name Gluono reserves at the top of a storage. Everything Gluono keeps in a storage for itself lies under it, each kind of thing in a folder of its own: the trash in `trash/`, the check object in `check/`. | A person who opens the storage sees their repositories and one folder that is Gluono's. |
| Anything a later version keeps in a storage for itself is one more folder under `_gluono/`, never a key of its own at the top. The change that adds it adds its line to the layout above and its builder to `object_layout.rs`. | Everything Gluono manages in a storage, now or later, goes under that one folder. |
| An `Oid` is 64 lowercase hex digits, checked before any key is built. | An oid comes from git-lfs's request, and a checked oid contains no `/` or `..`. |
| A `RepositoryPrefix` is names of ASCII letters, digits, `-`, `_` and `.`, neither `.` nor `..`, each at most 100 characters. A prefix of two parts is GitHub's, and its first is never `_gluono`. One of three parts or more starts with the host of a site kind other than GitHub, `gitlab.com`, and the path after it has two to 21 parts. `RepositoryPrefix::parse` decides it. | The prefix comes from a site's path, and `_gluono` is the one name Gluono reserves at the top. `_trash` is an ordinary account. GitHub's prefixes stay as Gluono 0.1 wrote them, and the host keeps a GitLab project apart from a GitHub repository of the same path. |
| The state of the trash lives in the storage alone: which objects it holds, and since when, as each object's `stored_at`. No machine keeps a record of it. | Every Gluono that reaches the storage reads the same trash. |
| A directory storage removes the folders it empties, `_gluono/` and its folders among them, up to its root and never the root. | An S3 storage has no folders, so on every kind `_gluono/` exists while it holds something. |
| `oid_of_key` reads an oid back only from a key of exactly the layout's shape. `place_of_key` reads a key from its end: the oid, then its two folders, then the prefix, which must parse whole. | A clean lists a prefix and acts on the objects of the layout alone, never on a stray key. A prefix's depth is known only once the oid's three parts are taken off. |
| The layout only grows. An existing key never changes its meaning, and a new thing gets a new folder under `_gluono/`. No marker object names a layout. | A Gluono reads every key an earlier one wrote as that one meant it. |
| Gluono reads, counts, moves and deletes only the keys of the layout. A key outside it, as `other/y` of another program, is in no figure, no clean, no trash and no purge. A listing of the whole storage sees its name and nothing more. | Another program's files in the storage are not Gluono's to count or to delete. |
| A reorganization of the layout comes only when the user asks for it, in a release that raises a version part: the major version once it is 1 or more, the minor version while the major version is 0. That release includes the step that brings a storage of the older layout over, in `lfs/layout_upgrade.rs`. The reading of older configuration shapes is the same rule ([misc/config.md](../../misc/config.md), "Reorganizing a shape"). | A patch release then never meets a layout it does not know. |

## The moment an object was stored

The trash reads one moment of an object: the moment it was moved to the
trash starts the 30 days it waits there. It is one fact of the kind,
`stored_at`, and a clean reads no moment.

| Kind | `stored_at` is |
| --- | --- |
| `s3` | The object's `Last-Modified`, from a stat or from its entry in a list. |
| `directory` | The file's modification time. |
| `sftp` | The file's modification time, in whole seconds. |
| `google_drive` | The file's `modifiedTime`, which an upload, an overwrite and a copy set to the moment they end. |

| Rule | Reason |
| --- | --- |
| A copy writes a new object, so its `stored_at` is the moment of the copy. | Moving to the trash is a copy to `_gluono/trash/...` and a delete. The trash entry's `stored_at` is then the moment it entered the trash. |
| No metadata and no file beside an object records a moment. | A list returns `stored_at` with every entry, so a sweep of the trash reads one list and no object. Both kinds write it with every object. |
| A restore copies an object back and resets its `stored_at`. | An object that enters the trash again then waits its whole 30 days. |

## Requests, timeouts and retries

| What | Value |
| --- | --- |
| Connecting to the storage | 10 s |
| Waiting for the next bytes of an answer or a transfer | 60 s |
| A request whose bodies are small, from start to end | 60 s |
| A request that sends or receives an object's bytes, from start to end | no limit |
| Attempts of a request whose body is small | 3, after 0.5 s and then 1 s |
| Attempts of a request that sends an object's bytes | 1 |
| Opening an SFTP connection, from its TCP connection through the sign-in to the server's version | 30 s |
| An SFTP reply, from its request | 60 s |
| An SFTP flush, close of a written file, or copy on the server | no limit |
| A dead SSH connection, noticed by the keepalives of the session | 60 s, four keepalives 15 s apart |
| Attempts of an SFTP request that sends no object's bytes, a copy among them | 3, each on a connection that has not failed, after 0.5 s and then 1 s |
| A Google Drive upload, from start to end, with no wait for the next bytes of its answer | 60 s, and 1 s more for each 64 KiB |
| Attempts of a Google Drive request that sends no object's bytes | 3, after 0.5 s and then 1 s, and one more after a 401 and a refresh. After a rate limit, 7, after 1 s doubling to 32 s, each with up to 1 s more at random |

| Rule | Reason |
| --- | --- |
| A small request is repeated after a failed connection, a timeout, a status 5xx or a 429. A Google Drive request is also repeated after a 403 of the reason `userRateLimitExceeded` or `rateLimitExceeded`, and waits after it and after a 429 as the row above says. Any other status is returned at once. | These are the failures a second attempt can pass. Any other 403 repeats the same refusal. Google's rate limits count a minute: the lab's take-back of 1,000 objects met `rateLimitExceeded`, which 0.5 s and 1 s of pause do not pass. |
| A request that streams an object is sent once. | Its source is a stream read once. git-lfs repeats the whole transfer, and the service returns an error for a failed relay. |
| A stalled transfer fails after 60 s without new bytes, and a slow one runs to its end. | A 6 GiB object on a slow line takes hours, and only a stall is a fault. |
| A Google Drive upload waits for no next bytes of its answer, and ends after 60 s and 1 s for each 64 KiB of the object. | Google answers once the last byte is in, so the wait for an answer's next bytes covers the whole upload. The lab's push of four objects of 50 MiB at once, about 0.3 MiB/s each, failed each one after 60 s. The limit stops an upload that stalls. |
| Each repeat signs the request again. | A signature includes its moment, and S3 rejects one 15 minutes old. |
| An SFTP request is repeated after a dropped or timed-out connection alone. A status of the server, such as `SSH_FX_PERMISSION_DENIED`, a refused sign-in, a host key that is unknown or changed, and a host that is unknown or unreachable are returned at once. | A new connection passes a dropped one, and a second attempt gets the same refusal. |
| An SFTP flush, the close of a written file and a copy on the server wait with no limit. | A copy's time grows with the object's size, and so does a flush's on a server without `fsync@openssh.com` in the middle of a write. A flush of 2 GiB on the lab's disk of 33 MB/s ran past 60 s. |

## Signed addresses

`signed_address` signs only the `host` header and the query, with
`UNSIGNED-PAYLOAD`, so `curl` or git-lfs sends the request with headers of
its own. The caller passes the lifetime.

| Rule | Reason |
| --- | --- |
| A lifetime is from 1 s to 7 days, and any other is `LifetimeInvalid`. | SigV4 takes at most 604,800 s, and R2's presigned page names the same range ([R2 presigned URLs](https://developers.cloudflare.com/r2/api/s3/presigned-urls/)). |
| The lifetime of the addresses the service gives git-lfs is set by the service. | git-lfs asks for a new batch after an expired address returns 403, and the lab saw it fail after 9 to 33 such batches. The service picks a lifetime that outlasts its largest batch. |
| A signed address contains the key's id and a signature, never the secret. | git-lfs prints a refused address whole. |

## Adding and forgetting

| Rule | Reason |
| --- | --- |
| A storage's name is lowercase letters, digits and hyphens, at most 63, neither starting nor ending with a hyphen. | The name is part of every `.lfsconfig` address of the storage, a path component of a URL. |
| `storage add` reads an S3 storage's secret key from standard input, or from a prompt with no echo on a terminal. No flag takes it. | A flag is saved in the shell's history and shown in the process list of the machine. |
| `storage add --kind google_drive` prints the one-time code and the address, as `gluono repo site add` does, then waits for the person. The folder is found or made after the question, and the default name is `drive-` and the account's part before its `@`. | A machine with no browser signs in from any other device. The folder appears in the person's Drive only once they said yes. |
| `storage add` puts, stats, gets and deletes `_gluono/check/` and a random number of 16 hex digits, and writes the storage only when all four passed. Two checks of one storage at once then use two objects. | A storage that cannot do all four fails the first push of every repository on it. |
| The check lists `_gluono/check/` before its put. After its put, stat, get and delete passed, it deletes each listed check object stored a day or more before the check's object. Both moments are the storage's `stored_at`. A failed list or delete of these fails no add. | A check killed between its put and its delete leaves its object, and nothing else deletes it. A younger object is another machine's check in flight, and the machine's clock can differ from the storage's. |
| `storage add` writes `secrets.json`, then `config.json`. `forget` writes them in the other order. | A crash between the two writes then leaves a key without a storage, which nothing reads, and never a storage without its key. |
| `storage add` and `storage forget` take the configuration lock and read both files again inside it before they write ([misc/config.md](../../misc/config.md), "Writing"). | Two processes that add a storage at once, or a token refresh beside an add, then lose nothing. |
| `storage forget` removes the storage and its key from this machine and changes nothing in the storage. It is refused while the `.lfsconfig` of a repository's local folder names the storage. | A forgotten storage's objects stay for every other machine. A repository on this machine fails its next push without the storage. |

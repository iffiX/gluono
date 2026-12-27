# LFS service

The LFS service is the part of `gluono serve` that git-lfs sends its
requests to. It serves git-lfs's Batch API for every storage of the machine.
It relays the transfers of a storage that signs no address, and checks an
object after its upload. `gluono/core/src/lfs/batch.rs` builds a batch's answer,
`lfs/relay.rs` relays a transfer, and `gluono/core/src/service/` holds the server,
its routes, its configuration and its log.

The protocol is the one git-lfs's documents at the tag `v3.8.1` define. The
Batch API is in `docs/api/batch.md`, the basic transfers in
`docs/api/basic-transfers.md`, and the credentials in
`docs/api/authentication.md`. E1 to E4 and E9 are the experiments of the work
file `tmp-docs/0.1.0.md`, run on git-lfs 3.0.2 and 3.8.1. The storages behind
the service are in [storage.md](../storage/storage.md).

## The routes

The base of every LFS route is the address a repository's `.lfsconfig` names,
`http://127.0.0.1:23245/s/<storage>/<prefix>`. An account whose
service moved to another port has Gluono's git file rewrite that address to
its own port ([git_setup.md](../general/git_setup.md)), and git-lfs sends every request
there.

| Method and path | Does |
| --- | --- |
| `POST <base>/objects/batch` | Returns the actions or the error of each object of a batch request. |
| `PUT <base>/objects/<oid>?size=<size>` | Writes an upload the service relays into the storage. |
| `GET <base>/objects/<oid>` | Reads an object the service relays, whole or one range. |
| `POST <base>/objects/verify` | Checks the size of an object after its upload. |
| `GET /api/version` | Returns `{"name": "gluono", "version": "<version>"}`. |

| Rule | Reason |
| --- | --- |
| git-lfs adds `/objects/batch` to the address of `.lfsconfig`, and the batch's actions name the other routes. | The Batch API document builds the batch address that way, and an action's `href` is any address. |
| An action's `href` names the port the service listens on. | git-lfs uses an `href` as it is, and the rewrite of the named address reaches no address of a batch's answer. A push through a moved service was seen to send each transfer to the service's own port. |
| A path of no route returns 404 with no body. | git-lfs sends `POST <base>/locks/verify` before a push. After a 404 it writes `locksverify = false` into the repository's `.git/config` and pushes (E1). |
| `/api/version` and the page's files are the routes without the machine key ([state_document.md](../ui/state_document.md), "Routes"). | `gluono settings show` and the window tell Gluono's service from another program on the port by it. |
| `service/server.rs` merges the routes of each file of `service/` into one router. | A route of the page is then one more file beside `lfs_routes.rs`. |
| The address in a repository's `.lfsconfig` never changes: the port 23245, the path's shape `/s/<storage>/<prefix>` and the storage's name in it. A later Gluono serves every address an earlier one wrote, and a new route is a new path beside these. | The address is committed in every configured repository's history, and a clone of an old commit names it as it was. |

### Telling the prefix from the route

A prefix has two parts or more, and its parts can be any plain name, as
`objects`, `info`, `lfs`, `locks` or `s`. `LFS_ROUTE`, `/s/{*path}`, takes
every path under `/s/`, and `lfs_route` of `service/lfs_routes.rs` reads it
from its end:

1. The first part is the storage's name.
1. The last two parts are the route: `objects/batch` and `objects/verify`
   for a `POST`, `objects/<oid>` for a `PUT` or a `GET`. Every part between
   the storage and those two is the prefix.
1. A `POST` whose last part is `verify` after a prefix of two parts, as
   `<storage>/<account>/<repository>/verify`, is the verify of an earlier
   Gluono, and answers as `objects/verify` does.
1. Any other path, and a prefix of fewer than two parts, is no route: 404
   with no body.

| Rule | Reason |
| --- | --- |
| Each part is percent-decoded alone. A decoded `/` is `prefix_invalid`. | A path is split at its literal `/`, and a decoded one moves a part. |
| The verify of a batch's answer is `<base>/objects/verify`. | git-lfs adds nothing to a verify's `href`, and a route that ends in two fixed parts tells it from a prefix part named `verify`. Earlier Gluonos wrote `<base>/verify` into no file, but a push in flight across an update holds one. |
| `locks/verify` and every other path of git-lfs's locks API, at any depth, is no route. | `locks` is no `objects`, so the last two parts name no route, and git-lfs pushes after the 404 as before. |

## Who can call

| Rule | Reason |
| --- | --- |
| The service listens on `127.0.0.1` alone. | A program on another machine reaches no port of it. |
| Every route but `/api/version` and the page's files takes Basic authentication with the machine key as its password. Its user name is not checked. | git's credential helper returns `gluono` and the machine key for the service's address ([git_setup.md](../general/git_setup.md)). Another account of the machine cannot read `secrets.json`. |
| A request with no `Authorization` returns 401 with `WWW-Authenticate` and `LFS-Authenticate`, both `Basic realm="Gluono"`. | git-lfs then asks git's credential helpers and sends the request again with the key (E2). |
| A request with any other key returns 403. | E2: git-lfs 3.0.2 repeats a request refused with 401 with no end, 1,255 times in 60 s. Both versions stop at the first 403. |
| The password and the machine key are each hashed with SHA-256, and every byte of the two hashes is compared. | The time of a refusal then depends on neither value. |
| A request whose `Host` is other than `127.0.0.1:<port>` or `localhost:<port>`, with the port the service listens on, returns 403 on every route. | A web page that points a domain name at `127.0.0.1` sends that name as its `Host`. |
| Another account's key returns 403, as any other key. | Each account's `secrets.json` holds a machine key of its own. |
| When the account's port is held at the service's start, the service moves to a spare port, and git follows the rewrite. The holder of the held port receives nothing from this account's git. | Another account of the machine can bind a port. A test holds the named port with a listener that is no Gluono, pushes through the moved service, and the listener gets no connection. |
| While an account's service is stopped, a program that binds the account's port receives what this account's git sends to it, the machine key included. Gluono does not defend against it. | git-lfs sends the key to whatever program returns 401 at the address, and nothing tells git who listens there. A service runs while its account is logged in. |

## What a batch returns

A batch stats each object in the storage, 16 at once, and returns one
answer per object in the request's order. A download then moves the objects
missing at their keys back from the trash, also 16 at once.

| Object | S3 kind | Directory, SFTP and Google Drive kinds |
| --- | --- | --- |
| download, stored | a signed GET | a GET of the service |
| download, missing, in the trash | moved back to its key ([cleaning.md](../storage/cleaning.md), "Taking back"), then a signed GET | moved back to its key, then a GET of the service |
| download, missing, not in the trash | the object's error 404, `object_missing` | the object's error 404, `object_missing` |
| upload, stored with the request's size | no action | no action |
| upload, missing, up to 5,000,000,000 bytes | a signed PUT and a verify | a PUT of the service and a verify |
| upload, missing, over 5,000,000,000 bytes | a PUT of the service and a verify | a PUT of the service and a verify |
| an oid of another shape | the object's error 422, `oid_invalid` | the object's error 422, `oid_invalid` |

| Rule | Reason |
| --- | --- |
| Every action whose address is the service's has the batch request's `Authorization` in its `header`. | E2: without it git-lfs sends the transfer with no key, gets 401 and repeats with no end, 278,776 times in three minutes on 3.0.2. |
| Every action has `expires_in`, and every object with actions has `authenticated` set. | git-lfs then asks git for no credential of the storage's host. A signed address is valid without one. |
| An upload of an object with no action is one the storage holds with the same size. One of another size gets an upload. | The Batch API document has the server omit `actions` for an object it has, and git-lfs then skips it. |
| An upload over one signed PUT is relayed, and the S3 kind writes it in parts ([storage.md](../storage/storage.md)). | A signed address covers one request, and a multipart upload is several. |
| Every upload has a `verify`, which stats the object and compares its size. | A signed PUT leaves the service no other moment to see the object. |
| A stat that fails for another reason than a missing object fails the whole batch. | A storage that cannot be reached for one object cannot be reached for the next. |
| A batch request that offers no `basic` transfer is refused with `transfer_unsupported`, and a hash other than `sha256` with `hash_algo_unsupported`. | The service has the basic adapter alone, and an oid is a SHA-256. |

## The lifetime of an action

An action of a batch answer is valid 3,600 seconds, a signed address among
them. A signed address is a credential for its lifetime, and git-lfs prints
one it saw refused.

| Rule | Reason |
| --- | --- |
| One hour outlasts the transfers of a batch. | git-lfs sends at most 100 objects in a batch and runs 8 transfers at once. In the lab, a push of 300 objects of 1 MB took three batches. Over two runs on each version, its last signed PUT started 11.5 to 27.9 s after the first batch answer. |
| An expired address costs a new batch. | git-lfs asks for a new batch after a 403, and the lab saw it give up after 9 to 33 such batches ([storage.md](../storage/storage.md)). |
| git-lfs drops a request after 30 s with no byte in either direction, its default `lfs.activitytimeout`, and sends it again. Gluono's git file gives the service's address 300 s, and a signed address keeps 30 s ([git_setup.md](../general/git_setup.md), "The rendered file"). | A relayed upload ends at the storage after its last byte left git-lfs, and its answer waits for the storage's. A directory or SFTP storage flushes after each 16 MiB, so its answer waits for one flush of 16 MiB at most ([storage.md](../storage/storage.md), "The kinds"). A push of four objects of 50 MiB to Google Drive, about 0.3 MiB/s each, had one upload dropped and sent again, 262 MB for 210 MB. A download batch of 100 objects waiting on Google's rate limit was dropped at 30 s and asked again. Both ran at 30 s and ended right. With 300 s, a PUT, a batch and a GET whose answer waited 45 s each ended with one request. |

## What the service checks

| Check | Refusal |
| --- | --- |
| The storage's name is a storage name ([storage.md](../storage/storage.md), "Adding and forgetting"). | `storage_name_invalid`, 422 or 400 |
| The storage is configured on this machine. | `storage_unknown`, 404 |
| The prefix is a prefix of [storage.md](../storage/storage.md), "The object layout": two plain names, the first no `_gluono`, or a host of a site kind other than GitHub, then two to 21 plain names. | `prefix_invalid`, 422 or 400 |
| An oid is 64 lowercase hex digits. | `oid_invalid`, 422 or 400 |
| A relayed upload's body is the size its address names, and a `Content-Length` equals it. | `upload_length_mismatch`, 400 |
| A relayed upload's SHA-256 is its oid. | `upload_hash_mismatch`, 400 |
| A verified object has the size of the request. | `object_size_mismatch`, 400 |

| Rule | Reason |
| --- | --- |
| A relayed upload streams to the storage. Its length and its SHA-256 are checked chunk by chunk, and a failed check fails the stream before its last bytes reach the storage. The PUT then returns the refusal with 400. | The directory and SFTP kinds then remove their temporary file, and the S3 kind and the Google Drive kind send an incomplete body the storage drops. The storage keeps nothing of a failed upload. |
| Before a refusal is returned, the rest of a body no route read is read and dropped. The bounds are 64 MiB and 10 s. A longer or slower body is cut with its connection after the refusal. When the request has the header `Expect: 100-continue` and no route started to read its body, nothing of the body is read. `service/server.rs` does it for every route. | A connection closed with bytes unread ends in a reset, and a client still sending can lose the refusal. The client reqwest lost 99 to 100 of 100 refusals of 3 MB uploads, and 10% of 50 KB ones on a loaded machine. The server sends `100 Continue` at the first read of a body. Reading and dropping 64 MiB took 50 ms on loopback, as long as an accepted upload of that size. The 10 s let a client send 64 MiB at 6.4 MiB/s. |
| The SHA-256 is updated on the request's task, one chunk at a time. | A chunk is at most a few hundred KiB. The SHA-256 of 256 KiB took 0.13 ms on the development machine. |
| An upload of size 0 needs the oid of no bytes. | A body of no bytes reaches no check of the stream. |
| A relayed download takes a `Range` of one span, `bytes=<start>-` or `bytes=<start>-<last>`, and returns 206 with its `Content-Range`. A range past the end returns 416. Any other `Range` gets the whole object. | git-lfs resumes an interrupted download with `bytes=<start>-`. |

## The errors a person reads

git-lfs prints a batch error's `message` as the service wrote it (E1). The
message is the wording of a refusal code in the command line's catalog
`gluono/core/data/words/en.json`, in English whatever the window's language. A
refusal of the storage
behind the request is written to the log with its cause, and the message
names the storage alone.

| Refusal | Status |
| --- | --- |
| `storage_unknown`, and `object_missing` of a relayed GET or a verify | 404 |
| `storage_name_invalid`, `prefix_invalid`, `oid_invalid`, `batch_invalid`, `transfer_unsupported`, `hash_algo_unsupported` of a batch or a relayed GET | 422 |
| `storage_name_invalid`, `prefix_invalid`, `oid_invalid`, `batch_invalid`, `upload_length_mismatch`, `upload_hash_mismatch`, `object_size_mismatch` of a relayed PUT or a verify | 400 |
| `storage_unreachable`, `storage_refused`, `storage_answer_invalid`, `drive_sign_in_expired`, `drive_quota_exceeded`, `drive_folder_missing` | 502 |
| `storage_key_missing`, `drive_client_missing`, `service_config_unreadable` | 500 |
| `machine_key_missing` | 401 |
| `machine_key_wrong`, `host_refused` | 403 |

| Rule | Reason |
| --- | --- |
| A message contains no key, no signed address and no path of this machine. | git-lfs prints it in a terminal, and a person pastes it into an issue. |
| A refusal of a relayed PUT or a verify is 400 where a batch's is 422. `status_of` in `service/lfs_routes.rs` decides every status. | git-lfs 3.0.2 and 3.8.1 count an upload or a verify refused with 422 as done (`tq/transfer_queue.go`, `handleTransferResult`). They print a hint about Content-Type headers, and `git push` exits 0 with no object stored. With 400 the push fails, and git-lfs prints the message. |
| An upload refused with 400 is sent 9 times in all. An object of 1 GiB refused for its SHA-256 is then read 9 times. | git-lfs retries a refused upload eight times, over 36 s in the lab, for every status but 422 and a 3xx. The statuses 400, 403, 404, 409, 410, 413, 500, 501 and 507 measured the same on both versions. A 3xx is sent once, and git-lfs prints `Invalid status for PUT` in place of the message. |
| A batch and a relayed GET keep 422. | A batch refused with 422 fails the push and prints the message on both versions. A relayed GET refused with 422 fails the clone's checkout and prints the message, as with 400. |
| A storage that cannot be reached or that refuses returns 502. | git-lfs reads a 5xx answer as fatal and ends the whole transfer (`lfshttp/errors.go`). A second object of the batch fails the same way. |

A push to a repository whose `.lfsconfig` names a storage this machine lacks
prints, in English:

```text
batch response: This machine has no storage named no-such. gluono storage list shows the storages.
error: failed to push some refs to 'file:///srv/git/r-unknown.git'
```

## Starting and stopping

`gluono serve` runs the service in the foreground. Each log line is also
written to its standard error.

| Rule | Reason |
| --- | --- |
| SIGINT and SIGTERM stop it. On Windows, Ctrl+C, the console's closing and the request to quit on its pipe, which an install and `gluono deinit` send, stop it too ([packaging.md](../general/packaging.md), "A running Gluono at an upgrade and a removal"). It takes no new connection, lets running requests end for 30 s, cuts the rest, and exits 0. | A service stopped at logout or by `systemctl` ends its transfers or reports them cut. |
| The service first takes the lock `service.lock` of the state root ([files.md](../general/files.md)) and holds it for its life. A lock another process holds is tried every 100 ms for 2 s, then refused with `service_running`, which the log gets, and `serve` exits 1. | One service runs for each account ([product.md](../general/product.md)). The system releases the lock when the process ends, however it ends. A check of the lock by the window, `gluono init`, `gluono deinit` or `gluono settings show` holds it for an instant. |
| The service binds the port `config.json` records as `service_port`, else the port repositories name, 23245. | A machine with one account then listens where the repositories point, as before. |
| When that bind fails because the address is in use, the service binds the first free port of `SERVICE_SPARE_PORTS`, 23247 to 23254. It records the port in `config.json`, writes Gluono's git file again with the rewrite of the named address, then accepts a request. | The decision uses the bind alone, and the service sends no request to the held port. The list is below 32768, where Linux starts the ports of outgoing connections (the work file's P1). On Windows a port of a range the system reserved fails with an access error, and counts as held. |
| A recorded port is kept when 23245 is free again. It moves again only when it is held itself at a start. | git's rewrite and the credential helper then name one port for the account's whole life. |
| When every port of the list is held, the service does not start and prints `service_port_taken` with the ports it tried. | The person stops one of those programs. |
| Before each request, the service compares the modification time and the size of `config.json` and `secrets.json` with those of its last read. When either changed, it reads both files again and opens each storage's backend again. | A storage that `gluono storage add` writes is served at the next request. Two file stats per request cost microseconds. |
| A file that cannot be read gives every authenticated request `service_config_unreadable`, and the log gets the cause. | The machine key is in `secrets.json`, so no request can be checked without it. |
| An empty machine key in `secrets.json` is a file that cannot be read. | With an empty key, an empty password matches it. |
| Under `--dev`, the port repositories name is 23246, or the port `GLUONO_DEV_SERVICE_PORT` names, `0` for one the system picks. `GLUONO_DEV_SERVICE_SPARE_PORTS` replaces the list, its ports separated by commas. | A test of the built program listens on a port the system picks ([tests.md](../general/tests.md)), and a test runs two roots on one machine with no fixed port. |

A clone on a machine whose service is stopped prints, from git-lfs 3.8.1:

```text
Cloning into '/tmp/stopped'...
Downloading file1.bin (1.0 MB)
Error downloading object: file1.bin (26499ae): Smudge error: Error downloading file1.bin (26499aeff673367fad5837a835ceb48a0439c442cc62a34055120af02009b4bd): batch response: Post "http://127.0.0.1:23245/s/lab-nas/lab/r-lab-nas/objects/batch": dial tcp 127.0.0.1:23245: connect: connection refused
...
fatal: file1.bin: smudge filter lfs failed
warning: Clone succeeded, but checkout failed.
```

`git clone` exits 128, because `filter.lfs.required` is `true` (E1). The
working tree has the files git checked out before the first large file, and
none after it. A machine with no service of Gluono's, a site's CI job among
them, fails the same way, and `GIT_LFS_SKIP_SMUDGE=1` checks out pointers.

## The purge

The service runs the purge of each storage's trash at its start and every 24
hours ([cleaning.md](../storage/cleaning.md)). The purge and its deletes are in
`lfs/trash.rs`, and `service/trash_purge.rs` calls it.

| Rule | Reason |
| --- | --- |
| Each pass reads the configuration at its start and purges its storages one after another. | A storage added while the service runs is purged on the next pass. |
| A storage whose purge fails gets its failure in the log, and the next storage is purged. | One storage that cannot be reached stops no other storage's purge. |
| The next pass starts 24 hours after the end of the last one. The clock and the interval are parameters. | A test runs two passes at two moments with no wait. |
| The stop cuts a running purge at once. | A purge lists the trash again on each pass, so an object a cut purge did not reach is deleted on the next pass. |

## The log

The log is `service.log` in the state root ([files.md](../general/files.md)). Each line
starts with the UTC moment, as `20261223T120005Z`, and is one of these:

| Line | Written |
| --- | --- |
| `start 127.0.0.1:<port> gluono <version>` | when the service starts serving |
| `<method> <path> <status> in <bytes> out <bytes> <ms> ms` | when a request's answer ends |
| `port 127.0.0.1:<port> is taken, moved to 127.0.0.1:<port>` | when the service moves to a spare port |
| `failure <code>: <cause>` and `failure <cause>` | when a storage, a file or the server fails |
| `failure refused: <code>` | when the service does not start: `service_running`, `service_port_taken` |
| `take back <storage> <prefix> <oid>`, the oid cut to its first 8 digits | when a download, the purge or an emptying moves an object back out of the trash |
| `purge <storage> deleted <count> kept <count>`, with `failed <count>: <cause>` after a failed delete | when a storage's purge ends |
| `purge <storage> failure <cause>` and `purge failure <cause>` | when a storage's purge, or the read of the configuration, fails |
| `configure <repository> <step> start` | when a step of a configure starts, `<repository>` as `owner/name` |
| `configure <repository> <step> end`, with `settings <count>` after `remove_settings`, `files <count>` after `convert`, and `objects <count> bytes <count>` after `upload` and `push` | when a step of a configure ends |
| `stopping`, `stop` | at the stop signal, and when the service ends |

| Rule | Reason |
| --- | --- |
| The path of a request line has each oid cut to its first 8 digits, and no query. | A line stays short, and an upload's query is no part of it. |
| A line has no key, no `Authorization` and no signed address. A test searches the log for each. | A signed address is a credential for an hour, and a log is what a person pastes into an issue. |
| At 5 MB the file is renamed `service.log.1`, replacing the old one, and a new file starts. | Two files bound the log to 10 MB. |
| One task writes the file and the standard error, and every request sends its line to it through a channel. No logging crate is used. | The log has one line shape and one file. The dependency table has no row for logging ([min_support.md](../general/min_support.md)). |

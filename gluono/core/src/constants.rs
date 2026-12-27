//! Every constant of the crate `gluono`.

use std::net::Ipv4Addr;
use std::time::Duration;

// --- product ---

/// Gluono's version.
pub const GLUONO_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The command's name.
pub const GLUONO_COMMAND: &str = "gluono";

// --- time ---

/// The seconds of a day of UTC.
pub const TIME_DAY_SECONDS: u64 = 86_400;

// --- service ---

/// The address the service listens on.
pub const SERVICE_HOST: Ipv4Addr = Ipv4Addr::LOCALHOST;

/// The port every committed `.lfsconfig` names. An account's service
/// listens on it, or on the port its `config.json` records.
pub const SERVICE_PORT: u16 = 23245;

/// The port a repository configured under `--dev` names. An installed
/// service listens on `SERVICE_PORT`.
pub const SERVICE_DEV_PORT: u16 = 23246;

/// The ports a service takes in order when its own port is held, the first
/// free one. They are below 32768, where Linux starts the ports of outgoing
/// connections.
pub const SERVICE_SPARE_PORTS: [u16; 8] = [23247, 23248, 23249, 23250, 23251, 23252, 23253, 23254];

/// The lock a running service holds in the state root. One service runs
/// for each account.
pub const SERVICE_LOCK_FILE_NAME: &str = "service.lock";

/// The record of the running service's process id in the state root,
/// written by the holder of the lock.
pub const SERVICE_PROCESS_FILE_NAME: &str = "service.pid";

/// How long `gluono deinit` waits for the service it asked to quit: the
/// service's own grace for running requests, and 5 s to exit.
pub const SERVICE_QUIT_WAIT: Duration = Duration::from_secs(35);

/// The pause between two checks of whether an asked service has ended.
pub const SERVICE_QUIT_STEP: Duration = Duration::from_millis(100);

/// How long a starting service tries to take its lock. A check of the lock
/// holds it for an instant.
pub const SERVICE_LOCK_WAIT: Duration = Duration::from_secs(2);

/// The pause between two attempts to take the service's lock.
pub const SERVICE_LOCK_STEP: Duration = Duration::from_millis(100);

/// How long `status` waits for a connection to the service.
pub const SERVICE_PROBE_TIMEOUT: Duration = Duration::from_secs(1);

/// The unauthenticated route that returns the program's name and version.
pub const SERVICE_VERSION_PATH: &str = "/api/version";

/// How long a stopping service lets running requests end before it exits.
pub const SERVICE_STOP_GRACE: Duration = Duration::from_secs(30);

/// The bytes the service reads and drops of a body no route read before it
/// answers. A longer body is cut with its connection.
pub const SERVICE_UNREAD_BODY_MAX: u64 = 64 * 1024 * 1024;

/// How long the service reads a body no route read before it answers.
pub const SERVICE_UNREAD_BODY_TIMEOUT: Duration = Duration::from_secs(10);

/// The time between two purges of each storage's trash the service runs.
pub const SERVICE_PURGE_INTERVAL: Duration = Duration::from_secs(24 * 3600);

/// The realm of the service's Basic authentication.
pub const SERVICE_REALM: &str = "Gluono";

/// The service's log in the state root.
pub const SERVICE_LOG_FILE_NAME: &str = "service.log";

/// The previous log, kept beside the current one after a rotation.
pub const SERVICE_LOG_OLD_FILE_NAME: &str = "service.log.1";

/// The size at which the log is rotated.
pub const SERVICE_LOG_SIZE_MAX: u64 = 5 * 1024 * 1024;

/// The subcommand that runs the service.
pub const SERVICE_SUBCOMMAND: &str = "serve";

/// The template of the systemd user unit on Linux.
pub const SERVICE_SYSTEMD_TEMPLATE: &str = include_str!("../data/services/gluono.service");

/// The template of the LaunchAgent on macOS.
pub const SERVICE_LAUNCHD_TEMPLATE: &str = include_str!("../data/services/gluono.plist");

/// The systemd user unit's name, and its file's name.
pub const SERVICE_SYSTEMD_UNIT_NAME: &str = "gluono.service";

/// The directory of systemd user units inside the XDG configuration
/// directory.
pub const SERVICE_SYSTEMD_UNIT_DIR: [&str; 2] = ["systemd", "user"];

/// The folder beside the systemd user unit where `systemctl --user enable`
/// links it, from the unit's `WantedBy=default.target`.
pub const SERVICE_SYSTEMD_WANTS_DIR: &str = "default.target.wants";

/// The LaunchAgent's label.
pub const SERVICE_LAUNCHD_LABEL: &str = "com.gluono.service";

/// The LaunchAgent's file name in `~/Library/LaunchAgents`.
pub const SERVICE_LAUNCHD_FILE_NAME: &str = "com.gluono.service.plist";

/// The program that runs the service on Windows, beside `gluono.exe`: the
/// same program linked for the Windows subsystem, which opens no console.
/// The pair is named as `python.exe` and `pythonw.exe` are.
pub const SERVICE_WINDOWLESS_PROGRAM_NAME: &str = "gluonow";

/// The registry key whose values Windows starts at the account's log on.
pub const SERVICE_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// The registry key where Windows keeps whether each value of
/// `SERVICE_RUN_KEY` starts at log on.
pub const SERVICE_STARTUP_APPROVED_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// The name of the service's value under `SERVICE_RUN_KEY` and
/// `SERVICE_STARTUP_APPROVED_KEY`.
pub const SERVICE_RUN_VALUE_NAME: &str = "Gluono";

/// The data under `SERVICE_STARTUP_APPROVED_KEY` that turns a value's start
/// at log on on, as Windows' Settings and Task Manager write it.
pub const SERVICE_STARTUP_ENABLED_DATA: &str = "020000000000000000000000";

/// The data under `SERVICE_STARTUP_APPROVED_KEY` that turns a value's start
/// at log on off, as Windows' Settings and Task Manager write it.
pub const SERVICE_STARTUP_DISABLED_DATA: &str = "030000000000000000000000";

/// The service manager of Linux, as a refusal names it.
pub const SERVICE_MANAGER_SYSTEMD: &str = "systemd";

/// The service manager of macOS, as a refusal names it.
pub const SERVICE_MANAGER_LAUNCHD: &str = "launchd";

// --- window ---

/// The window program, beside `gluono`.
pub const WINDOW_PROGRAM_NAME: &str = "gluono_gui";

/// The window program's argument that runs it against the `--dev` root.
pub const WINDOW_DEV_ARGUMENT: &str = "--dev";

/// The characters of an oid a log line keeps.
pub const SERVICE_LOG_OID_LENGTH: usize = 8;

// --- sites ---

/// The client id of the OAuth application Gluono signs in to GitHub with.
/// It is no secret.
pub const GITHUB_CLIENT_ID: &str = "Ov23liKdwbP389jYqFb4"; // gitleaks:allow

/// The GitHub kind's name on the command line and in `config.json`.
pub const GITHUB_KIND_NAME: &str = "github";

/// The GitHub kind's name the window shows.
pub const GITHUB_LABEL: &str = "GitHub";

/// GitHub's host.
pub const GITHUB_HOST: &str = "github.com";

/// The base address of GitHub's API.
pub const GITHUB_API_ADDRESS: &str = "https://api.github.com";

/// The base address of GitHub's web pages and of its OAuth endpoints.
pub const GITHUB_WEB_ADDRESS: &str = "https://github.com";

/// The OAuth scopes Gluono asks for, space-separated. `repo` clones and
/// pushes a private repository. `workflow` pushes a commit that adds or
/// changes a file under `.github/workflows/`.
pub const GITHUB_SCOPE: &str = "repo workflow";

/// The OAuth scope a push of a workflow file needs.
pub const GITHUB_WORKFLOW_SCOPE: &str = "workflow";

/// The part of GitHub's push refusal before the workflow file's path, in
/// backticks.
pub const GITHUB_WORKFLOW_REFUSAL_START: &str = "to create or update workflow `";

/// The part of GitHub's push refusal after the workflow file's path.
pub const GITHUB_WORKFLOW_REFUSAL_END: &str = "` without `workflow` scope";

/// The user name of a request to GitHub's LFS with a token as the password.
pub const GITHUB_LFS_USER: &str = "x-access-token";

/// The headers of GitHub's requests left and of its limit's reset.
pub const GITHUB_RATE_LIMIT_HEADERS: (&str, &str) = ("x-ratelimit-remaining", "x-ratelimit-reset");

/// The REST API version every request names.
pub const GITHUB_API_VERSION: &str = "2022-11-28";

/// The repositories asked for in one page of `GET /user/repos`.
pub const GITHUB_REPOSITORIES_PER_PAGE: u32 = 100;

/// The ref whose tree a repository's LFS state is read from: the default
/// branch.
pub const GITHUB_TREE_REF: &str = "HEAD";

/// The application id of the OAuth application Gluono signs in to GitLab
/// with. It is no secret.
pub const GITLAB_CLIENT_ID: &str =
    "7baa91ade5e7c41e59b9881e0d81fcf105eb08e81803c561496f1772ff80b861"; // gitleaks:allow

/// The GitLab kind's name on the command line and in `config.json`.
pub const GITLAB_KIND_NAME: &str = "gitlab";

/// The GitLab kind's name the window shows.
pub const GITLAB_LABEL: &str = "GitLab";

/// GitLab's host.
pub const GITLAB_HOST: &str = "gitlab.com";

/// The base address of GitLab's REST API and of its GraphQL API.
pub const GITLAB_API_ADDRESS: &str = "https://gitlab.com/api";

/// The base address of GitLab's web pages and of its OAuth endpoints.
pub const GITLAB_WEB_ADDRESS: &str = "https://gitlab.com";

/// The OAuth scopes Gluono asks GitLab for, space-separated. `api` turns a
/// project's LFS off. `read_repository` and `write_repository` clone and
/// push.
pub const GITLAB_SCOPE: &str = "api read_user read_repository write_repository";

/// The user name of git and of GitLab's LFS with a token as the password.
pub const GITLAB_GIT_USER: &str = "oauth2";

/// The headers of GitLab's requests left and of its limit's reset.
pub const GITLAB_RATE_LIMIT_HEADERS: (&str, &str) = ("ratelimit-remaining", "ratelimit-reset");

/// The projects asked for in one page of `GET /projects`.
pub const GITLAB_PROJECTS_PER_PAGE: u32 = 100;

/// The least access level of a project the listing names: Developer, who
/// pushes.
pub const GITLAB_PROJECT_ACCESS_MIN: u32 = 30;

/// The blobs of one page of a project's tree in GraphQL.
pub const GITLAB_TREE_PAGE_SIZE: u32 = 100;

/// The pages of a project's tree read at most. A longer tree is read as
/// cut short.
pub const GITLAB_TREE_PAGES_MAX: usize = 20;

/// The requests left in GitLab's minute below which the next request waits
/// for the minute's reset.
pub const GITLAB_RATE_RESERVE: u64 = 10;

/// The longest wait for GitLab's minute to reset.
pub const GITLAB_RATE_WAIT_MAX: Duration = Duration::from_secs(60);

/// The API requests one process sends GitLab in a minute at most, under
/// the 100 GitLab allows an account.
pub const GITLAB_REQUESTS_PER_MINUTE: usize = 90;

/// The seconds of GitLab's rate window.
pub const GITLAB_RATE_WINDOW_SECONDS: u64 = 60;

/// GitLab's GraphQL query of the head commit of each default branch of a
/// page of projects.
pub const GITLAB_HEADS_QUERY: &str = "query($ids: [ID!], $first: Int) { projects(ids: $ids, \
     first: $first) { nodes { id repository { tree { lastCommit { sha } } } } } }";

/// GitLab's GraphQL query of a page of the blobs of a project's default
/// branch, every folder's.
pub const GITLAB_TREE_QUERY: &str = "query($path: ID!, $after: String, $first: Int) { \
     project(fullPath: $path) { repository { tree(recursive: true) { blobs(first: $first, \
     after: $after) { pageInfo { endCursor hasNextPage } nodes { path sha mode lfsOid } } } } } }";

/// The global id GitLab's GraphQL API names a project by, before the
/// project's number.
pub const GITLAB_PROJECT_GID_PREFIX: &str = "gid://gitlab/Project/";

/// The site's page where a person revokes an OAuth application's access,
/// under GitLab's web address.
pub const GITLAB_APPLICATIONS_PATH: &str = "/-/user_settings/applications";

/// The grant type of a device sign-in's token request.
pub const SITES_DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// The path after a repository's path of its LFS Batch API on a site's
/// web address.
pub const SITES_LFS_BATCH_PATH: &str = ".git/info/lfs/objects/batch";

/// The mode of a tree entry that is a symbolic link. git reads no
/// `.gitattributes` through a link.
pub const SITES_LINK_MODE: &str = "120000";

/// How long before its end a token is refreshed.
pub const SITES_TOKEN_REFRESH_MARGIN: Duration = Duration::from_secs(30 * 60);

/// How much longer the device sign-in waits between two polls after a
/// `slow_down` answer that names no interval.
pub const SITES_SLOW_DOWN_STEP: Duration = Duration::from_secs(5);

/// How long a request to a site runs before it fails.
pub const SITES_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The repositories whose LFS state is read from a site at once.
pub const SITES_REQUEST_CONCURRENCY: usize = 8;

/// The objects asked of a site's LFS in one request.
pub const SITES_LFS_OBJECTS_PER_REQUEST: usize = 100;

/// The file of the answers of the sites' LFS about local clones, inside the
/// cache root.
pub const SITES_LFS_CACHE_FILE_NAME: &str = "site_lfs.json";

/// The smallest size of a pointer file: its version line, its oid line and
/// a size line of one digit.
pub const SITES_POINTER_SIZE_MIN: u64 = 126;

/// The largest size of a pointer file: a size line of 20 digits.
pub const SITES_POINTER_SIZE_MAX: u64 = 145;

/// The most `.gitattributes` files of one repository read from a site. A
/// repository with more has the LFS state unknown.
pub const SITES_ATTRIBUTE_FILES_MAX: usize = 20;

/// The directory of the site cache inside the cache root.
pub const SITES_CACHE_DIR_NAME: &str = "sites";

/// The age from which a cached list's age is counted in hours. A younger
/// list's age is counted in minutes.
pub const SITES_CACHE_AGE_IN_HOURS_FROM: Duration = Duration::from_secs(2 * 3600);

/// The age from which a cached list's age is counted in days.
pub const SITES_CACHE_AGE_IN_DAYS_FROM: Duration = Duration::from_secs(48 * 3600);

/// How many times the folder of a clone that did not finish is removed
/// before the failure is returned. A program git started can still write
/// into it after git stopped.
pub const SITES_CLONE_REMOVE_ATTEMPTS: u32 = 20;

/// The pause between two removals of the folder of a clone that did not
/// finish.
pub const SITES_CLONE_REMOVE_PAUSE: Duration = Duration::from_millis(100);

// --- lfs ---

/// The file that names a repository's LFS server.
pub const LFS_CONFIG_FILE_NAME: &str = ".lfsconfig";

/// The file that holds a repository's tracked patterns.
pub const LFS_ATTRIBUTES_FILE_NAME: &str = ".gitattributes";

/// The path under the service's address where a storage's LFS routes start.
pub const LFS_STORAGE_PATH_PREFIX: &str = "/s/";

/// The size a pointer file stays under, in bytes.
pub const LFS_POINTER_SIZE_MAX: u64 = 1024;

/// The start of the first line of a pointer file. The spec's version
/// follows it.
pub const LFS_POINTER_VERSION_PREFIX: &str = "version https://git-lfs.github.com/spec/v";

/// The first line of a pointer file of git-lfs's first releases.
pub const LFS_POINTER_VERSION_HAWSER: &str = "version https://hawser.github.com/spec/v1";

/// The start of a pointer file's oid line.
pub const LFS_POINTER_OID_PREFIX: &str = "oid sha256:";

/// The start of a pointer file's size line.
pub const LFS_POINTER_SIZE_PREFIX: &str = "size ";

/// The media type of git-lfs's batch requests and answers.
pub const LFS_MEDIA_TYPE: &str = "application/vnd.git-lfs+json";

/// The transfer adapter the service offers.
pub const LFS_TRANSFER_BASIC: &str = "basic";

/// The hash algorithm that names LFS objects.
pub const LFS_HASH_ALGO: &str = "sha256";

/// How long an action of a batch answer is valid, a signed address among
/// them. It outlasts the transfers of the largest batch.
pub const LFS_ACTION_LIFETIME: Duration = Duration::from_secs(3600);

/// The objects of a batch the storage is asked about at once.
pub const LFS_BATCH_STAT_CONCURRENCY: usize = 16;

/// The largest batch request body, in bytes.
pub const LFS_BATCH_BODY_MAX: usize = 2 * 1024 * 1024;

/// The route of every LFS request: `/s/<storage>/<prefix>/objects/...`.
/// The handlers read the storage, the prefix and the target from the path.
pub const LFS_ROUTE: &str = "/s/{*path}";

/// The part of an LFS route's path before its last part.
pub const LFS_OBJECTS_NAME: &str = "objects";

/// The last part of a batch request's path.
pub const LFS_BATCH_NAME: &str = "batch";

/// The last part of the path of the check after an upload.
pub const LFS_VERIFY_NAME: &str = "verify";

/// The attributes of a `.gitattributes` line that tracks a pattern, as
/// `git lfs track` writes them.
pub const LFS_TRACKED_ATTRIBUTES: &str = "filter=lfs diff=lfs merge=lfs -text";

/// The size a file of the working tree the suggestion lists exceeds, in
/// bytes: 10 MB in the page's units of 1024.
pub const LFS_SUGGESTION_SIZE_MIN: u64 = 10 * 1024 * 1024;

/// The keys of git's configuration that give git-lfs an LFS address before
/// `.lfsconfig`, as a regular expression of `git config --get-regexp`.
pub const LFS_ADDRESS_SETTINGS_PATTERN: &str =
    r"^(lfs\.(url|pushurl)|remote\..*\.(lfsurl|lfspushurl))$";

/// The objects one `git lfs push --object-id` uploads at most.
pub const LFS_PUSH_OBJECTS_PER_RUN: usize = 100;

/// The folder of a clone's git directory where git-lfs keeps its objects.
pub const LFS_LOCAL_OBJECTS_DIR: &str = "lfs/objects";

/// The scope git names a clone's own configuration with.
pub const LFS_LOCAL_SCOPE: &str = "local";

/// The words of a commit message's default that name site LFS.
pub const LFS_SITE_LFS_WORDS: &str = "site LFS";

/// The start of the temporary index file the conversion commit is built in,
/// inside the repository's git directory. The process id ends its name.
pub const LFS_CONVERT_INDEX_FILE_NAME: &str = "gluono-convert-index-";

/// The record a configure run keeps in the repository's git directory from
/// before its first write to the end of its first commit.
pub const LFS_RUN_RECORD_FILE_NAME: &str = "gluono-configure.json";

/// The git directory of a clone Gluono made, inside its folder.
pub const LFS_CLONE_GIT_DIR_NAME: &str = ".git";

/// The record a clone keeps in its git directory from before the download
/// of its LFS files to the end of that download.
pub const LFS_DOWNLOAD_RECORD_FILE_NAME: &str = "gluono-download";

/// The folder of a clone's git directory where git-lfs writes each object
/// it downloads before moving it into the LFS store.
pub const LFS_INCOMPLETE_DIR: &str = "lfs/incomplete";

/// The length of an object's oid, the SHA-256 of its bytes in hex.
pub const LFS_OID_LENGTH: usize = 64;

/// The file a configure run locks in the repository's git directory while
/// it runs. A run the system stopped holds no lock.
pub const LFS_RUN_LOCK_FILE_NAME: &str = "gluono-configure.lock";

/// How long a configure waits for the lock of another run. It then runs
/// with no record and removes nothing another run left.
pub const LFS_RUN_LOCK_WAIT: Duration = Duration::from_secs(2);

/// The pause between two tries of a configure run's lock.
pub const LFS_RUN_LOCK_STEP: Duration = Duration::from_millis(50);

/// git's lock of a clone's index, as `git rev-parse --git-path` takes it.
/// A configure removes it with the leftover of a stopped run alone.
pub const LFS_INDEX_LOCK_NAME: &str = "index.lock";

/// The middle of the name of the file a configure writes beside another
/// and renames over it: `<name>.gluono-<process id>.tmp`.
pub const LFS_TEMPORARY_FILE_INFIX: &str = ".gluono-";

/// The end of the name of the file a configure writes beside another.
pub const LFS_TEMPORARY_FILE_SUFFIX: &str = ".tmp";

/// The start of the temporary attributes file that numbers the tracked
/// patterns for `repo lfs show`, inside the git directory. The process id ends
/// its name.
pub const LFS_PATTERN_ATTRIBUTES_FILE_NAME: &str = "gluono-patterns-";

/// The attribute the temporary attributes file sets to a pattern's number.
pub const LFS_PATTERN_ATTRIBUTE: &str = "gluono-pattern";

/// The attributes file of a clone's git directory, as `git rev-parse
/// --git-path` takes it.
pub const LFS_INFO_ATTRIBUTES_NAME: &str = "info/attributes";

/// The name a pattern of `.git/info/attributes` is shown with.
pub const LFS_INFO_ATTRIBUTES_LABEL: &str = ".git/info/attributes";

/// The pathspec of every `.gitattributes` under a folder, its own included.
pub const LFS_ATTRIBUTES_PATHSPEC: &str = ":(glob)**/.gitattributes";

/// The author's and committer's name of a configure's commits when git has no
/// identity the person configured.
pub const LFS_COMMIT_NAME: &str = "Gluono";

/// The author's and committer's email of a configure's commits when git has
/// no identity the person configured. `.invalid` is a top-level name that
/// never resolves.
pub const LFS_COMMIT_EMAIL: &str = "gluono@noreply.invalid";

// --- cleaning ---

/// The days an object stays in the trash before it is deleted for good.
/// Another machine that still uses it takes it back in that time.
pub const TRASH_DAYS: u64 = 30;

/// How many times a move deletes its source before it fails. Windows refuses
/// to delete a file while another move of the same object still copies it.
pub const TRASH_MOVE_DELETE_ATTEMPTS: u32 = 4;

/// The pause before a move deletes its source again.
pub const TRASH_MOVE_DELETE_PAUSE: Duration = Duration::from_millis(100);

// --- config ---

/// The configuration document's file name.
pub const CONFIG_FILE_NAME: &str = "config.json";

/// The secrets file's name.
pub const SECRETS_FILE_NAME: &str = "secrets.json";

/// The field that names the version of the Gluono that last wrote
/// `config.json`, `secrets.json` or an export's payload.
pub const CONFIG_GLUONO_FIELD: &str = "gluono";

/// The field that names an entry's kind: a site's, a storage address's or a
/// storage key's.
pub const CONFIG_KIND_FIELD: &str = "kind";

/// The field that numbered the shape of a file or an export of Gluono 0.1.x,
/// always 1.
pub const CONFIG_GLUONO_0_1_VERSION_FIELD: &str = "version";

/// The `kind` of an S3-kind storage's address.
pub const STORAGE_KIND_S3: &str = "s3";

/// The `kind` of a directory storage's address.
pub const STORAGE_KIND_DIRECTORY: &str = "directory";

/// The `kind` of an SFTP storage's address.
pub const STORAGE_KIND_SFTP: &str = "sftp";

/// The `kind` of a Google Drive storage's address.
pub const STORAGE_KIND_GOOGLE_DRIVE: &str = "google_drive";

/// The `kind` of an S3-kind storage's key in `secrets.json`.
pub const STORAGE_KEY_KIND_S3: &str = "s3";

/// The `kind` of a Google Drive storage's refresh token in `secrets.json`.
pub const STORAGE_KEY_KIND_GOOGLE_DRIVE: &str = "google_drive";

/// The `kind` of an SFTP storage's password in `secrets.json`.
pub const STORAGE_KEY_KIND_SFTP_PASSWORD: &str = "sftp_password";

/// The `kind` of an SFTP storage's private key in `secrets.json`.
pub const STORAGE_KEY_KIND_SFTP_PRIVATE_KEY: &str = "sftp_private_key";

/// The number of random bytes in the machine key.
pub const CONFIG_MACHINE_KEY_BYTES: usize = 32;

/// The file a process locks to change `config.json` or `secrets.json`.
pub const CONFIG_LOCK_FILE_NAME: &str = "config.lock";

// --- export ---

/// The format name of an export's payload, under the encryption.
pub const EXPORT_FORMAT_NAME: &str = "gluono-export";

/// The first line of age's armor, the first line of every export.
pub const EXPORT_ARMOR_BEGIN: &str = "-----BEGIN AGE ENCRYPTED FILE-----";

/// The last line of age's armor.
pub const EXPORT_ARMOR_END: &str = "-----END AGE ENCRYPTED FILE-----";

/// The fewest characters of an export's passphrase.
pub const EXPORT_PASSPHRASE_LENGTH_MIN: usize = 8;

/// The characters a lowercase letter adds to a guesser's pool.
pub const EXPORT_PASSPHRASE_POOL_LOWERCASE: u32 = 26;

/// The characters an uppercase letter adds to a guesser's pool.
pub const EXPORT_PASSPHRASE_POOL_UPPERCASE: u32 = 26;

/// The characters a digit adds to a guesser's pool.
pub const EXPORT_PASSPHRASE_POOL_DIGIT: u32 = 10;

/// The characters a symbol adds to a guesser's pool: the printable ASCII
/// characters the other three classes leave.
pub const EXPORT_PASSPHRASE_POOL_SYMBOL: u32 = 33;

/// The estimated bits from which an accepted passphrase is fair.
pub const EXPORT_PASSPHRASE_FAIR_BITS: u32 = 60;

/// The estimated bits from which an accepted passphrase is good.
pub const EXPORT_PASSPHRASE_GOOD_BITS: u32 = 80;

/// The estimated bits from which an accepted passphrase is strong.
pub const EXPORT_PASSPHRASE_STRONG_BITS: u32 = 100;

// --- platforms ---

/// The directory name of each root on Linux.
pub const PLATFORM_LINUX_DIR_NAME: &str = "gluono";

/// The directory name of each root on macOS and Windows.
pub const PLATFORM_TITLE_DIR_NAME: &str = "Gluono";

/// The state root's directory name inside a shared directory: Windows'
/// `%LOCALAPPDATA%\Gluono` and `gluono_dev_root/`.
pub const PLATFORM_STATE_DIR_NAME: &str = "state";

/// The cache root's directory name inside a shared directory: Windows'
/// `%LOCALAPPDATA%\Gluono` and `gluono_dev_root/`.
pub const PLATFORM_CACHE_DIR_NAME: &str = "cache";

/// The mode of a file only its owner reads and writes, on Linux and macOS.
pub const PLATFORM_OWNER_ONLY_MODE: u32 = 0o600;

/// The file that holds this process's user ids on Linux.
pub const PLATFORM_LINUX_PROCESS_STATUS: &str = "/proc/self/status";

/// The kernel's process directory on Linux, with each process's open files
/// and the TCP table `net/tcp`.
pub const PLATFORM_LINUX_PROC_ROOT: &str = "/proc";

/// The start of the pipe a Gluono program on Windows reads a request to
/// quit from. The program's process id ends the name.
pub const PLATFORM_QUIT_PIPE_PREFIX: &str = r"\\.\pipe\gluono_quit_";

/// The message of a request to quit.
pub const PLATFORM_QUIT_MESSAGE: &str = "quit";

/// The message of a request to quit for an upgrade.
pub const PLATFORM_QUIT_UPGRADE_MESSAGE: &str = "upgrade";

/// The most bytes a request to quit reads from its pipe.
pub const PLATFORM_QUIT_MESSAGE_MAX_BYTES: u64 = 16;

/// How long a connection to the pipe has to send its message and close.
pub const PLATFORM_QUIT_READ_TIMEOUT: Duration = Duration::from_secs(1);

/// Windows' error of a pipe whose every instance is busy, `ERROR_PIPE_BUSY`.
pub const PLATFORM_WINDOWS_PIPE_BUSY_ERROR: i32 = 231;

/// How long a request to quit waits for a pipe whose instance is busy
/// with another request.
pub const PLATFORM_QUIT_CONNECT_WAIT: Duration = Duration::from_millis(500);

// --- words ---

/// The command line's catalog, in English.
pub const WORDS_ENGLISH_CATALOG: &str = include_str!("../data/words/en.json");

/// The units of a size the command line prints, each 1024 of the one
/// before. The page's `size` in `gluono/frontend/app.js` writes the same.
pub const WORDS_SIZE_UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

/// The parameter that counts the things a sentence names.
pub const WORDS_COUNT_PARAMETER: &str = "count";

/// The suffix of a key's English form for a count of 1.
pub const WORDS_ONE_SUFFIX: &str = "_one";

/// The characters of a commit's id the command line prints.
pub const WORDS_COMMIT_ID_LENGTH: usize = 10;

/// What the command line prints in place of a fact it does not know.
pub const WORDS_UNKNOWN: &str = "-";

/// The colour a terminal draws a removed line of a plan in: red.
pub const WORDS_COLOR_REMOVED: &str = "\x1b[31m";

/// The colour a terminal draws an added line of a plan in: green.
pub const WORDS_COLOR_ADDED: &str = "\x1b[32m";

/// What ends a colour in a terminal.
pub const WORDS_COLOR_RESET: &str = "\x1b[0m";

// --- development ---

/// The root a checkout runs against under `--dev`, at the top of the
/// working copy.
pub const DEV_ROOT_DIR_NAME: &str = "gluono_dev_root";

/// The file in `gluono_dev_root/` that git reads as its global
/// configuration under `--dev`.
pub const DEV_GIT_CONFIG_FILE_NAME: &str = "gitconfig";

// --- environment ---

/// Moves the `--dev` root to a directory of its own.
pub const ENV_DEV_ROOT: &str = "GLUONO_DEV_ROOT";

/// The package directory `cargo run` sets. Its parent is the checkout.
pub const ENV_CARGO_MANIFEST_DIR: &str = "CARGO_MANIFEST_DIR";

/// The home directory on Linux and macOS.
pub const ENV_HOME: &str = "HOME";

/// The XDG configuration directory on Linux.
pub const ENV_XDG_CONFIG_HOME: &str = "XDG_CONFIG_HOME";

/// The XDG state directory on Linux.
pub const ENV_XDG_STATE_HOME: &str = "XDG_STATE_HOME";

/// The XDG cache directory on Linux.
pub const ENV_XDG_CACHE_HOME: &str = "XDG_CACHE_HOME";

/// The home directory on Windows.
pub const ENV_USERPROFILE: &str = "USERPROFILE";

/// The roaming application data directory on Windows.
pub const ENV_APPDATA: &str = "APPDATA";

/// The local application data directory on Windows.
pub const ENV_LOCALAPPDATA: &str = "LOCALAPPDATA";

/// The file git reads as its global configuration in place of the person's.
pub const ENV_GIT_CONFIG_GLOBAL: &str = "GIT_CONFIG_GLOBAL";

/// Whether git may prompt on the terminal. Every git Gluono runs gets `0`.
pub const ENV_GIT_TERMINAL_PROMPT: &str = "GIT_TERMINAL_PROMPT";

/// The variable through which git takes settings for one run, as `git -c`
/// passes them to the programs it starts.
pub const ENV_GIT_CONFIG_PARAMETERS: &str = "GIT_CONFIG_PARAMETERS";

/// The index file git reads and writes in place of the repository's own.
pub const ENV_GIT_INDEX_FILE: &str = "GIT_INDEX_FILE";

/// Makes git read every pathspec as a literal path.
pub const ENV_GIT_LITERAL_PATHSPECS: &str = "GIT_LITERAL_PATHSPECS";

/// The author's name of a commit, in place of git's configured one.
pub const ENV_GIT_AUTHOR_NAME: &str = "GIT_AUTHOR_NAME";

/// The author's email of a commit, in place of git's configured one.
pub const ENV_GIT_AUTHOR_EMAIL: &str = "GIT_AUTHOR_EMAIL";

/// The committer's name of a commit, in place of git's configured one.
pub const ENV_GIT_COMMITTER_NAME: &str = "GIT_COMMITTER_NAME";

/// The committer's email of a commit, in place of git's configured one.
pub const ENV_GIT_COMMITTER_EMAIL: &str = "GIT_COMMITTER_EMAIL";

/// Makes git-lfs print its progress line when its output is no terminal.
pub const ENV_GIT_LFS_FORCE_PROGRESS: &str = "GIT_LFS_FORCE_PROGRESS";

/// Makes git-lfs's smudge filter write the pointers of LFS files and
/// download no object.
pub const ENV_GIT_LFS_SKIP_SMUDGE: &str = "GIT_LFS_SKIP_SMUDGE";

/// git's repository-local variables, as `git rev-parse --local-env-vars`
/// lists them on git 2.34 and 2.56. Each one points git at a repository
/// other than the folder it runs in, and every program Gluono starts has
/// them removed.
pub const ENV_GIT_LOCAL_VARIABLES: [&str; 16] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_INTERNAL_SUPER_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

/// The base address of GitHub's API under `--dev`, for a test's fake.
pub const ENV_DEV_GITHUB_API_ADDRESS: &str = "GLUONO_DEV_GITHUB_API_ADDRESS";

/// The base address of GitHub's web pages under `--dev`, for a test's fake.
pub const ENV_DEV_GITHUB_WEB_ADDRESS: &str = "GLUONO_DEV_GITHUB_WEB_ADDRESS";

/// The base address of GitLab's API under `--dev`, for a test's fake.
pub const ENV_DEV_GITLAB_API_ADDRESS: &str = "GLUONO_DEV_GITLAB_API_ADDRESS";

/// The base address of GitLab's web pages under `--dev`, for a test's fake.
pub const ENV_DEV_GITLAB_WEB_ADDRESS: &str = "GLUONO_DEV_GITLAB_WEB_ADDRESS";

/// The port repositories name under `--dev`, for a test. `0` lets the
/// system pick the service's port, and repositories name that one.
pub const ENV_DEV_SERVICE_PORT: &str = "GLUONO_DEV_SERVICE_PORT";

/// The spare ports under `--dev`, for a test, separated by commas.
pub const ENV_DEV_SERVICE_SPARE_PORTS: &str = "GLUONO_DEV_SERVICE_SPARE_PORTS";

// --- system ---

/// The git program.
pub const SYSTEM_GIT_PROGRAM: &str = "git";

/// The exit code of `git config --get-all` for a key with no value.
pub const SYSTEM_GIT_CONFIG_ABSENT_CODE: i32 = 1;

/// The exit code of git run in a folder that is in no git repository, and
/// of `git cat-file` asked for an object that does not exist.
pub const SYSTEM_GIT_NOT_REPOSITORY_CODE: i32 = 128;

/// The exit code of a git command whose answer is no: `git diff --quiet`
/// that finds a difference, `git rev-parse --verify` of no object.
pub const SYSTEM_GIT_ANSWER_NO_CODE: i32 = 1;

/// The git-lfs program.
pub const SYSTEM_GIT_LFS_PROGRAM: &str = "git-lfs";

/// The phases of `git clone --progress`, each with the overall percentage
/// where it starts and where it ends. A phase's own percentage moves
/// between the two.
pub const SYSTEM_GIT_CLONE_PHASES: [(&str, u8, u8); 4] = [
    ("Receiving objects", 0, 75),
    ("Resolving deltas", 75, 85),
    ("Updating files", 85, 100),
    ("Filtering content", 85, 100),
];

/// The units of a size on git-lfs's progress line, each 1000 of the one
/// before, as git-lfs's `humanize.FormatBytes` writes them.
pub const SYSTEM_GIT_LFS_SIZE_UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];

/// The program that sets a file's access list on Windows.
pub const SYSTEM_ICACLS_PROGRAM: &str = "icacls";

/// systemd's control program on Linux.
pub const SYSTEM_SYSTEMCTL_PROGRAM: &str = "systemctl";

/// launchd's control program on macOS.
pub const SYSTEM_LAUNCHCTL_PROGRAM: &str = "launchctl";

/// The program that prints the account's user id on macOS.
pub const SYSTEM_ID_PROGRAM: &str = "id";

/// The registry's control program on Windows.
pub const SYSTEM_REG_PROGRAM: &str = "reg";

/// Windows PowerShell, whose `Start-Process` starts a program detached on
/// Windows, through the shell, which hands it no handle of this process,
/// and which names a process's program and owner.
pub const SYSTEM_POWERSHELL_PROGRAM: &str = "powershell";

/// The program that lists the TCP connections and listeners on Windows.
pub const SYSTEM_NETSTAT_PROGRAM: &str = "netstat";

/// The program that prints the security identifier of this process's
/// account on Windows.
pub const SYSTEM_WHOAMI_PROGRAM: &str = "whoami";

/// The program that ends a process on Windows.
pub const SYSTEM_TASKKILL_PROGRAM: &str = "taskkill";

/// The shell's line that sends its first argument's process `SIGTERM`.
pub const SYSTEM_SHELL_TERMINATE: &str = "kill -TERM \"$1\"";

/// The shell's line that sends `SIGKILL` to the process group its first
/// argument leads.
pub const SYSTEM_SHELL_KILL_GROUP: &str = "kill -KILL \"-$1\"";

/// The program that lists the TCP listeners and their processes on macOS.
pub const SYSTEM_LSOF_PROGRAM: &str = "lsof";

/// The states `systemctl --user is-system-running` prints while the
/// account's service manager runs.
pub const SYSTEM_SYSTEMD_RUNNING_STATES: [&str; 6] = [
    "initializing",
    "starting",
    "running",
    "degraded",
    "maintenance",
    "stopping",
];

/// The process creation flag of a console program run without a console
/// window on Windows: `CREATE_NO_WINDOW`.
pub const SYSTEM_WINDOWS_NO_WINDOW_FLAG: u32 = 0x0800_0000;

/// The process creation flags of a detached service on Windows:
/// `CREATE_NO_WINDOW` and `CREATE_NEW_PROCESS_GROUP`.
pub const SYSTEM_WINDOWS_DETACHED_FLAGS: u32 = SYSTEM_WINDOWS_NO_WINDOW_FLAG | 0x0000_0200;

/// The accounts whose explicit entries icacls removes from an owner-only
/// file, as icacls names a SID: SYSTEM and the Administrators group.
pub const SYSTEM_ICACLS_REMOVED_SIDS: [&str; 2] = ["*S-1-5-18", "*S-1-5-32-544"];

/// How long a short program runs before it is stopped: a version query, a
/// setting's query, an access list's change.
pub const SYSTEM_PROGRAM_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a launcher that starts a detached program runs before it is
/// stopped. Windows PowerShell's first start after a log on takes seconds.
pub const SYSTEM_LAUNCHER_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a query of Windows PowerShell runs before it is stopped. Its
/// first start after a log on takes seconds.
pub const SYSTEM_POWERSHELL_QUERY_TIMEOUT: Duration = Duration::from_secs(30);

/// The longest pause between two checks of a running program.
pub const SYSTEM_WAIT_STEP_MAX: Duration = Duration::from_millis(20);

/// The bytes of a program's output read at once when its fields are read
/// as they arrive.
pub const SYSTEM_OUTPUT_READ_BYTES: usize = 64 * 1024;

/// How long a package manager runs before it is stopped.
pub const SYSTEM_PACKAGE_INSTALL_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// How long `git fetch --all --tags` runs before it is stopped.
pub const SYSTEM_GIT_FETCH_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// How long a walk of a repository's history runs before it is stopped.
pub const SYSTEM_GIT_HISTORY_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// How long `git update-index --refresh` runs before it is stopped. It reads
/// again each file whose size or time the index does not match.
pub const SYSTEM_GIT_REFRESH_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// The option of `git log` that writes a commit's time in the local time
/// zone, as the page writes a moment.
pub const SYSTEM_GIT_LOCAL_TIME_FORMAT: &str = "--date=format-local:%Y-%m-%d %H:%M";

/// The most paths a walk of the history names on git's command line. More
/// paths walk every file, since git matches each named path against each
/// changed file of each commit.
pub const SYSTEM_GIT_PATHSPEC_PATHS_MAX: usize = 16;

/// The most bytes of paths a walk of the history names on git's command
/// line. Windows starts no program with a command line over 32,767
/// characters.
pub const SYSTEM_GIT_PATHSPEC_BYTES_MAX: usize = 16 * 1024;

/// The program that runs a package manager with administrator rights on
/// Linux.
pub const SYSTEM_SUDO_PROGRAM: &str = "sudo";

/// The shell that runs the two commands of apt under one sudo, and whose
/// `kill` ends a process on Linux and macOS, where a minimal system has no
/// `kill` program.
pub const SYSTEM_SHELL_PROGRAM: &str = "sh";

/// Debian's and Ubuntu's package manager.
pub const SYSTEM_APT_PROGRAM: &str = "apt-get";

/// The name a refusal gives Debian's and Ubuntu's package manager.
pub const SYSTEM_APT_NAME: &str = "apt";

/// Fedora's package manager.
pub const SYSTEM_DNF_PROGRAM: &str = "dnf";

/// Arch Linux's package manager.
pub const SYSTEM_PACMAN_PROGRAM: &str = "pacman";

/// openSUSE's package manager.
pub const SYSTEM_ZYPPER_PROGRAM: &str = "zypper";

/// Homebrew on macOS.
pub const SYSTEM_BREW_PROGRAM: &str = "brew";

/// The name a refusal gives Homebrew.
pub const SYSTEM_BREW_NAME: &str = "Homebrew";

/// The page that installs Homebrew.
pub const SYSTEM_BREW_ADDRESS: &str = "https://brew.sh";

/// The Windows Package Manager.
pub const SYSTEM_WINGET_PROGRAM: &str = "winget";

/// The page that installs winget, Microsoft's App Installer.
pub const SYSTEM_WINGET_ADDRESS: &str = "https://aka.ms/getwinget";

/// git's package for winget. Git for Windows includes git-lfs.
pub const SYSTEM_WINGET_GIT_PACKAGE: &str = "Git.Git";

/// git-lfs's package for winget.
pub const SYSTEM_WINGET_GIT_LFS_PACKAGE: &str = "GitHub.GitLFS";

/// git's package for every other package manager.
pub const SYSTEM_GIT_PACKAGE: &str = "git";

/// git-lfs's package for every other package manager.
pub const SYSTEM_GIT_LFS_PACKAGE: &str = "git-lfs";

// --- git setup ---

/// Gluono's own git configuration file in the configuration root. The
/// person's global git configuration includes it.
pub const GIT_SETUP_FILE_NAME: &str = "gluono.gitconfig";

/// The subcommand git runs as Gluono's credential helper.
pub const GIT_SETUP_HELPER_SUBCOMMAND: &str = "credential";

/// The user name the credential helper returns with the machine key.
pub const GIT_SETUP_SERVICE_USERNAME: &str = "gluono";

/// The account the SSH addresses of a site name, as in `git@github.com:`.
pub const GIT_SETUP_SSH_USER: &str = "git";

/// The seconds git-lfs waits for a byte from this account's service before
/// it drops a request, against its default of 30. A relayed upload to
/// Google Drive, or to an SFTP server without `fsync@openssh.com`, answers
/// after its last byte reaches the storage, and a batch waits on Google's
/// rate limit.
pub const GIT_SETUP_LFS_ACTIVITY_TIMEOUT_SECONDS: u32 = 300;

/// The most cells the line diff of a plan compares, the lines removed times
/// the lines added between the first and the last line that differ. A
/// larger diff lists every line of that part as removed, then as added.
pub const GIT_SETUP_DIFF_CELLS_MAX: usize = 4_000_000;

/// The word a plan writes for a start at login that is on.
pub const GIT_SETUP_START_AT_LOGIN_ON: &str = "enabled";

/// The word a plan writes for a start at login that is off.
pub const GIT_SETUP_START_AT_LOGIN_OFF: &str = "disabled";
// --- storage ---

/// The longest name of a storage. A name is written into `.lfsconfig`.
pub const STORAGE_NAME_LENGTH_MAX: usize = 63;

/// The one name Gluono reserves at the top of a storage. Everything Gluono
/// keeps in a storage for itself lies under it, each kind of thing in a
/// folder of its own.
pub const STORAGE_OWN_DIR_NAME: &str = "_gluono";

/// The longest part of a repository's prefix, in characters.
pub const PREFIX_PART_LENGTH_MAX: usize = 100;

/// The folder of the trash under [`STORAGE_OWN_DIR_NAME`].
pub const STORAGE_TRASH_DIR_NAME: &str = "trash";

/// The folder under [`STORAGE_OWN_DIR_NAME`] of the object `storage add`
/// puts, stats, gets and deletes to test a storage. A random number in hex
/// names the object, so two checks of one storage at once use two objects.
pub const STORAGE_CHECK_DIR_NAME: &str = "check";

/// The contents of the object `storage add` tests a storage with.
pub const STORAGE_CHECK_CONTENTS: &[u8] = b"Gluono storage check\n";

/// The age, counted on the storage's stored moments, past which a check
/// deletes another check's object. A younger one is a check in flight.
pub const STORAGE_CHECK_LEFTOVER_AGE: Duration = Duration::from_secs(TIME_DAY_SECONDS);

/// The default name of a directory storage.
pub const STORAGE_DIRECTORY_DEFAULT_NAME: &str = "dir-main";

/// The most objects of a page of a list.
pub const STORAGE_LIST_PAGE_SIZE: usize = 1000;

/// The characters no component of an object's key contains: those Windows
/// refuses in a file name.
pub const STORAGE_KEY_FORBIDDEN_CHARACTERS: &str = "\\:<>\"|?*";

/// The names Windows reserves for devices. No component of an object's key
/// is one of them, with or without an extension, in any case.
pub const STORAGE_KEY_RESERVED_NAMES: [&str; 30] = [
    "CON", "PRN", "AUX", "NUL", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
    "COM8", "COM9", "COM¹", "COM²", "COM³", "LPT0", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6",
    "LPT7", "LPT8", "LPT9", "LPT¹", "LPT²", "LPT³",
];

/// The longest key of an object, in bytes.
pub const STORAGE_KEY_LENGTH_MAX: usize = 1024;

/// How long `storage list` waits for each storage to return its probe.
pub const STORAGE_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// The size of a chunk read from a file of a directory storage.
pub const STORAGE_FILE_CHUNK_BYTES: usize = 256 * 1024;

/// The ending of a directory storage's file while it is written. A list
/// leaves such files out.
pub const STORAGE_PARTIAL_FILE_SUFFIX: &str = ".gluono-partial";

/// The bytes of a directory or SFTP write between two flushes to the disk.
/// Each flush, and the one at the write's end, covers these bytes at most:
/// 16 s on a disk of 1 MB/s, under git-lfs's 30 s without a byte. A step of
/// 64 MiB at 1 MB/s ran past it.
pub const STORAGE_FLUSH_STEP_BYTES: u64 = 16 * 1024 * 1024;

/// The attempts of a directory storage's write or copy to create its folder
/// and its file in it. A delete beside it removes the folder while it is
/// empty.
pub const STORAGE_FOLDER_CREATE_ATTEMPTS: usize = 3;

// --- s3 ---

/// How long a connection to an S3 storage takes before it fails.
pub const S3_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long an S3 storage takes to send the next bytes before a request
/// fails. It also stops a transfer that stalls.
pub const S3_READ_TIMEOUT: Duration = Duration::from_secs(60);

/// How long a request without an object body in either direction takes
/// before it fails.
pub const S3_REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// How many times a request without an object body is sent at most.
pub const S3_REQUEST_ATTEMPTS: u32 = 3;

/// The pause before the first repeat of a request. Each repeat doubles it.
pub const S3_RETRY_PAUSE: Duration = Duration::from_millis(500);

/// The largest object one PutObject or CopyObject writes. B2's 5 GB is the
/// lowest limit of the providers. A larger object is written in parts.
pub const S3_PUT_SIZE_MAX: u64 = 5_000_000_000;

/// The smallest part of a multipart upload Gluono sends, but for the last.
pub const S3_PART_SIZE_MIN: u64 = 64 * 1024 * 1024;

/// The smallest part S3 takes, but for the last.
pub const S3_PART_SIZE_FLOOR: u64 = 5 * 1024 * 1024;

/// The most parts of a multipart upload.
pub const S3_PART_COUNT_MAX: u64 = 10_000;

/// The longest lifetime of a signed address SigV4 takes.
pub const S3_SIGNED_ADDRESS_LIFETIME_MAX: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The signing algorithm.
pub const S3_SIGNING_ALGORITHM: &str = "AWS4-HMAC-SHA256";

/// The service name an S3 request is signed for.
pub const S3_SIGNING_SERVICE: &str = "s3";

/// The payload hash of a request whose body is not hashed.
pub const S3_UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";

/// The SHA-256 of an empty body, in hex.
pub const S3_EMPTY_PAYLOAD_SHA256: &str =
    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// The signing region of MinIO and of an S3 storage that names none.
pub const S3_DEFAULT_REGION: &str = "us-east-1";

/// The months as an HTTP date names them.
pub const S3_MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

// --- sftp ---

/// The SSH subsystem an SFTP server answers on.
pub const SFTP_SUBSYSTEM: &str = "sftp";

/// The port of an SFTP storage when the person names none.
pub const SFTP_DEFAULT_PORT: u16 = 22;

/// The time without a packet from the server after which the connection
/// sends a keepalive.
pub const SFTP_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);

/// The keepalives sent without an answer before the connection is closed.
pub const SFTP_KEEPALIVE_MAX: usize = 4;

/// The file under the home folder that names the hosts the person's own
/// `ssh` trusts, read when an SFTP storage is added.
pub const SFTP_KNOWN_HOSTS_PATH: [&str; 2] = [".ssh", "known_hosts"];

/// The default name of an SFTP storage: `sftp-<host>`.
pub const SFTP_DEFAULT_NAME_PREFIX: &str = "sftp-";

/// The protocol version Gluono speaks.
pub const SFTP_VERSION: u32 = 3;

/// How long opening a connection takes, from the start of the TCP
/// connection to the server's SFTP version, before it fails.
pub const SFTP_OPEN_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a reply takes before its request fails and the connection is
/// closed. It also stops a transfer that stalls.
pub const SFTP_REPLY_TIMEOUT: Duration = Duration::from_secs(60);

/// How many times a request without an object body is sent at most. A
/// repeat opens a new connection.
pub const SFTP_REQUEST_ATTEMPTS: u32 = 3;

/// The pause before the first repeat of a request. Each repeat doubles it.
pub const SFTP_RETRY_PAUSE: Duration = Duration::from_millis(500);

/// The operations a connection carries at once before a storage opens
/// another one.
pub const SFTP_CONNECTION_SHARED_USES: usize = 2;

/// The most connections a storage keeps open at once.
pub const SFTP_CONNECTIONS_MAX: usize = 4;

/// The longest packet read from a server. OpenSSH sends at most 256 KiB.
pub const SFTP_PACKET_LENGTH_MAX: usize = 1024 * 1024;

/// The bytes of a read or a write when the server names no limit: the
/// size every server of version 3 takes.
pub const SFTP_CHUNK_BYTES_DEFAULT: u64 = 32 * 1024;

/// The most bytes of one read or write, whatever the server's limit.
pub const SFTP_CHUNK_BYTES_MAX: u64 = 255 * 1024;

/// The bytes of a transfer's reads or writes sent and not yet answered.
pub const SFTP_TRANSFER_WINDOW_BYTES: u64 = 2 * 1024 * 1024;

/// The directories a list reads at once.
pub const SFTP_LIST_DIRECTORIES_AT_ONCE: usize = 32;

/// `SSH_FXP_INIT`.
pub const SFTP_PACKET_INIT: u8 = 1;
/// `SSH_FXP_VERSION`.
pub const SFTP_PACKET_VERSION: u8 = 2;
/// `SSH_FXP_OPEN`.
pub const SFTP_PACKET_OPEN: u8 = 3;
/// `SSH_FXP_CLOSE`.
pub const SFTP_PACKET_CLOSE: u8 = 4;
/// `SSH_FXP_READ`.
pub const SFTP_PACKET_READ: u8 = 5;
/// `SSH_FXP_WRITE`.
pub const SFTP_PACKET_WRITE: u8 = 6;
/// `SSH_FXP_LSTAT`.
pub const SFTP_PACKET_LSTAT: u8 = 7;
/// `SSH_FXP_FSTAT`.
pub const SFTP_PACKET_FSTAT: u8 = 8;
/// `SSH_FXP_OPENDIR`.
pub const SFTP_PACKET_OPENDIR: u8 = 11;
/// `SSH_FXP_READDIR`.
pub const SFTP_PACKET_READDIR: u8 = 12;
/// `SSH_FXP_REMOVE`.
pub const SFTP_PACKET_REMOVE: u8 = 13;
/// `SSH_FXP_MKDIR`.
pub const SFTP_PACKET_MKDIR: u8 = 14;
/// `SSH_FXP_RMDIR`.
pub const SFTP_PACKET_RMDIR: u8 = 15;
/// `SSH_FXP_STAT`.
pub const SFTP_PACKET_STAT: u8 = 17;
/// `SSH_FXP_RENAME`.
pub const SFTP_PACKET_RENAME: u8 = 18;
/// `SSH_FXP_STATUS`.
pub const SFTP_PACKET_STATUS: u8 = 101;
/// `SSH_FXP_HANDLE`.
pub const SFTP_PACKET_HANDLE: u8 = 102;
/// `SSH_FXP_DATA`.
pub const SFTP_PACKET_DATA: u8 = 103;
/// `SSH_FXP_NAME`.
pub const SFTP_PACKET_NAME: u8 = 104;
/// `SSH_FXP_ATTRS`.
pub const SFTP_PACKET_ATTRS: u8 = 105;
/// `SSH_FXP_EXTENDED`.
pub const SFTP_PACKET_EXTENDED: u8 = 200;
/// `SSH_FXP_EXTENDED_REPLY`.
pub const SFTP_PACKET_EXTENDED_REPLY: u8 = 201;

/// `SSH_FX_OK`.
pub const SFTP_STATUS_OK: u32 = 0;
/// `SSH_FX_EOF`.
pub const SFTP_STATUS_EOF: u32 = 1;
/// `SSH_FX_NO_SUCH_FILE`.
pub const SFTP_STATUS_NO_SUCH_FILE: u32 = 2;
/// `SSH_FX_PERMISSION_DENIED`.
pub const SFTP_STATUS_PERMISSION_DENIED: u32 = 3;
/// `SSH_FX_OP_UNSUPPORTED`.
pub const SFTP_STATUS_OP_UNSUPPORTED: u32 = 8;

/// The names of the status codes of SFTP version 3, by code.
pub const SFTP_STATUS_NAMES: [&str; 9] = [
    "SSH_FX_OK",
    "SSH_FX_EOF",
    "SSH_FX_NO_SUCH_FILE",
    "SSH_FX_PERMISSION_DENIED",
    "SSH_FX_FAILURE",
    "SSH_FX_BAD_MESSAGE",
    "SSH_FX_NO_CONNECTION",
    "SSH_FX_CONNECTION_LOST",
    "SSH_FX_OP_UNSUPPORTED",
];

/// `SSH_FXF_READ`.
pub const SFTP_OPEN_READ: u32 = 0x01;
/// `SSH_FXF_WRITE`.
pub const SFTP_OPEN_WRITE: u32 = 0x02;
/// `SSH_FXF_CREAT`.
pub const SFTP_OPEN_CREATE: u32 = 0x08;
/// `SSH_FXF_EXCL`.
pub const SFTP_OPEN_EXCLUSIVE: u32 = 0x20;

/// `SSH_FILEXFER_ATTR_SIZE`.
pub const SFTP_ATTR_SIZE: u32 = 0x01;
/// `SSH_FILEXFER_ATTR_UIDGID`.
pub const SFTP_ATTR_UIDGID: u32 = 0x02;
/// `SSH_FILEXFER_ATTR_PERMISSIONS`.
pub const SFTP_ATTR_PERMISSIONS: u32 = 0x04;
/// `SSH_FILEXFER_ATTR_ACMODTIME`.
pub const SFTP_ATTR_ACMODTIME: u32 = 0x08;
/// `SSH_FILEXFER_ATTR_EXTENDED`.
pub const SFTP_ATTR_EXTENDED: u32 = 0x8000_0000;

/// The bits of a file's permissions that name its type.
pub const SFTP_FILE_TYPE_MASK: u32 = 0o170_000;
/// The type of a directory.
pub const SFTP_FILE_TYPE_DIRECTORY: u32 = 0o040_000;
/// The type of a regular file.
pub const SFTP_FILE_TYPE_REGULAR: u32 = 0o100_000;

/// The extension that renames a file over another in one step.
pub const SFTP_EXTENSION_POSIX_RENAME: &str = "posix-rename@openssh.com";
/// The extension that copies bytes between two open files on the server.
pub const SFTP_EXTENSION_COPY_DATA: &str = "copy-data";
/// The extension that flushes an open file to the server's disk.
pub const SFTP_EXTENSION_FSYNC: &str = "fsync@openssh.com";
/// The extension that names the server's largest read and write.
pub const SFTP_EXTENSION_LIMITS: &str = "limits@openssh.com";

// --- google drive ---

/// The client id of the Google app Gluono, taken from the build's
/// environment. A build without it adds no Google Drive storage.
pub const GOOGLE_CLIENT_ID: Option<&str> = option_env!("GLUONO_GOOGLE_CLIENT_ID");

/// The client secret of the Google app Gluono, taken from the build's
/// environment. Google refuses a refresh without it.
pub const GOOGLE_CLIENT_SECRET: Option<&str> = option_env!("GLUONO_GOOGLE_CLIENT_SECRET");

/// The address of Google's OAuth endpoints: `/device/code` and `/token`.
pub const GOOGLE_OAUTH_ADDRESS: &str = "https://oauth2.googleapis.com";

/// The address of the Drive API: `/drive/v3` and `/upload/drive/v3`.
pub const GOOGLE_DRIVE_API_ADDRESS: &str = "https://www.googleapis.com";

/// The name of the Google Drive kind the window shows.
pub const GOOGLE_DRIVE_LABEL: &str = "Google Drive";

/// The host a Google sign-in's refusals name.
pub const GOOGLE_SIGN_IN_HOST: &str = "google.com";

/// The one scope a Google Drive storage asks: the files Gluono made.
pub const GOOGLE_DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.file";

/// The grant type of a device sign-in's token request.
pub const GOOGLE_DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// How long before its end an access token is refreshed.
pub const GOOGLE_TOKEN_REFRESH_MARGIN: Duration = Duration::from_secs(5 * 60);

/// The folder a Google Drive storage keeps its objects in when the person
/// names none.
pub const GOOGLE_DRIVE_DEFAULT_FOLDER: &str = "Gluono";

/// The default name of a Google Drive storage: `drive-<account>`, the part
/// of the account's address before its `@`.
pub const GOOGLE_DRIVE_DEFAULT_NAME_PREFIX: &str = "drive-";

/// The id a Drive query names the top of My Drive by.
pub const GOOGLE_DRIVE_ROOT_ALIAS: &str = "root";

/// The media type of a Drive folder.
pub const GOOGLE_DRIVE_FOLDER_TYPE: &str = "application/vnd.google-apps.folder";

/// The media type of an object's bytes.
pub const GOOGLE_DRIVE_OBJECT_TYPE: &str = "application/octet-stream";

/// The fields of a file Gluono reads.
pub const GOOGLE_DRIVE_FILE_FIELDS: &str =
    "id,name,mimeType,parents,size,createdTime,modifiedTime,sha256Checksum,trashed";

/// The most files one list request returns.
pub const GOOGLE_DRIVE_PAGE_SIZE: usize = 1000;

/// The folders one list request reads the children of.
pub const GOOGLE_DRIVE_LIST_FOLDERS_PER_REQUEST: usize = 50;

/// The list requests of one storage list sent at once.
pub const GOOGLE_DRIVE_LIST_REQUESTS_AT_ONCE: usize = 4;

/// The reasons of a 403 answer that a later attempt can pass.
pub const GOOGLE_DRIVE_RATE_REASONS: [&str; 2] = ["userRateLimitExceeded", "rateLimitExceeded"];

/// How many times a Drive request is sent at most while Google answers it
/// with a rate limit. The pauses between, from 1 s doubling, add up to 63 s,
/// past Google's quota of a minute.
pub const GOOGLE_DRIVE_RATE_ATTEMPTS: u32 = 7;

/// The pause before the first repeat of a Drive request Google answered with
/// a rate limit. Each repeat doubles it.
pub const GOOGLE_DRIVE_RATE_PAUSE: Duration = Duration::from_secs(1);

/// The largest random pause added to each repeat after a rate limit, in
/// milliseconds, so that the requests sent at once do not repeat at once.
pub const GOOGLE_DRIVE_RATE_JITTER_MS: u32 = 1000;

/// The slowest upload to Drive, in bytes a second, before it fails. An
/// upload has no read timeout, since Google answers once the last byte is
/// in, and this bounds an upload that stalls.
pub const GOOGLE_DRIVE_UPLOAD_RATE_MIN: u64 = 64 * 1024;

/// The reason of a 403 answer for an account whose storage is full.
pub const GOOGLE_DRIVE_QUOTA_REASON: &str = "storageQuotaExceeded";

/// The OAuth error of a refused refresh token.
pub const GOOGLE_REFRESH_REFUSED_ERROR: &str = "invalid_grant";

// --- control ---

/// The route of the whole state document.
pub const CONTROL_STATE_PATH: &str = "/api/state";

/// The route of the stream of the state document.
pub const CONTROL_EVENTS_PATH: &str = "/api/events";

/// The route of an action of the page.
pub const CONTROL_ACTION_ROUTE: &str = "/api/actions/{action}";

/// The largest body of an action, in bytes.
pub const CONTROL_ACTION_BODY_MAX: usize = 64 * 1024;

/// The longest time between two lines of the stream. A comment line is
/// sent when no document was, so a dead connection shows.
pub const CONTROL_EVENTS_KEEP_ALIVE: Duration = Duration::from_secs(15);

/// The time between two checks of `config.json` and `secrets.json` for a
/// change the document follows.
pub const CONTROL_CONFIG_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// The shortest time between two documents a running transfer's progress
/// sends. git-lfs measures its rate once a second.
pub const CONTROL_PROGRESS_INTERVAL: Duration = Duration::from_secs(1);

/// The repository whose releases the update check reads.
pub const CONTROL_RELEASES_REPOSITORY: &str = "iffiX/gluono";

// --- page ---

/// The page's frame, with the slot the catalogs are written into.
pub const PAGE_INDEX_HTML: &str = include_str!("../../frontend/index.html");

/// The page's code.
pub const PAGE_APP_JS: &str = include_str!("../../frontend/app.js");

/// The page's bridge over the window program's host.
pub const PAGE_BRIDGE_JS: &str = include_str!("../../frontend/bridge.js");

/// The page's style sheet.
pub const PAGE_STYLE_CSS: &str = include_str!("../../frontend/style.css");

/// The page's English catalog.
pub const PAGE_ENGLISH_CATALOG: &str = include_str!("../../frontend/locales/en.json");

/// The page's Chinese catalog.
pub const PAGE_CHINESE_CATALOG: &str = include_str!("../../frontend/locales/zh-CN.json");

/// The element of the page's frame the service writes both catalogs into.
pub const PAGE_WORDS_SLOT: &str = r#"<script id="words" type="application/json">{}</script>"#;

/// The policy every answer of the page carries. The window program's own
/// channel is `ipc:` and `http://ipc.localhost`.
pub const PAGE_CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' data:; \
    connect-src 'self' ipc: http://ipc.localhost; object-src 'none'; base-uri 'none'; \
    frame-ancestors 'none'; form-action 'none'";

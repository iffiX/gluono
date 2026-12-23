//! Every constant of the crate `gluono`.

use std::net::Ipv4Addr;
use std::time::Duration;

// --- product ---

/// Gluono's version.
pub const GLUONO_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The command's name.
pub const GLUONO_COMMAND: &str = "gluono";

// --- service ---

/// The address the service listens on.
pub const SERVICE_HOST: Ipv4Addr = Ipv4Addr::LOCALHOST;

/// The service's port. Every committed `.lfsconfig` names it.
pub const SERVICE_PORT: u16 = 47321;

/// The service's port under `--dev`. An installed service listens on
/// `SERVICE_PORT`.
pub const SERVICE_DEV_PORT: u16 = 47322;

// --- sites ---

/// The client id of the OAuth application Gluono signs in to GitHub with.
/// It is no secret.
pub const GITHUB_CLIENT_ID: &str = "Ov23liKdwbP389jYqFb4"; // gitleaks:allow

// --- config ---

/// The configuration document's file name.
pub const CONFIG_FILE_NAME: &str = "config.json";

/// The secrets file's name.
pub const SECRETS_FILE_NAME: &str = "secrets.json";

/// The shape of `config.json` and `secrets.json` this Gluono reads and
/// writes. A file with a greater number is refused.
pub const CONFIG_FORMAT_VERSION: u32 = 1;

/// The number of random bytes in the machine key.
pub const CONFIG_MACHINE_KEY_BYTES: usize = 32;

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

// --- environment ---

/// The home directory on Linux and macOS.
pub const ENV_HOME: &str = "HOME";

/// The home directory on Windows.
pub const ENV_USERPROFILE: &str = "USERPROFILE";

/// The account's name on Windows.
pub const ENV_USERNAME: &str = "USERNAME";

/// The file git reads as its global configuration in place of the person's.
pub const ENV_GIT_CONFIG_GLOBAL: &str = "GIT_CONFIG_GLOBAL";

// --- system ---

/// The git program.
pub const SYSTEM_GIT_PROGRAM: &str = "git";

/// The exit code of `git config --get-all` for a key with no value.
pub const SYSTEM_GIT_CONFIG_ABSENT_CODE: i32 = 1;

/// The git-lfs program.
pub const SYSTEM_GIT_LFS_PROGRAM: &str = "git-lfs";

/// The program that sets a file's access list on Windows.
pub const SYSTEM_ICACLS_PROGRAM: &str = "icacls";

/// How long a short program runs before it is stopped: a version query, a
/// setting's query, an access list's change.
pub const SYSTEM_PROGRAM_TIMEOUT: Duration = Duration::from_secs(10);

/// The longest pause between two checks of a running program.
pub const SYSTEM_WAIT_STEP_MAX: Duration = Duration::from_millis(20);

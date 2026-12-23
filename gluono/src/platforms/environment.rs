//! The environment values a platform places the roots with. `cli/` reads
//! them from the process's environment.

use std::path::PathBuf;

/// The environment values a platform places the roots with. A value that is
/// unset or empty is `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlatformEnvironment {
    /// `HOME`, the home directory on Linux and macOS.
    pub home: Option<PathBuf>,
    /// `XDG_CONFIG_HOME` on Linux.
    pub xdg_config_home: Option<PathBuf>,
    /// `XDG_STATE_HOME` on Linux.
    pub xdg_state_home: Option<PathBuf>,
    /// `XDG_CACHE_HOME` on Linux.
    pub xdg_cache_home: Option<PathBuf>,
    /// `USERPROFILE`, the home directory on Windows.
    pub user_profile: Option<PathBuf>,
    /// `APPDATA` on Windows.
    pub app_data: Option<PathBuf>,
    /// `LOCALAPPDATA` on Windows.
    pub local_app_data: Option<PathBuf>,
    /// `USERNAME`, the account's name on Windows.
    pub user_name: Option<String>,
    /// `USERDOMAIN`, the account's domain on Windows.
    pub user_domain: Option<String>,
}

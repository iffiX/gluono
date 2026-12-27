//! Every error kind of the crate `gluono`.

use std::io;
use std::path::{Path, PathBuf};

use crate::constants::{ENV_DEV_ROOT, SFTP_STATUS_PERMISSION_DENIED};

/// Declares `RefusalCode` with its word and its list of every code.
macro_rules! refusal_codes {
    ($($(#[$doc:meta])* $variant:ident => $code:literal,)*) => {
        /// The code of a refusal. The catalogs word each code.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum RefusalCode {
            $($(#[$doc])* $variant,)*
        }

        impl RefusalCode {
            /// Every code, in declaration order.
            pub const ALL: &[RefusalCode] = &[$(RefusalCode::$variant,)*];

            /// Returns the code's `snake_case` word.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(RefusalCode::$variant => $code,)*
                }
            }
        }
    };
}

refusal_codes! {
    /// A configuration file does not parse into its known shape. Parameters
    /// `file` and `line`.
    ConfigFileInvalid => "config_file_invalid",
    /// `--dev` has no root: no `GLUONO_DEV_ROOT` and no `cargo run`.
    /// Parameter `variable`.
    DevRootUnknown => "dev_root_unknown",
    /// The environment variable that places the home directory is not set.
    /// Parameter `variable`.
    HomeUnknown => "home_unknown",
    /// A program is missing, and the one package manager Gluono drives on
    /// this system is not installed. Parameters `programs`, `manager` and
    /// `address`.
    PackageManagerMissing => "package_manager_missing",
    /// A program is missing, and none of the package managers Gluono drives
    /// on this system is installed. Parameters `programs` and `managers`.
    PackageManagerUnknown => "package_manager_unknown",
    /// This account is not set up, and a command that needs git setup was
    /// not answered with a yes to the init's question.
    AccountNotSetUp => "account_not_set_up",
    /// The path of the program `gluono` or of Gluono's git configuration is
    /// no Unicode text, which git's configuration cannot name. Parameter
    /// `path`.
    PathNotUnicode => "path_not_unicode",
    /// No site kind has the name. Parameter `kind`.
    SiteKindUnknown => "site_kind_unknown",
    /// No site of this machine has the host. Parameter `host`.
    SiteUnknown => "site_unknown",
    /// The person refused the sign-in on the site's page. Parameter `host`.
    SignInDenied => "sign_in_denied",
    /// The one-time code of a sign-in expired before the person entered it.
    /// Parameter `host`.
    SignInCodeExpired => "sign_in_code_expired",
    /// The site refused the site's token and its refresh. The person signs in
    /// again. Parameters `host` and `kind`.
    SignInExpired => "sign_in_expired",
    /// The site refused a push of a workflow file, since the site's token
    /// lacks the scope of workflow files. The person signs in again.
    /// Parameters `host`, `kind` and `file`.
    WorkflowScopeMissing => "workflow_scope_missing",
    /// The site's rate limit is reached. Parameters `host` and `minutes`, the
    /// minutes until the limit resets.
    SiteRateLimited => "site_rate_limited",
    /// The site refused to turn a repository's own LFS off, since the
    /// account may not change the repository's settings. Parameters `host`
    /// and `repository`.
    SiteLfsOffRefused => "site_lfs_off_refused",
    /// The folder does not exist. Parameter `folder`.
    FolderMissing => "folder_missing",
    /// The folder is not the top folder of a git repository. Parameter
    /// `folder`.
    FolderNotRepository => "folder_not_repository",
    /// No remote of the folder's repository is the repository. Parameters
    /// `folder` and `repository`.
    FolderRemoteMismatch => "folder_remote_mismatch",
    /// A storage name that is no lowercase word of letters, digits and
    /// hyphens. Parameter `name`.
    StorageNameInvalid => "storage_name_invalid",
    /// A storage of that name is configured already. Parameter `name`.
    StorageNameTaken => "storage_name_taken",
    /// No storage of that name is configured on this machine. Parameter
    /// `name`.
    StorageUnknown => "storage_unknown",
    /// A repository with a local folder on this machine uses the storage.
    /// Parameters `name` and `repository`.
    StorageInUse => "storage_in_use",
    /// A field the storage's kind or provider needs was not given. Parameter
    /// `field`.
    StorageFieldMissing => "storage_field_missing",
    /// A field of a storage is of a shape the kind or provider does not take.
    /// Parameter `field`.
    StorageFieldInvalid => "storage_field_invalid",
    /// The secrets file has no key for an S3 storage. Parameter `name`.
    StorageKeyMissing => "storage_key_missing",
    /// The `.lfsconfig` of a local clone names no storage of the service.
    /// Parameter `folder`.
    LfsStorageNone => "lfs_storage_none",
    /// A path lies outside the working tree of the local clone. Parameter
    /// `path`.
    LfsPathOutside => "lfs_path_outside",
    /// A path in a commit is no pointer file. Parameters `path` and `commit`.
    LfsVersionMissing => "lfs_version_missing",
    /// `git fetch --all --tags` failed, and nothing is cleaned without it.
    /// Parameter `folder`.
    CleanFetchFailed => "clean_fetch_failed",
    /// A shallow clone lacks the older history. Parameter `folder`.
    CleanShallow => "clean_shallow",
    /// A partial clone lacks the pointer files of its history. Parameter
    /// `folder`.
    CleanPartialClone => "clean_partial_clone",
    /// Grafts or replace refs change what the history reaches. Parameter
    /// `folder`.
    CleanHistoryReplaced => "clean_history_replaced",
    /// No remote of the local clone is the repository of the prefix.
    /// Parameters `folder` and `prefix`.
    CleanRemoteMissing => "clean_remote_missing",
    /// `git fetch --all` leaves branches of a remote of the repository out.
    /// Parameters `folder` and `remote`.
    CleanRemoteIncomplete => "clean_remote_incomplete",
    /// The trash has no object of that oid, and the object is not at its key
    /// either. Parameter `oid`.
    TrashObjectMissing => "trash_object_missing",
    /// Gluono's service already listens on the port. Parameter `address`.
    ServiceRunning => "service_running",
    /// Another program held the service's port past the retries. Parameter
    /// `address`.
    ServicePortTaken => "service_port_taken",
    /// A request to the service has no machine key.
    MachineKeyMissing => "machine_key_missing",
    /// A request to the service has a key other than the machine key.
    MachineKeyWrong => "machine_key_wrong",
    /// A request names a host other than the service's own address.
    HostRefused => "host_refused",
    /// The storage could not be reached. Parameter `name`.
    StorageUnreachable => "storage_unreachable",
    /// The storage refused a request. Parameters `name`, `status` and
    /// `code`, the provider's S3 code.
    StorageRefused => "storage_refused",
    /// The storage answered in a shape Gluono does not read. Parameter
    /// `name`.
    StorageAnswerInvalid => "storage_answer_invalid",
    /// An SFTP storage's host shows a key that neither the storage nor
    /// `known_hosts` holds. Parameters `name`, `host`, `key_type` and
    /// `fingerprint`, its SHA-256 fingerprint as `SHA256:<Base64>`.
    SshHostKeyUnknown => "ssh_host_key_unknown",
    /// An SFTP storage's host shows a key other than the one the storage
    /// holds. Parameters `name`, `host`, `key_type` and `fingerprint`, the
    /// shown key's.
    SshHostKeyChanged => "ssh_host_key_changed",
    /// An SFTP storage's server refused the password. Parameters `name`
    /// and `host`.
    SshPasswordRefused => "ssh_password_refused",
    /// An SFTP storage's server refused the private key. Parameters `name`
    /// and `host`.
    SshKeyRefused => "ssh_key_refused",
    /// An SFTP storage's key file cannot be read, or holds no private key
    /// Gluono reads. Parameter `name`.
    SshKeyUnreadable => "ssh_key_unreadable",
    /// An SFTP storage's private key has a passphrase, and none was given.
    /// Parameter `name`.
    SshPassphraseMissing => "ssh_passphrase_missing",
    /// The passphrase of an SFTP storage's private key is wrong. Parameter
    /// `name`.
    SshPassphraseWrong => "ssh_passphrase_wrong",
    /// An SFTP storage's host name has no address. Parameters `name` and
    /// `host`.
    SshHostUnknown => "ssh_host_unknown",
    /// No connection to an SFTP storage's host and port opens. Parameters
    /// `name`, `host` and `port`.
    SshHostUnreachable => "ssh_host_unreachable",
    /// An SFTP storage's server has no SFTP. Parameters `name` and `host`.
    SshSftpMissing => "ssh_sftp_missing",
    /// The connection to an SFTP storage's host did not open in time.
    /// Parameters `name` and `host`.
    SshTimedOut => "ssh_timed_out",
    /// The connection to an SFTP storage's host failed for another reason.
    /// Parameters `name`, `host` and `message`, the SSH library's error.
    SshFailed => "ssh_failed",
    /// An SFTP storage's server denies the account its directory.
    /// Parameter `name`.
    SftpPermissionDenied => "sftp_permission_denied",
    /// This build has no client of the Google app, so it adds and opens no
    /// Google Drive storage.
    DriveClientMissing => "drive_client_missing",
    /// A Google Drive storage was to be added with no finished sign-in.
    DriveSignInMissing => "drive_sign_in_missing",
    /// Google refused a Google Drive storage's refresh token: the sign-in
    /// ended. Parameter `name`.
    DriveSignInExpired => "drive_sign_in_expired",
    /// A new sign-in of a Google Drive storage named another account.
    /// Parameters `name`, `account`, the storage's, and `signed`, the new
    /// sign-in's.
    DriveAccountMismatch => "drive_account_mismatch",
    /// The Google account of a Google Drive storage has no room left.
    /// Parameter `name`.
    DriveQuotaExceeded => "drive_quota_exceeded",
    /// A Google Drive storage's folder is gone or in Drive's trash.
    /// Parameters `name` and `folder`.
    DriveFolderMissing => "drive_folder_missing",
    /// A prefix that is no `<account>/<repository>` of two plain names: in
    /// a request, a `.lfsconfig` address or a repository a person named.
    /// Parameter `prefix`.
    PrefixInvalid => "prefix_invalid",
    /// A text named as an LFS object id that is no 64 lowercase hex digits.
    /// Parameter `oid`.
    OidInvalid => "oid_invalid",
    /// The storage has no object of the oid. Parameters `name` and `oid`.
    ObjectMissing => "object_missing",
    /// The stored object's size differs from the request's. Parameters
    /// `oid`, `size` and `stored`.
    ObjectSizeMismatch => "object_size_mismatch",
    /// An upload's body is longer or shorter than the object's size.
    /// Parameters `oid` and `size`.
    UploadLengthMismatch => "upload_length_mismatch",
    /// An upload's body hashes to another oid. Parameter `oid`.
    UploadHashMismatch => "upload_hash_mismatch",
    /// A batch request that is no batch of the Batch API.
    BatchInvalid => "batch_invalid",
    /// A batch request that offers no `basic` transfer. Parameter
    /// `transfers`.
    TransferUnsupported => "transfer_unsupported",
    /// A batch request with a hash algorithm other than SHA-256. Parameter
    /// `hash_algo`.
    HashAlgoUnsupported => "hash_algo_unsupported",
    /// The service cannot read `config.json` or `secrets.json`.
    ServiceConfigUnreadable => "service_config_unreadable",
    /// The folder a clone goes into exists already. Parameter `folder`.
    FolderExists => "folder_exists",
    /// `.gitattributes` or `.lfsconfig` has changes nobody committed.
    /// Parameter `file`.
    LfsFileUncommitted => "lfs_file_uncommitted",
    /// The repository's storage is set, and another one was chosen.
    /// Parameter `storage`.
    StorageFixed => "storage_fixed",
    /// The repository uses its site's LFS, and a storage was chosen.
    SiteLfsFixed => "site_lfs_fixed",
    /// A repository with no LFS was configured without a storage or site LFS.
    StorageNotChosen => "storage_not_chosen",
    /// The folder is no clone of a repository of this machine's sites.
    RepositoryUnknown => "repository_unknown",
    /// A setting of git's configuration outside the clone's own gives an
    /// LFS address before `.lfsconfig`, and a storage was chosen.
    /// Parameters `key` and `scope`.
    LfsSettingOutside => "lfs_setting_outside",
    /// A configure pushed, and objects the site's branches use are on no
    /// LFS server and missing from the clone. Parameters `count` and
    /// `objects`, the first oids.
    LfsObjectsMissing => "lfs_objects_missing",
    /// A tracked pattern that `.gitattributes` cannot hold. Parameter
    /// `pattern`.
    PatternInvalid => "pattern_invalid",
    /// A pattern to stop tracking that names no tracked pattern. Parameter
    /// `pattern`.
    PatternUnknown => "pattern_unknown",
    /// This account has no session of the system's service manager, and the
    /// service is not registered. Parameter `manager`.
    ServiceManagerMissing => "service_manager_missing",
    /// Gluono's service does not answer on its port.
    ServiceUnreachable => "service_unreachable",
    /// The window program is not beside `gluono`. Parameter `path`.
    WindowProgramMissing => "window_program_missing",
    /// A git command failed. Parameters `command` and `detail`, the last
    /// line git or its hooks printed.
    GitFailed => "git_failed",
    /// A program is not installed or failed to run. Parameter `program`.
    ProgramUnavailable => "program_unavailable",
    /// A request to a site failed to reach it, or its answer was of an
    /// unknown shape. Parameter `host`.
    SiteUnreachable => "site_unreachable",
    /// `config.json`, `secrets.json` or their lock could not be read or
    /// written. Parameter `file`.
    ConfigFileFailed => "config_file_failed",
    /// The page asked for an action the service does not have. Parameter
    /// `action`.
    ActionUnknown => "action_unknown",
    /// The parameters of an action are of a shape the action does not take.
    /// Parameter `action`.
    ActionInvalid => "action_invalid",
    /// The service is not registered with the service manager: it runs
    /// under `--dev`, or `gluono init` registered nothing.
    ServiceNotRegistered => "service_not_registered",
    /// A clean moved some objects of its plan and failed on others.
    /// Parameters `count`, the objects not moved, and `name`.
    CleanIncomplete => "clean_incomplete",
    /// A passphrase of an export has fewer characters than the rule's
    /// least. Parameter `count`, the least.
    PassphraseTooShort => "passphrase_too_short",
    /// A passphrase of an export has no lowercase letter.
    PassphraseLowercaseMissing => "passphrase_lowercase_missing",
    /// A passphrase of an export has no uppercase letter.
    PassphraseUppercaseMissing => "passphrase_uppercase_missing",
    /// A passphrase of an export has no digit.
    PassphraseDigitMissing => "passphrase_digit_missing",
    /// This machine has no site and no storage to export.
    ExportEmpty => "export_empty",
    /// The passphrase does not open the export.
    ExportPassphraseWrong => "export_passphrase_wrong",
    /// The export's text or its encrypted data is damaged.
    ExportDamaged => "export_damaged",
    /// The text is no export of Gluono's: no age armor, no passphrase
    /// encryption, or a payload of another shape.
    ExportInvalid => "export_invalid",
    /// Emptying a trash deleted some objects of its listing and failed on
    /// others. Parameters `count`, the objects not deleted, and `name`.
    PurgeIncomplete => "purge_incomplete",
}

/// A failure a person reads and can act on: a code and its named parameters.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("refused: {}", .code.as_str())]
pub struct Refusal {
    code: RefusalCode,
    parameters: Vec<(&'static str, String)>,
}

impl Refusal {
    /// Refuses a configuration file that does not parse into its known shape.
    ///
    /// # Arguments
    ///
    /// * `line` - The line of the first fault, counted from 1.
    pub fn config_file_invalid(file: &Path, line: usize) -> Self {
        let mut refusal = Self::with_file(RefusalCode::ConfigFileInvalid, file);
        refusal.parameters.push(("line", line.to_string()));
        refusal
    }

    /// Refuses `--dev` without a root.
    pub fn dev_root_unknown() -> Self {
        Self {
            code: RefusalCode::DevRootUnknown,
            parameters: vec![("variable", ENV_DEV_ROOT.to_owned())],
        }
    }

    /// Refuses to place the roots without a home directory.
    ///
    /// # Arguments
    ///
    /// * `variable` - The environment variable that places the home directory.
    pub fn home_unknown(variable: &str) -> Self {
        Self {
            code: RefusalCode::HomeUnknown,
            parameters: vec![("variable", variable.to_owned())],
        }
    }

    /// Refuses a command on an account that is not set up.
    pub fn account_not_set_up() -> Self {
        Self {
            code: RefusalCode::AccountNotSetUp,
            parameters: Vec::new(),
        }
    }

    /// Refuses to install missing programs without the one package manager
    /// of the system, and names the page that installs it.
    ///
    /// # Arguments
    ///
    /// * `programs` - The missing programs, as `git, git-lfs`.
    /// * `manager` - The package manager's name, as `Homebrew`.
    /// * `address` - The page that installs it.
    pub fn package_manager_missing(programs: &str, manager: &str, address: &str) -> Self {
        Self {
            code: RefusalCode::PackageManagerMissing,
            parameters: vec![
                ("programs", programs.to_owned()),
                ("manager", manager.to_owned()),
                ("address", address.to_owned()),
            ],
        }
    }

    /// Refuses to install missing programs without any of the system's
    /// package managers.
    ///
    /// # Arguments
    ///
    /// * `programs` - The missing programs, as `git, git-lfs`.
    /// * `managers` - The package managers Gluono uses, as `apt, dnf`.
    pub fn package_manager_unknown(programs: &str, managers: &str) -> Self {
        Self {
            code: RefusalCode::PackageManagerUnknown,
            parameters: vec![
                ("programs", programs.to_owned()),
                ("managers", managers.to_owned()),
            ],
        }
    }

    /// Refuses a path that git's configuration cannot name.
    pub fn path_not_unicode(path: &Path) -> Self {
        Self {
            code: RefusalCode::PathNotUnicode,
            parameters: vec![("path", path.display().to_string())],
        }
    }

    /// Refuses a site kind's name that names no kind.
    pub fn site_kind_unknown(kind: &str) -> Self {
        Self::with_parameters(RefusalCode::SiteKindUnknown, &[("kind", kind)])
    }

    /// Refuses a host that is no site of this machine.
    pub fn site_unknown(host: &str) -> Self {
        Self::with_parameters(RefusalCode::SiteUnknown, &[("host", host)])
    }

    /// Refuses a sign-in the person refused on the site's page.
    pub fn sign_in_denied(host: &str) -> Self {
        Self::with_parameters(RefusalCode::SignInDenied, &[("host", host)])
    }

    /// Refuses a sign-in whose one-time code expired.
    pub fn sign_in_code_expired(host: &str) -> Self {
        Self::with_parameters(RefusalCode::SignInCodeExpired, &[("host", host)])
    }

    /// Refuses the work of a site whose sign-in expired.
    ///
    /// # Arguments
    ///
    /// * `kind` - The site kind's name, as `github`.
    pub fn sign_in_expired(host: &str, kind: &str) -> Self {
        Self::with_parameters(
            RefusalCode::SignInExpired,
            &[("host", host), ("kind", kind)],
        )
    }

    /// Refuses a push of a workflow file the site refused for a token
    /// without the scope of workflow files.
    ///
    /// # Arguments
    ///
    /// * `kind` - The site kind's name, as `github`.
    /// * `file` - The workflow file the site named, as
    ///   `.github/workflows/ci.yml`.
    pub fn workflow_scope_missing(host: &str, kind: &str, file: &str) -> Self {
        Self::with_parameters(
            RefusalCode::WorkflowScopeMissing,
            &[("host", host), ("kind", kind), ("file", file)],
        )
    }

    /// Refuses a request while the site's rate limit is reached.
    ///
    /// # Arguments
    ///
    /// * `minutes` - The minutes until the limit resets, at least 1.
    pub fn site_rate_limited(host: &str, minutes: u64) -> Self {
        Self::with_parameters(
            RefusalCode::SiteRateLimited,
            &[("host", host), ("minutes", &minutes.to_string())],
        )
    }

    /// Refuses to turn a repository's own LFS off on a site that refused it.
    ///
    /// # Arguments
    ///
    /// * `repository` - The repository, as its path on the site.
    pub fn site_lfs_off_refused(host: &str, repository: &str) -> Self {
        Self::with_parameters(
            RefusalCode::SiteLfsOffRefused,
            &[("host", host), ("repository", repository)],
        )
    }

    /// Refuses a local folder that does not exist.
    pub fn folder_missing(folder: &Path) -> Self {
        Self::with_parameters(
            RefusalCode::FolderMissing,
            &[("folder", &folder.display().to_string())],
        )
    }

    /// Refuses a local folder that is not the top folder of a git repository.
    pub fn folder_not_repository(folder: &Path) -> Self {
        Self::with_parameters(
            RefusalCode::FolderNotRepository,
            &[("folder", &folder.display().to_string())],
        )
    }

    /// Refuses a local folder whose repository has no remote of the
    /// repository.
    ///
    /// # Arguments
    ///
    /// * `repository` - The repository on its site, as `owner/name`.
    pub fn folder_remote_mismatch(folder: &Path, repository: &str) -> Self {
        Self::with_parameters(
            RefusalCode::FolderRemoteMismatch,
            &[
                ("folder", &folder.display().to_string()),
                ("repository", repository),
            ],
        )
    }

    /// Returns the refusal's code.
    pub fn code(&self) -> RefusalCode {
        self.code
    }

    /// Returns the refusal's parameters, by name.
    pub fn parameters(&self) -> &[(&'static str, String)] {
        &self.parameters
    }

    fn with_file(code: RefusalCode, file: &Path) -> Self {
        Self {
            code,
            parameters: vec![("file", file.display().to_string())],
        }
    }

    fn with_parameters(code: RefusalCode, parameters: &[(&'static str, &str)]) -> Self {
        Self {
            code,
            parameters: parameters
                .iter()
                .map(|(name, value)| (*name, (*value).to_owned()))
                .collect(),
        }
    }
}

impl Refusal {
    /// Refuses a storage name that is no lowercase word.
    pub fn storage_name_invalid(name: &str) -> Self {
        Self::with_parameters(RefusalCode::StorageNameInvalid, &[("name", name)])
    }

    /// Refuses a storage name configured already.
    pub fn storage_name_taken(name: &str) -> Self {
        Self::with_parameters(RefusalCode::StorageNameTaken, &[("name", name)])
    }

    /// Refuses a storage this machine has not configured.
    pub fn storage_unknown(name: &str) -> Self {
        Self::with_parameters(RefusalCode::StorageUnknown, &[("name", name)])
    }

    /// Refuses to forget a storage a repository on this machine uses.
    ///
    /// # Arguments
    ///
    /// * `repository` - The repository, as `owner/name`.
    pub fn storage_in_use(name: &str, repository: &str) -> Self {
        Self::with_parameters(
            RefusalCode::StorageInUse,
            &[("name", name), ("repository", repository)],
        )
    }

    /// Refuses a storage without a field its kind or provider needs.
    ///
    /// # Arguments
    ///
    /// * `field` - The field's flag name, as `bucket`.
    pub fn storage_field_missing(field: &str) -> Self {
        Self::with_parameters(RefusalCode::StorageFieldMissing, &[("field", field)])
    }

    /// Refuses a storage field of a shape its kind or provider does not take.
    ///
    /// # Arguments
    ///
    /// * `field` - The field's flag name, as `endpoint`.
    pub fn storage_field_invalid(field: &str) -> Self {
        Self::with_parameters(RefusalCode::StorageFieldInvalid, &[("field", field)])
    }

    /// Refuses to open an S3 storage the secrets file has no key for.
    pub fn storage_key_missing(name: &str) -> Self {
        Self::with_parameters(RefusalCode::StorageKeyMissing, &[("name", name)])
    }
}

impl Refusal {
    /// Refuses a local clone whose `.lfsconfig` names no storage of the
    /// service.
    pub fn lfs_storage_none(folder: &Path) -> Self {
        Self::with_folder(RefusalCode::LfsStorageNone, folder)
    }

    /// Refuses a path outside the working tree.
    pub fn lfs_path_outside(path: &Path) -> Self {
        Self::with_parameters(
            RefusalCode::LfsPathOutside,
            &[("path", &path.display().to_string())],
        )
    }

    /// Refuses a path that is no pointer file in a commit.
    ///
    /// # Arguments
    ///
    /// * `path` - The path from the top folder.
    /// * `commit` - The commit as the person named it.
    pub fn lfs_version_missing(path: &str, commit: &str) -> Self {
        Self::with_parameters(
            RefusalCode::LfsVersionMissing,
            &[("path", path), ("commit", commit)],
        )
    }

    /// Refuses a clean whose fetch failed.
    pub fn clean_fetch_failed(folder: &Path) -> Self {
        Self::with_folder(RefusalCode::CleanFetchFailed, folder)
    }

    /// Refuses a clean of a shallow clone.
    pub fn clean_shallow(folder: &Path) -> Self {
        Self::with_folder(RefusalCode::CleanShallow, folder)
    }

    /// Refuses a clean of a partial clone.
    pub fn clean_partial_clone(folder: &Path) -> Self {
        Self::with_folder(RefusalCode::CleanPartialClone, folder)
    }

    /// Refuses a clean of a history that grafts or replace refs change.
    pub fn clean_history_replaced(folder: &Path) -> Self {
        Self::with_folder(RefusalCode::CleanHistoryReplaced, folder)
    }

    /// Refuses a clean of a local clone with no remote of the prefix's
    /// repository.
    ///
    /// # Arguments
    ///
    /// * `prefix` - The prefix, as `<account>/<repository>`.
    pub fn clean_remote_missing(folder: &Path, prefix: &str) -> Self {
        Self::with_parameters(
            RefusalCode::CleanRemoteMissing,
            &[
                ("folder", &folder.display().to_string()),
                ("prefix", prefix),
            ],
        )
    }

    /// Refuses a clean when `git fetch --all` leaves branches of a remote
    /// out.
    ///
    /// # Arguments
    ///
    /// * `remote` - The remote's name, as `origin`.
    pub fn clean_remote_incomplete(folder: &Path, remote: &str) -> Self {
        Self::with_parameters(
            RefusalCode::CleanRemoteIncomplete,
            &[
                ("folder", &folder.display().to_string()),
                ("remote", remote),
            ],
        )
    }

    /// Refuses a restore of an object the trash does not have.
    pub fn trash_object_missing(oid: &str) -> Self {
        Self::with_parameters(RefusalCode::TrashObjectMissing, &[("oid", oid)])
    }

    fn with_folder(code: RefusalCode, folder: &Path) -> Self {
        Self::with_parameters(code, &[("folder", &folder.display().to_string())])
    }

    /// Refuses to clone into a folder that exists.
    pub fn folder_exists(folder: &Path) -> Self {
        Self::with_parameters(
            RefusalCode::FolderExists,
            &[("folder", &folder.display().to_string())],
        )
    }

    /// Refuses to configure LFS over a file with changes nobody committed.
    ///
    /// # Arguments
    ///
    /// * `file` - The file's name, as `.gitattributes`.
    pub fn lfs_file_uncommitted(file: &str) -> Self {
        Self::with_parameters(RefusalCode::LfsFileUncommitted, &[("file", file)])
    }

    /// Refuses another storage for a repository whose storage is set.
    ///
    /// # Arguments
    ///
    /// * `storage` - The storage the repository uses.
    pub fn storage_fixed(storage: &str) -> Self {
        Self::with_parameters(RefusalCode::StorageFixed, &[("storage", storage)])
    }

    /// Refuses a storage for a repository that uses its site's LFS.
    pub fn site_lfs_fixed() -> Self {
        Self::with_parameters(RefusalCode::SiteLfsFixed, &[])
    }

    /// Refuses to configure a repository with no LFS without a storage.
    pub fn storage_not_chosen() -> Self {
        Self::with_parameters(RefusalCode::StorageNotChosen, &[])
    }

    /// Refuses a folder that is no clone of a repository of a site.
    pub fn repository_unknown() -> Self {
        Self::with_parameters(RefusalCode::RepositoryUnknown, &[])
    }

    /// Refuses a storage while a setting outside the clone's own
    /// configuration gives an LFS address.
    ///
    /// # Arguments
    ///
    /// * `key` - The setting's key, as `lfs.url`.
    /// * `scope` - The scope git reads it from, as `global`.
    pub fn lfs_setting_outside(key: &str, scope: &str) -> Self {
        Self::with_parameters(
            RefusalCode::LfsSettingOutside,
            &[("key", key), ("scope", scope)],
        )
    }

    /// Reports objects the site's branches use that are on no LFS server
    /// and missing from the clone, after a configure's push.
    ///
    /// # Arguments
    ///
    /// * `oids` - The missing objects' oids. The parameter `objects` names
    ///   the first three.
    pub fn lfs_objects_missing(oids: &[String]) -> Self {
        let first: Vec<&str> = oids.iter().take(3).map(String::as_str).collect();
        Self::with_parameters(
            RefusalCode::LfsObjectsMissing,
            &[
                ("count", &oids.len().to_string()),
                ("objects", &first.join(", ")),
            ],
        )
    }

    /// Refuses a tracked pattern that `.gitattributes` cannot hold.
    pub fn pattern_invalid(pattern: &str) -> Self {
        Self::with_parameters(RefusalCode::PatternInvalid, &[("pattern", pattern)])
    }

    /// Refuses a pattern to stop tracking that names no tracked pattern.
    pub fn pattern_unknown(pattern: &str) -> Self {
        Self::with_parameters(RefusalCode::PatternUnknown, &[("pattern", pattern)])
    }
}

impl Refusal {
    /// Refuses to start a second service beside a running one.
    ///
    /// # Arguments
    ///
    /// * `address` - The service's address, as `127.0.0.1:23245`.
    pub fn service_running(address: &str) -> Self {
        Self::with_parameters(RefusalCode::ServiceRunning, &[("address", address)])
    }

    /// Refuses to start the service when other programs hold its port and
    /// every spare port.
    ///
    /// # Arguments
    ///
    /// * `address` - The ports tried, as `127.0.0.1:23245, 23247, 23248`.
    pub fn service_port_taken(address: &str) -> Self {
        Self::with_parameters(RefusalCode::ServicePortTaken, &[("address", address)])
    }

    /// Refuses a request without the machine key.
    pub fn machine_key_missing() -> Self {
        Self::with_parameters(RefusalCode::MachineKeyMissing, &[])
    }

    /// Refuses a request with a key other than the machine key.
    pub fn machine_key_wrong() -> Self {
        Self::with_parameters(RefusalCode::MachineKeyWrong, &[])
    }

    /// Refuses a request that names another host.
    pub fn host_refused() -> Self {
        Self::with_parameters(RefusalCode::HostRefused, &[])
    }

    /// Refuses a transfer to a storage that cannot be reached.
    pub fn storage_unreachable(name: &str) -> Self {
        Self::with_parameters(RefusalCode::StorageUnreachable, &[("name", name)])
    }

    /// Refuses a transfer the storage refused.
    ///
    /// # Arguments
    ///
    /// * `status` - The storage's HTTP status.
    /// * `code` - The provider's S3 code, as `AccessDenied`.
    pub fn storage_refused(name: &str, status: u16, code: &str) -> Self {
        Self::with_parameters(
            RefusalCode::StorageRefused,
            &[
                ("name", name),
                ("status", &status.to_string()),
                ("code", code),
            ],
        )
    }

    /// Refuses a request to an SFTP storage whose connection failed to open.
    ///
    /// # Arguments
    ///
    /// * `host` - The storage's host.
    /// * `port` - The storage's port.
    /// * `message` - The SSH library's error, for a failure of no other kind.
    pub fn ssh_failed(
        name: &str,
        host: &str,
        port: u16,
        failure: &SshFailure,
        message: &str,
    ) -> Self {
        let named = |code| Self::with_parameters(code, &[("name", name), ("host", host)]);
        let shown_key = |code, key_type: &str, fingerprint: &str| {
            Self::with_parameters(
                code,
                &[
                    ("name", name),
                    ("host", host),
                    ("key_type", key_type),
                    ("fingerprint", fingerprint),
                ],
            )
        };
        match failure {
            SshFailure::HostKeyUnknown(shown) => shown_key(
                RefusalCode::SshHostKeyUnknown,
                &shown.key_type,
                &shown.fingerprint,
            ),
            SshFailure::HostKeyChanged(shown) => shown_key(
                RefusalCode::SshHostKeyChanged,
                &shown.key_type,
                &shown.fingerprint,
            ),
            SshFailure::PasswordRefused => named(RefusalCode::SshPasswordRefused),
            SshFailure::KeyRefused => named(RefusalCode::SshKeyRefused),
            SshFailure::KeyUnreadable => Self::ssh_key_unreadable(name),
            SshFailure::PassphraseMissing => {
                Self::with_parameters(RefusalCode::SshPassphraseMissing, &[("name", name)])
            }
            SshFailure::PassphraseWrong => {
                Self::with_parameters(RefusalCode::SshPassphraseWrong, &[("name", name)])
            }
            SshFailure::HostUnknown => named(RefusalCode::SshHostUnknown),
            SshFailure::HostUnreachable => Self::with_parameters(
                RefusalCode::SshHostUnreachable,
                &[("name", name), ("host", host), ("port", &port.to_string())],
            ),
            SshFailure::SubsystemMissing => named(RefusalCode::SshSftpMissing),
            SshFailure::TimedOut => named(RefusalCode::SshTimedOut),
            SshFailure::Other => Self::with_parameters(
                RefusalCode::SshFailed,
                &[("name", name), ("host", host), ("message", message)],
            ),
        }
    }

    /// Refuses an SFTP storage's key file that cannot be read or holds no
    /// private key.
    pub fn ssh_key_unreadable(name: &str) -> Self {
        Self::with_parameters(RefusalCode::SshKeyUnreadable, &[("name", name)])
    }

    /// Refuses a request an SFTP storage's server denied the account.
    pub fn sftp_permission_denied(name: &str) -> Self {
        Self::with_parameters(RefusalCode::SftpPermissionDenied, &[("name", name)])
    }

    /// Refuses a Google Drive storage in a build without the Google app's
    /// client.
    pub fn drive_client_missing() -> Self {
        Self::with_parameters(RefusalCode::DriveClientMissing, &[])
    }

    /// Refuses to add a Google Drive storage before its sign-in ended with a
    /// token.
    pub fn drive_sign_in_missing() -> Self {
        Self::with_parameters(RefusalCode::DriveSignInMissing, &[])
    }

    /// Refuses a request of a Google Drive storage whose refresh token
    /// Google refused.
    pub fn drive_sign_in_expired(name: &str) -> Self {
        Self::with_parameters(RefusalCode::DriveSignInExpired, &[("name", name)])
    }

    /// Refuses a new sign-in of a Google Drive storage with another account.
    ///
    /// # Arguments
    ///
    /// * `account` - The storage's account.
    /// * `signed` - The account the new sign-in named.
    pub fn drive_account_mismatch(name: &str, account: &str, signed: &str) -> Self {
        Self::with_parameters(
            RefusalCode::DriveAccountMismatch,
            &[("name", name), ("account", account), ("signed", signed)],
        )
    }

    /// Refuses a write to a Google Drive storage whose account is full.
    pub fn drive_quota_exceeded(name: &str) -> Self {
        Self::with_parameters(RefusalCode::DriveQuotaExceeded, &[("name", name)])
    }

    /// Refuses a request of a Google Drive storage whose folder is gone or
    /// in Drive's trash.
    pub fn drive_folder_missing(name: &str, folder: &str) -> Self {
        Self::with_parameters(
            RefusalCode::DriveFolderMissing,
            &[("name", name), ("folder", folder)],
        )
    }

    /// Refuses a transfer the storage answered in an unknown shape.
    pub fn storage_answer_invalid(name: &str) -> Self {
        Self::with_parameters(RefusalCode::StorageAnswerInvalid, &[("name", name)])
    }

    /// Refuses a prefix that is no two plain names.
    ///
    /// # Arguments
    ///
    /// * `prefix` - The prefix as a request, a `.lfsconfig` or the person
    ///   named it, `<account>/<repository>`.
    pub fn prefix_invalid(prefix: &str) -> Self {
        Self::with_parameters(RefusalCode::PrefixInvalid, &[("prefix", prefix)])
    }

    /// Refuses an LFS object id that is no 64 lowercase hex digits.
    pub fn oid_invalid(oid: &str) -> Self {
        Self::with_parameters(RefusalCode::OidInvalid, &[("oid", oid)])
    }

    /// Refuses a download of an object the storage lacks.
    pub fn object_missing(name: &str, oid: &str) -> Self {
        Self::with_parameters(RefusalCode::ObjectMissing, &[("name", name), ("oid", oid)])
    }

    /// Refuses the verification of an object stored with another size.
    ///
    /// # Arguments
    ///
    /// * `size` - The size the request names.
    /// * `stored` - The stored object's size.
    pub fn object_size_mismatch(oid: &str, size: u64, stored: u64) -> Self {
        Self::with_parameters(
            RefusalCode::ObjectSizeMismatch,
            &[
                ("oid", oid),
                ("size", &size.to_string()),
                ("stored", &stored.to_string()),
            ],
        )
    }

    /// Refuses an upload whose body is not the object's size.
    pub fn upload_length_mismatch(oid: &str, size: u64) -> Self {
        Self::with_parameters(
            RefusalCode::UploadLengthMismatch,
            &[("oid", oid), ("size", &size.to_string())],
        )
    }

    /// Refuses an upload whose body hashes to another oid.
    pub fn upload_hash_mismatch(oid: &str) -> Self {
        Self::with_parameters(RefusalCode::UploadHashMismatch, &[("oid", oid)])
    }

    /// Refuses a request body that is no batch request.
    pub fn batch_invalid() -> Self {
        Self::with_parameters(RefusalCode::BatchInvalid, &[])
    }

    /// Refuses a batch request that offers no `basic` transfer.
    ///
    /// # Arguments
    ///
    /// * `transfers` - The transfers the request offers, joined by commas.
    pub fn transfer_unsupported(transfers: &str) -> Self {
        Self::with_parameters(
            RefusalCode::TransferUnsupported,
            &[("transfers", transfers)],
        )
    }

    /// Refuses a batch request with a hash algorithm other than SHA-256.
    pub fn hash_algo_unsupported(hash_algo: &str) -> Self {
        Self::with_parameters(
            RefusalCode::HashAlgoUnsupported,
            &[("hash_algo", hash_algo)],
        )
    }

    /// Refuses a request while the service cannot read its configuration.
    pub fn service_config_unreadable() -> Self {
        Self::with_parameters(RefusalCode::ServiceConfigUnreadable, &[])
    }
}

impl Refusal {
    /// Refuses a registration of the service without a session of the
    /// system's service manager.
    ///
    /// # Arguments
    ///
    /// * `manager` - The service manager: `systemd` or `launchd`.
    pub fn service_manager_missing(manager: &str) -> Self {
        Self::with_parameters(RefusalCode::ServiceManagerMissing, &[("manager", manager)])
    }

    /// Refuses a request to Gluono's service while it does not answer.
    pub fn service_unreachable() -> Self {
        Self::with_parameters(RefusalCode::ServiceUnreachable, &[])
    }

    /// Refuses `gluono gui` when the window program is not beside `gluono`.
    pub fn window_program_missing(path: &Path) -> Self {
        Self::with_parameters(
            RefusalCode::WindowProgramMissing,
            &[("path", &path.display().to_string())],
        )
    }

    /// Reports a git command that failed.
    ///
    /// # Arguments
    ///
    /// * `command` - The git subcommand, as `push`.
    /// * `detail` - The last line git or its hooks printed, or empty.
    pub fn git_failed(command: &str, detail: &str) -> Self {
        Self::with_parameters(
            RefusalCode::GitFailed,
            &[("command", command), ("detail", detail)],
        )
    }

    /// Reports a program that is not installed or failed to run.
    pub fn program_unavailable(program: &str) -> Self {
        Self::with_parameters(RefusalCode::ProgramUnavailable, &[("program", program)])
    }

    /// Reports a request to a site that failed to reach it.
    pub fn site_unreachable(host: &str) -> Self {
        Self::with_parameters(RefusalCode::SiteUnreachable, &[("host", host)])
    }

    /// Reports a configuration file that could not be read or written.
    pub fn config_file_failed(file: &Path) -> Self {
        Self::with_file(RefusalCode::ConfigFileFailed, file)
    }

    /// Refuses an action the service does not have.
    pub fn action_unknown(action: &str) -> Self {
        Self::with_parameters(RefusalCode::ActionUnknown, &[("action", action)])
    }

    /// Refuses an action's parameters of a shape it does not take.
    pub fn action_invalid(action: &str) -> Self {
        Self::with_parameters(RefusalCode::ActionInvalid, &[("action", action)])
    }

    /// Refuses a change of start at login while the service is not
    /// registered.
    pub fn service_not_registered() -> Self {
        Self::with_parameters(RefusalCode::ServiceNotRegistered, &[])
    }

    /// Reports a clean that left objects of its plan unmoved.
    ///
    /// # Arguments
    ///
    /// * `name` - The storage's name.
    /// * `count` - The objects not moved.
    pub fn clean_incomplete(name: &str, count: usize) -> Self {
        Self::with_parameters(
            RefusalCode::CleanIncomplete,
            &[("name", name), ("count", &count.to_string())],
        )
    }
}

impl Refusal {
    /// Refuses a passphrase shorter than the rule's least.
    ///
    /// # Arguments
    ///
    /// * `count` - The fewest characters the rule takes.
    pub fn passphrase_too_short(count: usize) -> Self {
        Self::with_parameters(
            RefusalCode::PassphraseTooShort,
            &[("count", &count.to_string())],
        )
    }

    /// Refuses a passphrase without a lowercase letter.
    pub fn passphrase_lowercase_missing() -> Self {
        Self::with_parameters(RefusalCode::PassphraseLowercaseMissing, &[])
    }

    /// Refuses a passphrase without an uppercase letter.
    pub fn passphrase_uppercase_missing() -> Self {
        Self::with_parameters(RefusalCode::PassphraseUppercaseMissing, &[])
    }

    /// Refuses a passphrase without a digit.
    pub fn passphrase_digit_missing() -> Self {
        Self::with_parameters(RefusalCode::PassphraseDigitMissing, &[])
    }

    /// Refuses an export of a machine with no site and no storage.
    pub fn export_empty() -> Self {
        Self::with_parameters(RefusalCode::ExportEmpty, &[])
    }

    /// Refuses a passphrase that does not open the export.
    pub fn export_passphrase_wrong() -> Self {
        Self::with_parameters(RefusalCode::ExportPassphraseWrong, &[])
    }

    /// Refuses an export whose text or encrypted data is damaged.
    pub fn export_damaged() -> Self {
        Self::with_parameters(RefusalCode::ExportDamaged, &[])
    }

    /// Refuses a text that is no export of Gluono's.
    pub fn export_invalid() -> Self {
        Self::with_parameters(RefusalCode::ExportInvalid, &[])
    }
}

impl Refusal {
    /// Refuses an emptying of a trash that failed on some objects.
    ///
    /// # Arguments
    ///
    /// * `name` - The storage's name.
    /// * `count` - The objects not deleted.
    pub fn purge_incomplete(name: &str, count: usize) -> Self {
        Self::with_parameters(
            RefusalCode::PurgeIncomplete,
            &[("name", name), ("count", &count.to_string())],
        )
    }
}

/// A failure to read or write `config.json` or `secrets.json`.
#[derive(Debug, thiserror::Error)]
pub enum ConfigFileError {
    /// The file is of a shape this Gluono refuses.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The file could not be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The file could not be written.
    #[error("cannot write {}", .path.display())]
    Write {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The system gave no random bytes for a new machine key.
    #[error("cannot generate the machine key")]
    MachineKey(#[from] getrandom::Error),
}

/// A failure of a program that `system/` started.
#[derive(Debug, thiserror::Error)]
pub enum ProgramRunError {
    /// No program of that name is on the `PATH`.
    #[error("{program} is not installed")]
    NotInstalled {
        /// The program's name.
        program: String,
    },
    /// The program could not be started.
    #[error("cannot start {program}")]
    Start {
        /// The program's name.
        program: String,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The program's exit could not be waited for.
    #[error("cannot wait for {program}")]
    Wait {
        /// The program's name.
        program: String,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The program ran past its timeout and was stopped.
    #[error("{program} ran past its timeout")]
    TimedOut {
        /// The program's name.
        program: String,
    },
    /// The program exited with a failure status.
    #[error("{program} exited with status {code:?}")]
    Failed {
        /// The program's name.
        program: String,
        /// The exit code, or none when a signal ended the program.
        code: Option<i32>,
    },
    /// The program's output is not of the shape asked for.
    #[error("{program} printed an output of an unknown shape")]
    UnexpectedOutput {
        /// The program's name.
        program: String,
    },
}

/// A failure to register, change, read or remove the service's registration
/// with the system's service manager.
#[derive(Debug, thiserror::Error)]
pub enum ServiceRegistrationError {
    /// A refusal the person acts on.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The service manager's program failed.
    #[error(transparent)]
    Program(#[from] ProgramRunError),
    /// The registration was removed, and the service could not be stopped.
    #[error("cannot stop the service")]
    Stop(#[source] ProgramRunError),
    /// The registration's file could not be written or removed.
    #[error("cannot write or remove {}", .path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
}

/// A failure to read or apply the plan of `gluono init` or `gluono deinit`
/// for this account.
#[derive(Debug, thiserror::Error)]
pub enum AccountSetupError {
    /// A refusal the person acts on: a place or a text the platform cannot
    /// name.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The person's git configuration or Gluono's own file could not be read
    /// or written.
    #[error(transparent)]
    GitConfig(#[from] GitConfigFileError),
    /// The service's registration could not be read or written.
    #[error(transparent)]
    Registration(#[from] ServiceRegistrationError),
}

/// A failure to read or write the person's git configuration or Gluono's own.
#[derive(Debug, thiserror::Error)]
pub enum GitConfigFileError {
    /// The file could not be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The file could not be written or deleted.
    #[error("cannot write {}", .path.display())]
    Write {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
}

/// A failure of a request to a site.
#[derive(Debug, thiserror::Error)]
pub enum SiteRequestError {
    /// The site refused in a way the person acts on.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The site rejected the token the request carried.
    #[error("the site rejected the token")]
    TokenRejected,
    /// The site answered an OAuth request with an error code.
    #[error("the site answered the OAuth error {error}")]
    Oauth {
        /// The OAuth error code, as `unsupported_grant_type`.
        error: String,
    },
    /// The site answered with a status or a body of an unknown shape.
    #[error("the site answered status {status} with a body of an unknown shape")]
    UnexpectedAnswer {
        /// The HTTP status.
        status: u16,
    },
    /// The request did not reach the site, or its answer did not arrive.
    #[error("the request to the site failed")]
    Request(#[from] reqwest::Error),
}

/// A failure to read, refresh, store or drop a site's token.
#[derive(Debug, thiserror::Error)]
pub enum SiteTokenError {
    /// The site's sign-in expired, or the site refused in another way the
    /// person acts on.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// A request to the site failed.
    #[error(transparent)]
    Request(SiteRequestError),
    /// `config.json` or `secrets.json` could not be read or written.
    #[error(transparent)]
    Config(#[from] ConfigFileError),
    /// The lock of the configuration root could not be taken.
    #[error("cannot lock the configuration root")]
    Lock(#[source] io::Error),
    /// The async runtime of a refresh could not be started.
    #[error("cannot start the async runtime")]
    Runtime(#[source] io::Error),
}

impl From<SiteRequestError> for SiteTokenError {
    /// Lifts a refusal of the site to a refusal of the token.
    fn from(error: SiteRequestError) -> Self {
        match error {
            SiteRequestError::Refused(refusal) => Self::Refused(refusal),
            other => Self::Request(other),
        }
    }
}

/// A failure to choose a repository's local folder.
#[derive(Debug, thiserror::Error)]
pub enum LocalFolderError {
    /// The folder is not a clone of the repository.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// git failed to run in the folder.
    #[error(transparent)]
    Git(#[from] ProgramRunError),
    /// `config.json` could not be read or written.
    #[error(transparent)]
    Config(#[from] ConfigFileError),
    /// The lock of the configuration root could not be taken.
    #[error("cannot lock the configuration root")]
    Lock(#[source] io::Error),
}

/// A failure of a request to a storage.
#[derive(Debug, thiserror::Error)]
pub enum StorageRequestError {
    /// The storage has no object of that key.
    #[error("no object {key}")]
    ObjectMissing {
        /// The object's key.
        key: String,
    },
    /// The byte range starts past the object's end.
    #[error("the range starts past the end of {key}")]
    RangeInvalid {
        /// The object's key.
        key: String,
    },
    /// The provider returned an error status, with its S3 error code.
    #[error("the storage returned {status} {code}")]
    Provider {
        /// The HTTP status.
        status: u16,
        /// The S3 error code, as `AccessDenied`, or the status's reason when
        /// the answer has no body.
        code: String,
        /// The provider's message, empty when it sent none.
        message: String,
    },
    /// The provider returned an answer of a shape Gluono does not read.
    #[error("the storage returned an answer of an unknown shape")]
    AnswerInvalid,
    /// A directory storage's root does not exist or is no directory.
    #[error("the directory {} does not exist", .path.display())]
    RootMissing {
        /// The root.
        path: PathBuf,
    },
    /// The storage could not be reached, or a transfer to it failed.
    #[error("the request to the storage failed")]
    Transport(#[from] reqwest::Error),
    /// A file of a directory storage, or an object body, failed to read or
    /// write.
    #[error("an object's bytes failed to read or write")]
    Io(#[from] io::Error),
    /// The storage's kind has no signed address.
    #[error("the storage's kind has no signed address")]
    SigningUnsupported,
    /// A signed address's lifetime is zero or longer than SigV4 takes.
    #[error("a signed address lives from 1 second to 7 days")]
    LifetimeInvalid,
    /// The storage's configuration is refused.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The connection to an SFTP storage failed to open.
    #[error("the SSH connection to {host}:{port} failed: {failure:?} {message}")]
    SshFailed {
        /// The storage's host.
        host: String,
        /// The storage's port.
        port: u16,
        /// What failed.
        failure: SshFailure,
        /// The SSH library's error, empty when `failure` says it all.
        message: String,
    },
    /// An SFTP server returned a failure status.
    #[error("the SFTP server returned {name}: {message}")]
    SftpStatus {
        /// The status code.
        code: u32,
        /// The code's name, as `SSH_FX_PERMISSION_DENIED`.
        name: &'static str,
        /// The server's message.
        message: String,
    },
}

/// What failed when an SFTP storage's connection opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshFailure {
    /// The host shows a key that neither the storage nor `known_hosts`
    /// holds.
    HostKeyUnknown(Box<ShownHostKey>),
    /// The host shows a key other than the one the storage holds.
    HostKeyChanged(Box<ShownHostKey>),
    /// The server refused the password.
    PasswordRefused,
    /// The server refused the private key.
    KeyRefused,
    /// The key file holds no private key Gluono reads.
    KeyUnreadable,
    /// The private key has a passphrase, and none was given.
    PassphraseMissing,
    /// The private key's passphrase is wrong.
    PassphraseWrong,
    /// The host's name has no address.
    HostUnknown,
    /// No connection to the host's port opens.
    HostUnreachable,
    /// The server has no SFTP subsystem.
    SubsystemMissing,
    /// The connection did not open in time.
    TimedOut,
    /// Another failure, named by the SSH library's error.
    Other,
}

/// The key an SFTP storage's host shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownHostKey {
    /// The key's type, as `ssh-ed25519`.
    pub key_type: String,
    /// The key's SHA-256 fingerprint, as `SHA256:<Base64>`.
    pub fingerprint: String,
}

/// A failed request of git-lfs to the service: the refusal git-lfs prints,
/// and the storage's failure behind it.
#[derive(Debug, thiserror::Error)]
#[error("{refusal}")]
pub struct GitLfsRequestError {
    /// The refusal the answer's message words.
    pub refusal: Refusal,
    /// The storage's failure, for the log.
    #[source]
    pub cause: Option<StorageRequestError>,
}

impl GitLfsRequestError {
    /// Returns the failure of a storage's request, as the refusal of its
    /// kind: a missing object, a provider's refusal, an answer of an unknown
    /// shape, or a storage that cannot be reached.
    ///
    /// # Arguments
    ///
    /// * `name` - The storage's name.
    /// * `oid` - The object's oid, for a missing object.
    pub fn of_storage(name: &str, oid: &str, cause: StorageRequestError) -> Self {
        let refusal = match &cause {
            StorageRequestError::ObjectMissing { .. } => Refusal::object_missing(name, oid),
            StorageRequestError::Provider { status, code, .. } => {
                Refusal::storage_refused(name, *status, code)
            }
            StorageRequestError::AnswerInvalid
            | StorageRequestError::RangeInvalid { .. }
            | StorageRequestError::SigningUnsupported
            | StorageRequestError::LifetimeInvalid => Refusal::storage_answer_invalid(name),
            StorageRequestError::Refused(refusal) => refusal.clone(),
            StorageRequestError::SshFailed {
                host,
                port,
                failure,
                message,
            } => Refusal::ssh_failed(name, host, *port, failure, message),
            StorageRequestError::SftpStatus { code, .. }
                if *code == SFTP_STATUS_PERMISSION_DENIED =>
            {
                Refusal::sftp_permission_denied(name)
            }
            StorageRequestError::SftpStatus {
                code, name: status, ..
            } => Refusal::storage_refused(name, u16::try_from(*code).unwrap_or(u16::MAX), status),
            StorageRequestError::RootMissing { .. }
            | StorageRequestError::Transport(_)
            | StorageRequestError::Io(_) => Refusal::storage_unreachable(name),
        };
        Self {
            refusal,
            cause: Some(cause),
        }
    }
}

impl From<Refusal> for GitLfsRequestError {
    /// Returns the failure of a refusal with no storage's failure behind it.
    fn from(refusal: Refusal) -> Self {
        Self {
            refusal,
            cause: None,
        }
    }
}

/// A failure to start the service.
#[derive(Debug, thiserror::Error)]
pub enum ServiceStartError {
    /// This account's service runs already, or other programs hold every
    /// port the service can take.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The service's lock could not be taken for another reason.
    #[error("cannot take the lock {path}")]
    Lock {
        /// The lock file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The port the service moved to could not be recorded in `config.json`.
    #[error("cannot record the service's port")]
    Record(#[source] ConfigFileError),
    /// The port could not be bound for another reason.
    #[error("cannot listen on {address}")]
    Bind {
        /// The service's address.
        address: String,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The stop signal could not be installed.
    #[error("cannot install the stop signal")]
    Signal(#[source] io::Error),
}

/// A failed step of the test `storage add` runs on a storage.
#[derive(Debug, thiserror::Error)]
#[error("the storage check failed at {step}")]
pub struct StorageCheckError {
    /// The step: `put`, `stat`, `get` or `delete`.
    pub step: &'static str,
    /// The cause.
    #[source]
    pub source: StorageRequestError,
}

/// A failure to read what a repository's refs use, or to prepare its clean.
#[derive(Debug, thiserror::Error)]
pub enum UsageReadError {
    /// The repository's history cannot be trusted for a clean, or its fetch
    /// failed.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// git failed to run in the local clone.
    #[error(transparent)]
    Git(#[from] ProgramRunError),
}

/// A failure to move an object into the trash or back out of it.
#[derive(Debug, thiserror::Error)]
pub enum ObjectMoveError {
    /// A request to the storage failed at a step of the move.
    #[error("the {step} of {key} failed")]
    Request {
        /// The step: `stat`, `copy`, `check` or `delete`.
        step: &'static str,
        /// The key the step acted on.
        key: String,
        /// The cause.
        #[source]
        source: StorageRequestError,
    },
    /// The copy's size differs from the source's, and the source stays.
    #[error("the copy {key} has {found} bytes, the source {expected}")]
    CopyMismatch {
        /// The copy's key.
        key: String,
        /// The source's size.
        expected: u64,
        /// The copy's size.
        found: u64,
    },
    /// Neither the object nor its copy is in the storage.
    #[error(transparent)]
    Refused(#[from] Refusal),
}

/// A failure of a git command that reads or changes a repository.
#[derive(Debug, thiserror::Error)]
pub enum GitCommandError {
    /// git could not be run.
    #[error(transparent)]
    Run(#[from] ProgramRunError),
    /// git exited with a failure status.
    #[error("git {command} exited with status {code:?}")]
    Failed {
        /// The git subcommand, as `commit`.
        command: String,
        /// The exit code, or none when a signal ended git.
        code: Option<i32>,
        /// What git and its hooks printed, the standard output and then the
        /// standard error.
        output: String,
    },
}

/// A failure to read or configure a repository's LFS.
#[derive(Debug, thiserror::Error)]
pub enum RepositoryLfsError {
    /// The repository or the choice is refused.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// A git command failed.
    #[error(transparent)]
    Git(#[from] GitCommandError),
    /// A file of the repository or of its git directory could not be
    /// written or read.
    #[error("cannot write or read {}", .path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// A configure's first commit failed, and its files could not all be
    /// put back as they were before the run.
    #[error("{failure}, and putting the files back failed: {restore}")]
    NotRestored {
        /// The failure that stopped the run.
        #[source]
        failure: Box<RepositoryLfsError>,
        /// The failure of putting the files back.
        restore: Box<RepositoryLfsError>,
    },
}

/// A configure run that stopped, by the step that failed.
#[derive(Debug, thiserror::Error)]
pub enum LfsConfigureError {
    /// The first commit was refused or failed. The plan's files and their
    /// index entries are as before the run.
    #[error("the commit of the files failed")]
    Commit(#[source] RepositoryLfsError),
    /// A setting of the clone's own configuration could not be removed.
    /// The first commit stays when it was made.
    #[error("the removal of an LFS setting failed")]
    Settings {
        /// Whether the first commit was made.
        is_committed: bool,
        /// The cause.
        #[source]
        error: RepositoryLfsError,
    },
    /// The conversion failed. The first commit stays when it was made.
    #[error("the conversion failed")]
    Convert {
        /// Whether the first commit was made.
        is_committed: bool,
        /// The cause.
        #[source]
        error: RepositoryLfsError,
    },
    /// The push failed, and the commits stay.
    #[error("the push failed")]
    Push(#[source] RepositoryLfsError),
}

impl LfsConfigureError {
    /// Returns the failure that stopped the run.
    pub fn cause(&self) -> &RepositoryLfsError {
        match self {
            Self::Commit(error)
            | Self::Settings { error, .. }
            | Self::Convert { error, .. }
            | Self::Push(error) => error,
        }
    }

    /// Returns the failure that stopped the run, taken out of the step.
    pub fn into_cause(self) -> RepositoryLfsError {
        match self {
            Self::Commit(error)
            | Self::Settings { error, .. }
            | Self::Convert { error, .. }
            | Self::Push(error) => error,
        }
    }
}

/// A failure to clone a repository into a local folder.
#[derive(Debug, thiserror::Error)]
pub enum RepositoryCloneError {
    /// The parent folder is missing, or the clone's folder exists.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// git failed to clone.
    #[error(transparent)]
    Git(#[from] GitCommandError),
    /// The folder of a cancelled or failed clone could not be removed.
    #[error("cannot remove {}", .path.display())]
    Remove {
        /// The folder.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The record of a download that has not ended could not be written or
    /// removed.
    #[error("cannot write or remove {}", .path.display())]
    Record {
        /// The record's file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// `config.json` could not be read or written.
    #[error(transparent)]
    Config(#[from] ConfigFileError),
    /// The lock of the configuration root could not be taken.
    #[error("cannot lock the configuration root")]
    Lock(#[source] io::Error),
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[test]
    fn every_code_is_a_snake_case_word_listed_once() {
        let mut seen = Vec::new();
        for code in RefusalCode::ALL {
            let word = code.as_str();
            assert!(
                word.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{word}"
            );
            assert!(!seen.contains(&word), "{word} listed twice");
            seen.push(word);
        }
    }

    #[test]
    fn a_refusal_names_its_file() {
        let refusal = Refusal::config_file_invalid(Path::new("/scratch/config.json"), 3);
        assert_eq!(refusal.code(), RefusalCode::ConfigFileInvalid);
        assert_eq!(
            refusal.parameters(),
            &[
                ("file", "/scratch/config.json".to_owned()),
                ("line", "3".to_owned())
            ]
        );
        assert_eq!(refusal.to_string(), "refused: config_file_invalid");
    }
}

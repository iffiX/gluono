//! Linux: the roots under the XDG base directories, and the service as a
//! systemd user unit.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Child;

use crate::constants::{
    ENV_HOME, GLUONO_COMMAND, PLATFORM_LINUX_DIR_NAME, PLATFORM_LINUX_PROC_ROOT,
    PLATFORM_LINUX_PROCESS_STATUS, SERVICE_MANAGER_SYSTEMD, SERVICE_SYSTEMD_UNIT_DIR,
    SERVICE_SYSTEMD_UNIT_NAME, SERVICE_SYSTEMD_WANTS_DIR, SYSTEM_SHELL_PROGRAM,
    SYSTEM_SYSTEMCTL_PROGRAM,
};
use crate::errors::{ProgramRunError, Refusal, ServiceRegistrationError};
use crate::platforms::{
    Platform, PlatformEnvironment, QuitDelivery, Roots, ServiceRegistration, ServiceUnitPlace,
    ServiceUnitRenderer, unix,
};
use crate::system::{KillOperator, PackageManagerKind, SystemctlOperator};

/// Returns the effective user id in the text of `/proc/self/status`.
fn effective_user_id(status: &str) -> Option<u32> {
    let line = status.lines().find(|line| line.starts_with("Uid:"))?;
    line.split_whitespace().nth(2)?.parse().ok()
}

/// Returns the socket inodes of the kernel's TCP table `net/tcp` that
/// listen on a port of `127.0.0.1`. The table names an address as the hex
/// of its bytes read as a number of this machine, a port as its hex, and
/// the listening state as `0A`.
fn loopback_listener_inodes(table: &str, port: u16) -> Vec<u64> {
    let local = format!("{:08X}:{port:04X}", u32::from_ne_bytes([127, 0, 0, 1]));
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            match fields.as_slice() {
                [_, address, _, state, _, _, _, _, _, inode, ..]
                    if address.eq_ignore_ascii_case(&local) && *state == "0A" =>
                {
                    inode.parse().ok()
                }
                _ => None,
            }
        })
        .collect()
}

/// Returns each process of a process directory that holds one of the
/// sockets, with its command's name. A process whose files this account
/// cannot read is passed by.
fn socket_holders(proc_root: &Path, inodes: &[u64]) -> Vec<(u32, String)> {
    let links: Vec<String> = inodes
        .iter()
        .map(|inode| format!("socket:[{inode}]"))
        .collect();
    let Ok(entries) = fs::read_dir(proc_root) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let process = entry.file_name().to_str()?.parse().ok()?;
            let is_holder = fs::read_dir(entry.path().join("fd"))
                .ok()?
                .filter_map(Result::ok)
                .filter_map(|file| fs::read_link(file.path()).ok())
                .any(|target| links.iter().any(|link| target.as_os_str() == link.as_str()));
            if !is_holder {
                return None;
            }
            let command = fs::read_to_string(entry.path().join("comm")).ok()?;
            Some((process, command.trim_end().to_owned()))
        })
        .collect()
}

/// Returns each of the files that a process of a process directory holds
/// open, by the links of its `fd`. A process whose files this account
/// cannot read is passed by: a process of another account is not one that
/// writes this account's files. A process directory that cannot be read
/// counts every file as open.
fn open_files_of(proc_root: &Path, files: &[PathBuf]) -> BTreeSet<PathBuf> {
    let Ok(entries) = fs::read_dir(proc_root) else {
        return files.iter().cloned().collect();
    };
    let mut open = BTreeSet::new();
    for entry in entries.filter_map(Result::ok) {
        let is_process = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.bytes().all(|byte| byte.is_ascii_digit()));
        let Some(descriptors) = is_process
            .then(|| fs::read_dir(entry.path().join("fd")).ok())
            .flatten()
        else {
            continue;
        };
        for target in descriptors
            .filter_map(Result::ok)
            .filter_map(|file| fs::read_link(file.path()).ok())
        {
            if let Some(file) = files.iter().find(|file| **file == target) {
                open.insert(file.clone());
            }
        }
    }
    open
}

/// Returns the real user id of a process of the process directory, from
/// the `Uid:` line of its `status`, or `None` when it cannot be read.
fn user_id_of(process_directory: &Path) -> Option<u32> {
    let status = fs::read_to_string(process_directory.join("status")).ok()?;
    status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// Linux.
#[derive(Debug, Clone)]
pub struct LinuxPlatform {
    environment: PlatformEnvironment,
    systemctl: SystemctlOperator,
    proc_root: PathBuf,
    kill: KillOperator,
}

impl LinuxPlatform {
    /// Returns Linux with the environment's values.
    pub fn new(environment: PlatformEnvironment) -> Self {
        Self {
            environment,
            systemctl: SystemctlOperator::new(SYSTEM_SYSTEMCTL_PROGRAM),
            proc_root: PathBuf::from(PLATFORM_LINUX_PROC_ROOT),
            kill: KillOperator::new(SYSTEM_SHELL_PROGRAM),
        }
    }

    /// Returns an absolute XDG directory, or the home directory's default
    /// for it.
    fn xdg_base(&self, xdg_home: Option<&PathBuf>, default: &[&str]) -> Result<PathBuf, Refusal> {
        match xdg_home.filter(|path| path.is_absolute()) {
            Some(path) => Ok(path.clone()),
            None => {
                let home = self
                    .environment
                    .home
                    .as_ref()
                    .ok_or_else(|| Refusal::home_unknown(ENV_HOME))?;
                Ok(default
                    .iter()
                    .fold(home.clone(), |path, part| path.join(part)))
            }
        }
    }

    /// Returns `<base>/gluono`, the base being an absolute XDG directory or
    /// the home directory's default for it.
    fn xdg_root(&self, xdg_home: Option<&PathBuf>, default: &[&str]) -> Result<PathBuf, Refusal> {
        Ok(self
            .xdg_base(xdg_home, default)?
            .join(PLATFORM_LINUX_DIR_NAME))
    }

    /// Returns the path of the systemd user unit.
    fn unit_path(&self) -> Result<PathBuf, Refusal> {
        let base = self.xdg_base(self.environment.xdg_config_home.as_ref(), &[".config"])?;
        Ok(SERVICE_SYSTEMD_UNIT_DIR
            .iter()
            .fold(base, |path, part| path.join(part))
            .join(SERVICE_SYSTEMD_UNIT_NAME))
    }

    /// Refuses when the account's service manager does not run.
    fn check_session(&self) -> Result<(), ServiceRegistrationError> {
        if self.systemctl.has_user_session()? {
            Ok(())
        } else {
            Err(Refusal::service_manager_missing(SERVICE_MANAGER_SYSTEMD).into())
        }
    }
}

impl Platform for LinuxPlatform {
    fn roots(&self) -> Result<Roots, Refusal> {
        let environment = &self.environment;
        Ok(Roots {
            config_root: self.xdg_root(environment.xdg_config_home.as_ref(), &[".config"])?,
            state_root: self.xdg_root(environment.xdg_state_home.as_ref(), &[".local", "state"])?,
            cache_root: self.xdg_root(environment.xdg_cache_home.as_ref(), &[".cache"])?,
        })
    }

    fn create_owner_only(&self, path: &Path) -> io::Result<File> {
        unix::create_owner_only(path)
    }

    fn package_managers(&self) -> &'static [PackageManagerKind] {
        &[
            PackageManagerKind::Apt,
            PackageManagerKind::Dnf,
            PackageManagerKind::Pacman,
            PackageManagerKind::Zypper,
        ]
    }

    fn is_sudo_needed(&self) -> bool {
        let status = fs::read_to_string(PLATFORM_LINUX_PROCESS_STATUS).unwrap_or_default();
        effective_user_id(&status) != Some(0)
    }

    fn git_path_text(&self, path: &Path) -> Option<String> {
        unix::git_path_text(path)
    }

    fn service_unit_place(&self) -> Result<ServiceUnitPlace, Refusal> {
        Ok(ServiceUnitPlace::File(self.unit_path()?))
    }

    fn render_service_unit(&self, program: &Path) -> Result<String, Refusal> {
        let program = unix::program_text(program)?;
        Ok(ServiceUnitRenderer::Systemd { program }.render())
    }

    fn service_unit_text(&self) -> Result<Option<String>, ServiceRegistrationError> {
        unix::read_unit(&self.unit_path()?)
    }

    fn start_at_login_place(&self) -> Result<String, ServiceRegistrationError> {
        let unit = self.unit_path()?;
        let directory = unit.parent().unwrap_or(&unit);
        Ok(directory
            .join(SERVICE_SYSTEMD_WANTS_DIR)
            .join(SERVICE_SYSTEMD_UNIT_NAME)
            .display()
            .to_string())
    }

    fn service_registration(&self) -> Result<ServiceRegistration, ServiceRegistrationError> {
        if !self.unit_path()?.is_file() {
            return Ok(ServiceRegistration::absent());
        }
        self.check_session()?;
        Ok(ServiceRegistration {
            is_registered: true,
            is_start_at_login: self.systemctl.is_enabled(SERVICE_SYSTEMD_UNIT_NAME)?,
        })
    }

    fn register_service(&self, unit: &str) -> Result<(), ServiceRegistrationError> {
        let path = self.unit_path()?;
        self.check_session()?;
        unix::write_unit(&path, unit)?;
        self.systemctl.daemon_reload()?;
        Ok(())
    }

    fn unregister_service(&self, _service_port: u16) -> Result<(), ServiceRegistrationError> {
        let path = self.unit_path()?;
        if !path.is_file() {
            return Ok(());
        }
        self.check_session()?;
        let stopped = self.systemctl.stop(SERVICE_SYSTEMD_UNIT_NAME);
        self.systemctl.disable(SERVICE_SYSTEMD_UNIT_NAME)?;
        unix::remove_unit(&path)?;
        self.systemctl.daemon_reload()?;
        stopped.map_err(ServiceRegistrationError::Stop)
    }

    fn set_service_start_at_login(
        &self,
        is_start_at_login: bool,
    ) -> Result<(), ServiceRegistrationError> {
        self.check_session()?;
        if is_start_at_login {
            self.systemctl.enable(SERVICE_SYSTEMD_UNIT_NAME)?;
        } else {
            self.systemctl.disable(SERVICE_SYSTEMD_UNIT_NAME)?;
        }
        Ok(())
    }

    fn start_service(&self) -> Result<bool, ServiceRegistrationError> {
        if !self.unit_path()?.is_file() {
            return Ok(false);
        }
        self.check_session()?;
        self.systemctl.start(SERVICE_SYSTEMD_UNIT_NAME)?;
        Ok(true)
    }

    fn check_service_manager(&self) -> Result<(), ServiceRegistrationError> {
        self.check_session()
    }

    fn stop_service_process(&self, port: u16) -> Result<(), ProgramRunError> {
        // A table that cannot be read names no listener.
        let table = fs::read_to_string(self.proc_root.join("net").join("tcp")).unwrap_or_default();
        let inodes = loopback_listener_inodes(&table, port);
        if inodes.is_empty() {
            return Ok(());
        }
        let own_user = user_id_of(&self.proc_root.join("self"));
        for (process, command) in socket_holders(&self.proc_root, &inodes) {
            let user = user_id_of(&self.proc_root.join(process.to_string()));
            if command == GLUONO_COMMAND && user.is_some() && user == own_user {
                self.kill.terminate(process)?;
            }
        }
        Ok(())
    }

    fn request_quit(&self, process: u32) -> QuitDelivery {
        unix::request_quit(&self.kill, process)
    }

    fn open_files(&self, files: &[PathBuf]) -> BTreeSet<PathBuf> {
        open_files_of(&self.proc_root, files)
    }

    fn start_detached(
        &self,
        program: &Path,
        arguments: &[&OsStr],
        environment: &[(&str, &OsStr)],
    ) -> Result<Child, ProgramRunError> {
        unix::start_detached(program, arguments, environment)
    }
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
    use crate::errors::RefusalCode;

    /// A fake `systemctl --user` with its state in files of a directory.
    /// `no_session` makes it report no service manager, `enabled` and
    /// `active` are the unit's state, and `calls` lists every call.
    const FAKE_SYSTEMCTL: &str = r#"#!/bin/sh
state="$(dirname "$0")"
echo "$*" >> "$state/calls"
[ "$1" = "--user" ] || exit 2
shift
case "$1" in
  is-system-running)
    if [ -e "$state/no_session" ]; then echo offline; exit 1; fi
    echo degraded; exit 1 ;;
  daemon-reload) ;;
  enable) touch "$state/enabled" ;;
  disable) rm -f "$state/enabled" ;;
  is-enabled)
    if [ -e "$state/enabled" ]; then echo enabled; else echo disabled; exit 1; fi ;;
  start) touch "$state/active" ;;
  stop)
    if [ -e "$state/stop_fails" ]; then exit 1; fi
    rm -f "$state/active" ;;
  *) exit 3 ;;
esac
"#;

    /// A fake shell that lists its call in `calls`.
    const FAKE_SHELL: &str = r#"#!/bin/sh
echo "sh $*" >> "$(dirname "$0")/calls"
"#;

    /// A Linux platform whose home is in the scratch directory and whose
    /// systemctl is the fake, in `<scratch>/fake`.
    fn platform_of(scratch: &Path) -> LinuxPlatform {
        let fake = scratch.join("fake");
        fs::create_dir_all(&fake).unwrap();
        let program = fake.join("systemctl");
        write_program(&program, FAKE_SYSTEMCTL);
        let shell = fake.join("sh");
        write_program(&shell, FAKE_SHELL);
        LinuxPlatform {
            environment: PlatformEnvironment {
                home: Some(scratch.join("home")),
                ..PlatformEnvironment::default()
            },
            systemctl: SystemctlOperator::new(program.to_str().unwrap()),
            proc_root: scratch.join("proc"),
            kill: KillOperator::new(shell.to_str().unwrap()),
        }
    }

    /// Writes a program and waits until it can run. A test thread that starts
    /// a process while the file is open for writing leaves it open in that
    /// process until its exec, and Linux refuses to run it meanwhile.
    fn write_program(path: &Path, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        fs::write(path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        let started = std::time::Instant::now();
        loop {
            match std::process::Command::new(path).arg("probe").status() {
                Err(error)
                    if error.kind() == io::ErrorKind::ExecutableFileBusy
                        && started.elapsed() < std::time::Duration::from_secs(10) =>
                {
                    std::thread::yield_now();
                }
                result => {
                    result.unwrap();
                    break;
                }
            }
        }
        fs::remove_file(path.with_file_name("calls")).unwrap();
    }

    fn calls(scratch: &Path) -> Vec<String> {
        fs::read_to_string(scratch.join("fake").join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn the_roots_follow_the_home_directory() {
        let scratch = tempfile::tempdir().unwrap();
        let home = scratch.path().join("home");
        let platform = LinuxPlatform::new(PlatformEnvironment {
            home: Some(home.clone()),
            ..PlatformEnvironment::default()
        });
        let roots = platform.roots().unwrap();
        assert_eq!(roots.config_root, home.join(".config/gluono"));
        assert_eq!(roots.state_root, home.join(".local/state/gluono"));
        assert_eq!(roots.cache_root, home.join(".cache/gluono"));
    }

    #[test]
    fn the_roots_follow_absolute_xdg_directories() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = LinuxPlatform::new(PlatformEnvironment {
            home: Some(scratch.path().join("home")),
            xdg_config_home: Some(scratch.path().join("config")),
            xdg_state_home: Some(scratch.path().join("state")),
            xdg_cache_home: Some(PathBuf::from("relative/cache")),
            ..PlatformEnvironment::default()
        });
        let roots = platform.roots().unwrap();
        assert_eq!(roots.config_root, scratch.path().join("config/gluono"));
        assert_eq!(roots.state_root, scratch.path().join("state/gluono"));
        assert_eq!(roots.cache_root, scratch.path().join("home/.cache/gluono"));
        assert_eq!(
            platform.service_unit_place().unwrap(),
            ServiceUnitPlace::File(scratch.path().join("config/systemd/user/gluono.service"))
        );
    }

    #[test]
    fn the_effective_user_id_is_the_second_of_four() {
        let status = "Name:\tgluono\nUmask:\t0002\nUid:\t1000\t0\t1000\t1000\nGid:\t1000\n";
        assert_eq!(effective_user_id(status), Some(0));
        assert_eq!(effective_user_id("Name:\tgluono\n"), None);
    }

    #[test]
    fn no_home_is_refused() {
        let platform = LinuxPlatform::new(PlatformEnvironment::default());
        let refusal = platform.roots().unwrap_err();
        assert_eq!(refusal.code(), RefusalCode::HomeUnknown);
        assert_eq!(refusal.parameters(), &[("variable", "HOME".to_owned())]);
    }

    #[test]
    fn a_unit_is_registered_turned_on_and_off_read_back_and_removed_twice() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        let unit_path = scratch
            .path()
            .join("home/.config/systemd/user/gluono.service");
        assert_eq!(
            platform.service_registration().unwrap(),
            ServiceRegistration::absent()
        );
        assert!(!platform.start_service().unwrap());
        let unit = platform
            .render_service_unit(Path::new("/opt/gluono/gluono"))
            .unwrap();
        platform.register_service(&unit).unwrap();
        assert_eq!(fs::read_to_string(&unit_path).unwrap(), unit);
        platform.set_service_start_at_login(true).unwrap();
        assert!(platform.start_service().unwrap());
        assert!(scratch.path().join("fake/active").exists());
        assert_eq!(
            platform.service_registration().unwrap(),
            ServiceRegistration {
                is_registered: true,
                is_start_at_login: true,
            }
        );
        platform.set_service_start_at_login(false).unwrap();
        assert!(!platform.service_registration().unwrap().is_start_at_login);
        platform.unregister_service(23245).unwrap();
        assert!(!unit_path.exists());
        assert!(!scratch.path().join("fake/active").exists());
        let before = calls(scratch.path()).len();
        platform.unregister_service(23245).unwrap();
        assert_eq!(calls(scratch.path()).len(), before);
        assert_eq!(
            calls(scratch.path()),
            [
                "--user is-system-running",
                "--user daemon-reload",
                "--user is-system-running",
                "--user enable gluono.service",
                "--user is-system-running",
                "--user start gluono.service",
                "--user is-system-running",
                "--user is-enabled gluono.service",
                "--user is-system-running",
                "--user disable gluono.service",
                "--user is-system-running",
                "--user is-enabled gluono.service",
                "--user is-system-running",
                "--user stop gluono.service",
                "--user disable gluono.service",
                "--user daemon-reload",
            ]
        );
    }

    #[test]
    fn a_service_that_cannot_be_stopped_still_loses_its_unit() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        let unit = platform
            .render_service_unit(Path::new("/opt/gluono/gluono"))
            .unwrap();
        platform.register_service(&unit).unwrap();
        platform.set_service_start_at_login(true).unwrap();
        fs::write(scratch.path().join("fake").join("stop_fails"), "").unwrap();
        let error = platform.unregister_service(23245).unwrap_err();
        assert!(
            matches!(error, ServiceRegistrationError::Stop(_)),
            "{error:?}"
        );
        assert_eq!(
            platform.service_registration().unwrap(),
            ServiceRegistration::absent()
        );
        assert!(!scratch.path().join("fake").join("enabled").exists());
    }

    #[test]
    fn no_user_session_is_refused_and_writes_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        fs::write(scratch.path().join("fake/no_session"), "").unwrap();
        let unit = platform
            .render_service_unit(Path::new("/opt/gluono/gluono"))
            .unwrap();
        let error = platform.register_service(&unit).unwrap_err();
        let ServiceRegistrationError::Refused(refusal) = error else {
            panic!("{error:?}");
        };
        assert_eq!(refusal.code(), RefusalCode::ServiceManagerMissing);
        assert_eq!(refusal.parameters(), &[("manager", "systemd".to_owned())]);
        assert!(!scratch.path().join("home/.config").exists());
        assert_eq!(calls(scratch.path()), ["--user is-system-running"]);
    }

    #[test]
    fn no_systemctl_is_no_user_session() {
        let scratch = tempfile::tempdir().unwrap();
        let mut platform = platform_of(scratch.path());
        platform.systemctl = SystemctlOperator::new("gluono-test-no-such-systemctl");
        let error = platform.set_service_start_at_login(true).unwrap_err();
        assert!(
            matches!(&error, ServiceRegistrationError::Refused(refusal)
                if refusal.code() == RefusalCode::ServiceManagerMissing),
            "{error:?}"
        );
    }

    /// The kernel's TCP table with a listener on `127.0.0.1:23245` (inode
    /// 777), a connection to it (778), one on every address (779), one on
    /// `127.0.0.1:23299` (780) and the second listener on 23245 (888).
    const TCP_TABLE: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:5ACD 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 777 1 0000000000000000 100 0 0 10 0
   1: 0100007F:5ACD 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 778 1 0000000000000000 20 4 30 10 -1
   2: 00000000:5ACD 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 779 1 0000000000000000 100 0 0 10 0
   3: 0100007F:5B03 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 780 1 0000000000000000 100 0 0 10 0
   4: 0100007F:5ACD 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 888 1 0000000000000000 100 0 0 10 0
";

    /// The `status` of a process of a user, as Linux writes its first lines.
    fn status_of(user: u32) -> String {
        format!("Name:\tgluono\nState:\tS (sleeping)\nUid:\t{user}\t{user}\t{user}\t{user}\n")
    }

    /// Writes a process of the fake process directory: its command, one open
    /// socket, and the status of the user 1000.
    fn fake_process(proc_root: &Path, process: u32, command: &str, inode: u64) {
        let directory = proc_root.join(process.to_string());
        fs::create_dir_all(directory.join("fd")).unwrap();
        fs::write(directory.join("comm"), format!("{command}\n")).unwrap();
        fs::write(directory.join("status"), status_of(1000)).unwrap();
        std::os::unix::fs::symlink(format!("socket:[{inode}]"), directory.join("fd").join("3"))
            .unwrap();
    }

    #[test]
    fn the_loopback_listeners_are_read_from_the_tcp_table() {
        if cfg!(target_endian = "big") {
            return;
        }
        assert_eq!(loopback_listener_inodes(TCP_TABLE, 23245), vec![777, 888]);
        assert_eq!(loopback_listener_inodes(TCP_TABLE, 23299), vec![780]);
        assert!(loopback_listener_inodes(TCP_TABLE, 1).is_empty());
    }

    #[test]
    fn only_a_gluono_that_listens_on_the_port_is_ended() {
        if cfg!(target_endian = "big") {
            return;
        }
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        let proc_root = scratch.path().join("proc");
        fs::create_dir_all(proc_root.join("net")).unwrap();
        fs::write(proc_root.join("net").join("tcp"), TCP_TABLE).unwrap();
        fake_process(&proc_root, 4242, "gluono", 777);
        fake_process(&proc_root, 4343, "other", 888);
        fake_process(&proc_root, 4444, "gluono", 778);
        fake_process(&proc_root, 4545, "gluono", 780);
        fs::create_dir_all(proc_root.join("self")).unwrap();
        fs::write(proc_root.join("self").join("status"), status_of(1000)).unwrap();
        platform.stop_service_process(23245).unwrap();
        let shell = scratch.path().join("fake").join("sh");
        assert_eq!(
            calls(scratch.path()),
            [format!("sh -c kill -TERM \"$1\" {} 4242", shell.display())]
        );
    }

    #[test]
    fn a_gluono_of_another_account_on_the_port_is_left_running() {
        if cfg!(target_endian = "big") {
            return;
        }
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        let proc_root = scratch.path().join("proc");
        fs::create_dir_all(proc_root.join("net")).unwrap();
        fs::write(proc_root.join("net").join("tcp"), TCP_TABLE).unwrap();
        fake_process(&proc_root, 4242, "gluono", 777);
        fs::create_dir_all(proc_root.join("self")).unwrap();
        fs::write(proc_root.join("self").join("status"), status_of(1001)).unwrap();
        platform.stop_service_process(23245).unwrap();
        assert!(calls(scratch.path()).is_empty());
    }

    #[test]
    fn no_listener_ends_nothing() {
        let scratch = tempfile::tempdir().unwrap();
        let platform = platform_of(scratch.path());
        platform.stop_service_process(23245).unwrap();
        assert!(calls(scratch.path()).is_empty());
    }
}

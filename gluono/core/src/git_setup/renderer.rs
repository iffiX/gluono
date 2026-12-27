//! Renders Gluono's own git configuration file from the sites and the
//! service's ports: the LFS filter, the credential helper of each address,
//! git-lfs's wait for the service, the service's own address in place of
//! the one repositories name, and the HTTPS addresses in place of each
//! site's SSH addresses.

use std::fmt::Write;

use crate::config::{ServicePorts, Site};
use crate::constants::{
    ENV_DEV_ROOT, GIT_SETUP_HELPER_SUBCOMMAND, GIT_SETUP_LFS_ACTIVITY_TIMEOUT_SECONDS,
    GIT_SETUP_SSH_USER, SERVICE_HOST,
};

/// Returns the service's address as git's credential configuration names
/// it, as `http://127.0.0.1:23245`.
pub fn service_url(service_port: u16) -> String {
    format!("http://{SERVICE_HOST}:{service_port}")
}

/// Returns a site's address as git's credential configuration names it, as
/// `https://github.com`.
pub fn site_url(host: &str) -> String {
    format!("https://{host}")
}

/// Returns every address Gluono's helper serves for the sites and the port
/// this account's service listens on: the service's, then the host of each
/// site that git uses once.
pub fn credential_urls(sites: &[Site], service_port: u16) -> Vec<String> {
    urls_of(&git_hosts(sites), service_port)
}

/// Returns the settings that give one of Gluono's own git runs Gluono's
/// credential helper for every site's HTTPS address, whether git uses the
/// site's sign-in or not: an empty helper, then the helper, for each host
/// once, as `(key, value)`.
///
/// # Arguments
///
/// * `helper_command` - The command of [`helper_command`].
pub fn site_helper_settings(sites: &[Site], helper_command: &str) -> Vec<(String, String)> {
    let mut settings = Vec::new();
    for host in unique_hosts(sites.iter()) {
        let key = format!("credential.{}.helper", site_url(&host));
        settings.push((key.clone(), String::new()));
        settings.push((key, helper_command.to_owned()));
    }
    settings
}

/// Returns the command git runs as Gluono's credential helper, as git's
/// shell reads it. The program is named by its absolute path. Under `--dev`
/// the command sets `GLUONO_DEV_ROOT` first.
///
/// # Arguments
///
/// * `program` - The absolute path of the program `gluono`, as git's
///   configuration names a path.
/// * `dev_root` - The `--dev` root, as git's configuration names a path, or
///   `None` for an installed Gluono.
pub fn helper_command(program: &str, dev_root: Option<&str>) -> String {
    let program = shell_escape(program);
    match dev_root {
        Some(dev_root) => format!(
            "!{ENV_DEV_ROOT}={} {program} --dev {GIT_SETUP_HELPER_SUBCOMMAND}",
            shell_escape(dev_root)
        ),
        None => format!("{program} {GIT_SETUP_HELPER_SUBCOMMAND}"),
    }
}

/// Returns a value as git's configuration file writes it. A backslash and a
/// double quote are escaped, and a value with a comment character is put in
/// double quotes.
pub fn config_value(value: &str) -> String {
    let escaped = value.replace('\\', r"\\").replace('"', "\\\"");
    if value.contains(['#', ';']) {
        format!("\"{escaped}\"")
    } else {
        escaped
    }
}

/// Returns the hosts of the sites, each once, in the sites' order.
fn unique_hosts<'a>(sites: impl Iterator<Item = &'a Site>) -> Vec<String> {
    let mut hosts: Vec<String> = Vec::new();
    for site in sites {
        if !hosts.contains(&site.host) {
            hosts.push(site.host.clone());
        }
    }
    hosts
}

/// Returns the hosts of the sites whose sign-in git uses, each once, in the
/// sites' order: the one place that decides which sites Gluono's file
/// names.
fn git_hosts(sites: &[Site]) -> Vec<String> {
    unique_hosts(sites.iter().filter(|site| site.is_used_by_git))
}

/// Returns the service's address, then each host's.
fn urls_of(hosts: &[String], service_port: u16) -> Vec<String> {
    let mut urls = vec![service_url(service_port)];
    urls.extend(hosts.iter().map(|host| site_url(host)));
    urls
}

/// Returns a text with a backslash before every ASCII character that a POSIX
/// shell reads as more than itself.
fn shell_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() && !c.is_ascii_alphanumeric() && !"/._-+:,@%".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// Returns a subsection's name in double quotes, as a section header writes
/// it.
fn config_subsection(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', r"\\").replace('"', "\\\""))
}

/// The renderer of Gluono's own git configuration file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitConfigRenderer {
    site_hosts: Vec<String>,
    helper_command: String,
    service_ports: ServicePorts,
}

impl GitConfigRenderer {
    /// Returns the renderer of the file for the sites, the helper and the
    /// service's ports.
    ///
    /// # Arguments
    ///
    /// * `sites` - The sites of the configuration document. Two sites of one
    ///   host give one host, and a site whose sign-in git does not use gives
    ///   none.
    /// * `helper_command` - The command of [`helper_command`].
    /// * `service_ports` - The port repositories name and this account's
    ///   own. The file rewrites the first to the second when they differ.
    pub fn new(sites: &[Site], helper_command: String, service_ports: ServicePorts) -> Self {
        Self {
            site_hosts: git_hosts(sites),
            helper_command,
            service_ports,
        }
    }

    /// Returns every address Gluono's helper serves: the service's, then
    /// each site's.
    pub fn credential_urls(&self) -> Vec<String> {
        urls_of(&self.site_hosts, self.service_ports.own)
    }

    /// Returns the file's text.
    pub fn render(&self) -> String {
        let mut text = String::from(
            "# Gluono's git configuration. Gluono rewrites this file, \
             and `gluono deinit` deletes it.\n\
             [filter \"lfs\"]\n\
             \tclean = git-lfs clean -- %f\n\
             \tsmudge = git-lfs smudge -- %f\n\
             \tprocess = git-lfs filter-process\n\
             \trequired = true\n",
        );
        let helper = config_value(&self.helper_command);
        for url in self.credential_urls() {
            // Writing to a String does not fail.
            let _ = write!(
                text,
                "[credential {}]\n\thelper =\n\thelper = {helper}\n",
                config_subsection(&url)
            );
        }
        // Writing to a String does not fail.
        let _ = write!(
            text,
            "[lfs {}]\n\tactivitytimeout = {GIT_SETUP_LFS_ACTIVITY_TIMEOUT_SECONDS}\n",
            config_subsection(&service_url(self.service_ports.own))
        );
        if self.service_ports.is_moved() {
            // Writing to a String does not fail.
            let _ = write!(
                text,
                "[url {}]\n\tinsteadOf = {}\n",
                config_subsection(&format!("{}/", service_url(self.service_ports.own))),
                config_value(&format!("{}/", service_url(self.service_ports.named))),
            );
        }
        for host in &self.site_hosts {
            // Writing to a String does not fail.
            let _ = write!(
                text,
                "[url {}]\n\tinsteadOf = {}\n\tinsteadOf = {}\n",
                config_subsection(&format!("{}/", site_url(host))),
                config_value(&format!("{GIT_SETUP_SSH_USER}@{host}:")),
                config_value(&format!("ssh://{GIT_SETUP_SSH_USER}@{host}/")),
            );
        }
        text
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
    use crate::config::SiteKind;

    const HEAD: &str = "# Gluono's git configuration. Gluono rewrites this file, \
                        and `gluono deinit` deletes it.\n\
                        [filter \"lfs\"]\n\
                        \tclean = git-lfs clean -- %f\n\
                        \tsmudge = git-lfs smudge -- %f\n\
                        \tprocess = git-lfs filter-process\n\
                        \trequired = true\n";

    fn site(host: &str, account: &str) -> Site {
        Site {
            kind: SiteKind::Github,
            host: host.to_owned(),
            account: account.to_owned(),
            scopes: None,
            is_used_by_git: true,
        }
    }

    fn renderer(sites: &[Site]) -> GitConfigRenderer {
        GitConfigRenderer::new(
            sites,
            helper_command("/usr/local/bin/gluono", None),
            ServicePorts::unmoved(23245),
        )
    }

    #[test]
    fn a_site_git_does_not_use_gives_no_line_and_its_settings_still_give_the_helper() {
        let off = Site {
            is_used_by_git: false,
            ..site("github.com", "sample")
        };
        let on = site("git.example.org", "other");
        let text = renderer(&[off.clone(), on.clone()]).render();
        assert!(!text.contains("github.com"), "{text}");
        assert!(
            text.contains("[credential \"https://git.example.org\"]"),
            "{text}"
        );
        assert!(
            text.contains("\tinsteadOf = git@git.example.org:\n"),
            "{text}"
        );
        assert_eq!(
            renderer(std::slice::from_ref(&off)).render(),
            renderer(&[]).render()
        );
        assert_eq!(
            credential_urls(&[off.clone(), on.clone()], 23245),
            ["http://127.0.0.1:23245", "https://git.example.org"]
        );
        let helper = helper_command("/usr/bin/gluono", None);
        assert_eq!(
            site_helper_settings(&[off, on], &helper),
            [
                (
                    "credential.https://github.com.helper".to_owned(),
                    String::new()
                ),
                (
                    "credential.https://github.com.helper".to_owned(),
                    helper.clone()
                ),
                (
                    "credential.https://git.example.org.helper".to_owned(),
                    String::new()
                ),
                (
                    "credential.https://git.example.org.helper".to_owned(),
                    helper
                ),
            ]
        );
    }

    #[test]
    fn no_site_gives_the_filter_and_the_service_alone() {
        assert_eq!(
            renderer(&[]).render(),
            format!(
                "{HEAD}[credential \"http://127.0.0.1:23245\"]\n\
                 \thelper =\n\thelper = /usr/local/bin/gluono credential\n\
                 [lfs \"http://127.0.0.1:23245\"]\n\
                 \tactivitytimeout = 300\n"
            )
        );
    }

    #[test]
    fn one_site_adds_its_credential_and_its_ssh_addresses() {
        assert_eq!(
            renderer(&[site("github.com", "sample-account")]).render(),
            format!(
                "{HEAD}[credential \"http://127.0.0.1:23245\"]\n\
                 \thelper =\n\thelper = /usr/local/bin/gluono credential\n\
                 [credential \"https://github.com\"]\n\
                 \thelper =\n\thelper = /usr/local/bin/gluono credential\n\
                 [lfs \"http://127.0.0.1:23245\"]\n\
                 \tactivitytimeout = 300\n\
                 [url \"https://github.com/\"]\n\
                 \tinsteadOf = git@github.com:\n\
                 \tinsteadOf = ssh://git@github.com/\n"
            )
        );
    }

    #[test]
    fn two_sites_give_two_hosts_in_their_order_and_one_host_once() {
        let renderer = renderer(&[
            site("github.com", "sample-account"),
            site("git.example.org", "sample-account"),
            site("github.com", "second-account"),
        ]);
        assert_eq!(
            renderer.credential_urls(),
            [
                "http://127.0.0.1:23245",
                "https://github.com",
                "https://git.example.org"
            ]
        );
        let text = renderer.render();
        assert_eq!(
            text.matches("[credential \"https://github.com\"]").count(),
            1
        );
        assert_eq!(text.matches("[url \"https://github.com/\"]").count(), 1);
        let example = text.find("[url \"https://git.example.org/\"]").unwrap();
        assert!(text.find("[url \"https://github.com/\"]").unwrap() < example);
        assert!(text[example..].contains("\tinsteadOf = git@git.example.org:\n"));
        assert_eq!(text.matches("\thelper =\n").count(), 3);
        assert_eq!(text.matches("[lfs ").count(), 1);
    }

    #[test]
    fn git_lfs_waits_longer_for_the_service_s_own_address_alone() {
        let text = renderer(&[site("github.com", "sample-account")]).render();
        assert_eq!(text.matches("activitytimeout").count(), 1);
        assert!(text.contains("[lfs \"http://127.0.0.1:23245\"]\n\tactivitytimeout = 300\n"));
        assert!(!text.contains("[lfs]"));
        assert!(!text.contains("[lfs \"https://"));
    }

    #[test]
    fn a_moved_service_gets_its_credential_and_the_rewrite_of_the_named_address() {
        let ports = ServicePorts {
            named: 23245,
            own: 23247,
        };
        let renderer = GitConfigRenderer::new(
            &[site("github.com", "sample-account")],
            helper_command("/usr/local/bin/gluono", None),
            ports,
        );
        assert_eq!(
            renderer.credential_urls(),
            ["http://127.0.0.1:23247", "https://github.com"]
        );
        assert_eq!(
            renderer.render(),
            format!(
                "{HEAD}[credential \"http://127.0.0.1:23247\"]\n\
                 \thelper =\n\thelper = /usr/local/bin/gluono credential\n\
                 [credential \"https://github.com\"]\n\
                 \thelper =\n\thelper = /usr/local/bin/gluono credential\n\
                 [lfs \"http://127.0.0.1:23247\"]\n\
                 \tactivitytimeout = 300\n\
                 [url \"http://127.0.0.1:23247/\"]\n\
                 \tinsteadOf = http://127.0.0.1:23245/\n\
                 [url \"https://github.com/\"]\n\
                 \tinsteadOf = git@github.com:\n\
                 \tinsteadOf = ssh://git@github.com/\n"
            )
        );
        assert!(!renderer.render().contains("23245\"]"));
    }

    #[test]
    fn a_path_with_a_space_and_other_characters_is_escaped_for_the_shell() {
        assert_eq!(
            helper_command("/home/sample/my tools/gluono", None),
            r"/home/sample/my\ tools/gluono credential"
        );
        assert_eq!(
            helper_command("C:/Program Files (x86)/Gluono/gluono.exe", None),
            r"C:/Program\ Files\ \(x86\)/Gluono/gluono.exe credential"
        );
        assert_eq!(
            helper_command("/opt/样例/it's/gluono", None),
            r"/opt/样例/it\'s/gluono credential"
        );
    }

    #[test]
    fn the_dev_helper_sets_the_dev_root() {
        assert_eq!(
            helper_command("/src/target/gluono", Some("/src/gluono_dev_root")),
            "!GLUONO_DEV_ROOT=/src/gluono_dev_root /src/target/gluono --dev credential"
        );
    }

    #[test]
    fn a_value_is_escaped_for_the_configuration_file() {
        assert_eq!(
            config_value(r"/a\ b/gluono credential"),
            r"/a\\ b/gluono credential"
        );
        assert_eq!(config_value(r"/a/\#b/gluono"), r#""/a/\\#b/gluono""#);
        assert_eq!(config_value("say \"x\""), r#"say \"x\""#);
    }
}

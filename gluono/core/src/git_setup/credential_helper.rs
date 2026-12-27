//! git's credential helper protocol. For the service's address the helper
//! returns the machine key, and for a site's host the site's token, both
//! from the secrets file. For any other address it returns nothing.

use std::io::{self, Write};

use crate::config::{Secret, SiteToken};
use crate::constants::{GIT_SETUP_SERVICE_USERNAME, SERVICE_HOST};

/// What git asks a credential helper: the attributes of git's protocol that
/// the helper reads. Every other attribute is ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitCredentialRequest {
    /// `protocol`, as `https`.
    pub protocol: Option<String>,
    /// `host`, with its port when the address names one, as `127.0.0.1:23245`.
    pub host: Option<String>,
    /// `username`, when the address names one.
    pub username: Option<String>,
    /// `password`, which git sends with `erase`: the credential it found
    /// rejected.
    pub password: Option<Secret>,
}

impl GitCredentialRequest {
    /// Returns the request of git's input: one `key=value` line per
    /// attribute, in any order, up to an empty line or the end.
    pub fn parse(input: &str) -> Self {
        let mut request = Self::default();
        for line in input.lines() {
            if line.is_empty() {
                break;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = Some(value.to_owned());
            match key {
                "protocol" => request.protocol = value,
                "host" => request.host = value,
                "username" => request.username = value,
                "password" => request.password = value.map(Secret::new),
                _ => {}
            }
        }
        request
    }
}

/// A user name and a password for git. Its `Debug` masks the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCredential {
    /// The user name.
    pub username: String,
    /// The machine key or a site's token.
    pub password: Secret,
}

impl GitCredential {
    /// Writes the credential as git's protocol reads it, to git alone.
    ///
    /// # Errors
    ///
    /// Returns the [`io::Error`] of the write.
    pub fn write_to(&self, output: &mut dyn Write) -> io::Result<()> {
        write!(
            output,
            "username={}\npassword={}\n",
            self.username,
            self.password.expose()
        )
    }
}

/// The credential helper of the service's address and of each site's host.
#[derive(Debug, Clone)]
pub struct GitCredentialHelper {
    machine_key: Secret,
    site_tokens: Vec<SiteToken>,
    git_users: Vec<(String, String)>,
    service_port: u16,
}

impl GitCredentialHelper {
    /// Returns the helper of the secrets file's keys and tokens.
    ///
    /// # Arguments
    ///
    /// * `service_port` - The port of the service whose address gets the
    ///   machine key.
    pub fn new(machine_key: Secret, site_tokens: Vec<SiteToken>, service_port: u16) -> Self {
        Self {
            machine_key,
            site_tokens,
            git_users: Vec::new(),
            service_port,
        }
    }

    /// Returns the helper with the user name git signs in to each host
    /// with. A host it names no user name for gets the account's name.
    ///
    /// # Arguments
    ///
    /// * `git_users` - Each host and its user name, as `gitlab.com` and
    ///   `oauth2`.
    #[must_use]
    pub fn with_git_users(mut self, git_users: Vec<(String, String)>) -> Self {
        self.git_users = git_users;
        self
    }

    /// Returns the credential for git's `get`, or `None` for an address that
    /// is neither the service's nor a site's.
    pub fn get(&self, request: &GitCredentialRequest) -> Option<GitCredential> {
        let host = request.host.as_deref()?;
        match request.protocol.as_deref()? {
            "http" if host == format!("{SERVICE_HOST}:{}", self.service_port) => {
                Some(GitCredential {
                    username: GIT_SETUP_SERVICE_USERNAME.to_owned(),
                    password: self.machine_key.clone(),
                })
            }
            "https" => {
                let user_of = |token: &SiteToken| {
                    self.git_users
                        .iter()
                        .find(|(user_host, _)| user_host.eq_ignore_ascii_case(&token.host))
                        .map_or(token.account.clone(), |(_, user)| user.clone())
                };
                let token = self.site_tokens.iter().find(|token| {
                    token.host.eq_ignore_ascii_case(host)
                        && request.username.as_ref().is_none_or(|username| {
                            *username == token.account || *username == user_of(token)
                        })
                })?;
                Some(GitCredential {
                    username: user_of(token),
                    password: token.token.clone(),
                })
            }
            _ => None,
        }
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

    fn helper() -> GitCredentialHelper {
        GitCredentialHelper::new(
            Secret::new("machine-key-sample".to_owned()),
            vec![
                SiteToken {
                    host: "github.com".to_owned(),
                    account: "sample-account".to_owned(),
                    token: Secret::new("token-sample-one".to_owned()),
                    refresh_token: None,
                    expires_at: None,
                },
                SiteToken {
                    host: "github.com".to_owned(),
                    account: "second-account".to_owned(),
                    token: Secret::new("token-sample-two".to_owned()),
                    refresh_token: None,
                    expires_at: None,
                },
            ],
            23245,
        )
    }

    fn answer(input: &str) -> Option<String> {
        let credential = helper().get(&GitCredentialRequest::parse(input))?;
        let mut output = Vec::new();
        credential.write_to(&mut output).unwrap();
        Some(String::from_utf8(output).unwrap())
    }

    #[test]
    fn the_service_s_address_gets_the_machine_key() {
        assert_eq!(
            answer("protocol=http\nhost=127.0.0.1:23245\n\n").unwrap(),
            "username=gluono\npassword=machine-key-sample\n"
        );
    }

    #[test]
    fn another_port_or_scheme_of_loopback_gets_nothing() {
        assert_eq!(answer("protocol=http\nhost=127.0.0.1:47399\n\n"), None);
        assert_eq!(answer("protocol=http\nhost=127.0.0.1\n\n"), None);
        assert_eq!(answer("protocol=https\nhost=127.0.0.1:23245\n\n"), None);
        assert_eq!(answer("protocol=http\nhost=localhost:23245\n\n"), None);
    }

    #[test]
    fn a_site_s_host_gets_its_token() {
        assert_eq!(
            answer("protocol=https\nhost=github.com\n").unwrap(),
            "username=sample-account\npassword=token-sample-one\n"
        );
        assert_eq!(
            answer("protocol=https\nhost=GitHub.com\nusername=second-account\n").unwrap(),
            "username=second-account\npassword=token-sample-two\n"
        );
        assert_eq!(
            answer("protocol=https\nhost=github.com\nusername=nobody\n"),
            None
        );
    }

    #[test]
    fn a_host_with_a_user_name_of_its_own_gets_it() {
        let helper = GitCredentialHelper::new(
            Secret::new("machine-key-sample".to_owned()),
            vec![SiteToken {
                host: "gitlab.com".to_owned(),
                account: "sample-account".to_owned(),
                token: Secret::new("token-sample-three".to_owned()),
                refresh_token: None,
                expires_at: None,
            }],
            23245,
        )
        .with_git_users(vec![("gitlab.com".to_owned(), "oauth2".to_owned())]);
        for input in [
            "protocol=https\nhost=gitlab.com\n",
            "protocol=https\nhost=gitlab.com\nusername=oauth2\n",
            "protocol=https\nhost=gitlab.com\nusername=sample-account\n",
        ] {
            let credential = helper.get(&GitCredentialRequest::parse(input)).unwrap();
            assert_eq!(credential.username, "oauth2", "{input}");
            assert_eq!(credential.password.expose(), "token-sample-three");
        }
        assert_eq!(
            helper.get(&GitCredentialRequest::parse(
                "protocol=https\nhost=gitlab.com\nusername=nobody\n"
            )),
            None
        );
    }

    #[test]
    fn a_host_with_a_port_or_another_host_gets_nothing() {
        assert_eq!(answer("protocol=https\nhost=github.com:8443\n"), None);
        assert_eq!(answer("protocol=https\nhost=gitlab.com\n"), None);
        assert_eq!(answer("protocol=http\nhost=github.com\n"), None);
        assert_eq!(answer("host=github.com\n"), None);
        assert_eq!(answer(""), None);
    }

    #[test]
    fn fields_come_in_any_order_and_unknown_ones_are_ignored() {
        let input = "capability[]=authtype\nwwwauth[]=Basic realm=\"x\"\npath=s/lab/e1\n\
                     host=127.0.0.1:23245\nnot a field\nprotocol=http\n\nprotocol=https\n";
        assert_eq!(
            GitCredentialRequest::parse(input),
            GitCredentialRequest {
                protocol: Some("http".to_owned()),
                host: Some("127.0.0.1:23245".to_owned()),
                username: None,
                password: None,
            }
        );
        assert!(
            answer(input)
                .unwrap()
                .ends_with("password=machine-key-sample\n")
        );
    }

    #[test]
    fn no_secret_appears_in_a_debug() {
        let credential = helper()
            .get(&GitCredentialRequest::parse(
                "protocol=https\nhost=github.com\n",
            ))
            .unwrap();
        let erased = GitCredentialRequest::parse(
            "protocol=https\nhost=github.com\npassword=token-sample-one\n",
        );
        assert_eq!(
            erased.password.as_ref().map(Secret::expose),
            Some("token-sample-one")
        );
        let texts = [
            format!("{credential:?}"),
            format!("{:?}", helper()),
            format!("{erased:?}"),
        ];
        for text in &texts {
            for value in ["machine-key-sample", "token-sample-one", "token-sample-two"] {
                assert!(!text.contains(value), "{value} in {text}");
            }
        }
    }
}

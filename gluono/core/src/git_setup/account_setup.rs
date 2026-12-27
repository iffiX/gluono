//! What `gluono init` sets up for this account and `gluono deinit` removes:
//! Gluono's own git configuration file, the include of it in the person's
//! global file, the service's registration and its start at login. It
//! reads what each place holds now and returns the plan, and it applies a
//! plan. The command line and the service both read and apply through it.

use std::path::{Path, PathBuf};

use crate::config::{ServicePorts, Site};
use crate::errors::{AccountSetupError, Refusal, RefusalCode, ServiceRegistrationError};
use crate::git_setup::setup_plan::{
    PlanChange, PlanLine, PlanLineKind, PlanTarget, file_change, start_at_login_word,
};
use crate::git_setup::{
    GitConfigRenderer, GitConfigRewriter, IncludeState, include_state, init_bytes, remove_include,
};
use crate::platforms::{Platform, ServiceRegistration};

/// Returns the lines of the service's start at login an init changes: the
/// setting added to a new registration, or the one it had and the one it
/// gets when they differ.
///
/// # Arguments
///
/// * `registration` - The registration as the service manager reads it now.
/// * `is_start_at_login` - The setting of `config.json`.
pub fn start_at_login_lines(
    registration: ServiceRegistration,
    is_start_at_login: bool,
) -> Vec<PlanLine> {
    let added = PlanLine::new(PlanLineKind::Added, start_at_login_word(is_start_at_login));
    if !registration.is_registered {
        return vec![added];
    }
    if registration.is_start_at_login == is_start_at_login {
        return Vec::new();
    }
    vec![
        PlanLine::new(
            PlanLineKind::Removed,
            start_at_login_word(registration.is_start_at_login),
        ),
        added,
    ]
}

/// Returns a file's bytes as text, empty for a file that does not exist.
/// Bytes that are no UTF-8 are replaced.
fn text_of(bytes: Option<&[u8]>) -> String {
    bytes
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .unwrap_or_default()
}

/// Returns a path as a plan names a place.
fn place_of(path: &Path) -> String {
    path.display().to_string()
}

/// Adds a change to a plan when it has a line.
fn push_change(changes: &mut Vec<PlanChange>, change: PlanChange) {
    if !change.lines.is_empty() {
        changes.push(change);
    }
}

/// The plan of `gluono init` for this account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitPlan {
    /// Whether this account is set up: the person's git configuration
    /// includes Gluono's file and, on a system with a service manager, the
    /// service is registered. The window and the command line require an
    /// init of an account that is not set up, by this rule alone. A set-up
    /// account can still have changes, such as the lines an older Gluono
    /// wrote in its own files.
    pub is_set_up: bool,
    /// The places the init changes: the person's file, Gluono's file, the
    /// registration and the start at login, each with a line to change.
    pub changes: Vec<PlanChange>,
    /// The refusal of an account with no session of its service manager,
    /// which gets no registration, or `None`.
    pub no_manager: Option<Refusal>,
    rendered: String,
    unit: Option<String>,
    is_start_at_login: bool,
}

impl InitPlan {
    /// Returns whether an init has a line to change.
    pub fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }

    /// Returns whether the plan changes a place of the target.
    pub fn has(&self, target: PlanTarget) -> bool {
        self.changes.iter().any(|change| change.target == target)
    }
}

/// The plan of `gluono deinit` for this account: each place it changes,
/// with the lines it removes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeinitPlan {
    /// The places: the person's file, Gluono's file, the registration and
    /// the start at login, each with a line to remove.
    pub changes: Vec<PlanChange>,
}

/// What `gluono init` sets up for this account.
#[derive(Debug, Clone)]
pub struct AccountSetup {
    /// Gluono's own file, the person's file and the helper's command.
    pub rewriter: GitConfigRewriter,
    /// The program the service's registration starts, or `None` under
    /// `--dev`, which registers nothing.
    pub program: Option<PathBuf>,
}

impl AccountSetup {
    /// Reads what each place holds now and returns what an init changes.
    ///
    /// # Arguments
    ///
    /// * `platform` - The service manager.
    /// * `sites` - The sites of `config.json`, which Gluono's file names.
    /// * `service_ports` - The port repositories name and this account's own.
    /// * `is_start_at_login` - The start at login of `config.json`.
    ///
    /// # Errors
    ///
    /// * [`AccountSetupError::GitConfig`] when a git configuration file
    ///   cannot be read.
    /// * [`AccountSetupError::Refused`] with the code `home_unknown` or
    ///   `path_not_unicode` when the registration's place or text cannot be
    ///   named.
    /// * [`AccountSetupError::Registration`] when the registration cannot be
    ///   read.
    pub fn read_init_plan(
        &self,
        platform: &dyn Platform,
        sites: &[Site],
        service_ports: ServicePorts,
        is_start_at_login: bool,
    ) -> Result<InitPlan, AccountSetupError> {
        let applier = &self.rewriter.applier;
        let section = applier.include_section();
        let rendered =
            GitConfigRenderer::new(sites, self.rewriter.helper_command.clone(), service_ports)
                .render();
        let person = applier.read_person_config()?;
        let gluono = applier.read_gluono_config()?;
        let mut changes = Vec::new();
        if let Some(written) = init_bytes(person.as_deref(), section) {
            push_change(
                &mut changes,
                file_change(
                    place_of(applier.person_config()),
                    PlanTarget::PersonConfig,
                    &text_of(person.as_deref()),
                    &text_of(Some(&written)),
                ),
            );
        }
        push_change(
            &mut changes,
            file_change(
                place_of(applier.gluono_config()),
                PlanTarget::GluonoConfig,
                &text_of(gluono.as_deref()),
                &rendered,
            ),
        );
        let is_included = include_state(person.as_deref(), section) != IncludeState::Missing;
        let mut plan = InitPlan {
            is_set_up: is_included,
            changes,
            no_manager: None,
            rendered,
            unit: None,
            is_start_at_login,
        };
        let Some(program) = &self.program else {
            return Ok(plan);
        };
        match platform.check_service_manager() {
            Ok(()) => {}
            Err(ServiceRegistrationError::Refused(refusal))
                if refusal.code() == RefusalCode::ServiceManagerMissing =>
            {
                plan.no_manager = Some(refusal);
                return Ok(plan);
            }
            Err(error) => return Err(error.into()),
        }
        let place = platform.service_unit_place()?;
        let unit = platform.render_service_unit(program)?;
        let current = platform.service_unit_text()?;
        let registration = platform.service_registration()?;
        push_change(
            &mut plan.changes,
            file_change(
                place.text(),
                PlanTarget::Registration,
                current.as_deref().unwrap_or_default(),
                &unit,
            ),
        );
        let lines = start_at_login_lines(registration, is_start_at_login);
        if !lines.is_empty() {
            plan.changes.push(PlanChange {
                place: platform.start_at_login_place()?,
                target: PlanTarget::StartAtLogin,
                lines,
            });
        }
        plan.is_set_up = is_included && registration.is_registered;
        plan.unit = Some(unit);
        Ok(plan)
    }

    /// Applies an init's plan: Gluono's file and the include when either
    /// changes, then the registration, then the start at login, each when
    /// the plan changes it. It starts no service.
    ///
    /// # Errors
    ///
    /// * [`AccountSetupError::GitConfig`] when a git configuration file
    ///   cannot be read or written.
    /// * [`AccountSetupError::Registration`] when the registration or its
    ///   start at login cannot be written.
    pub fn apply_init(
        &self,
        platform: &dyn Platform,
        plan: &InitPlan,
    ) -> Result<(), AccountSetupError> {
        if plan.has(PlanTarget::PersonConfig) || plan.has(PlanTarget::GluonoConfig) {
            self.rewriter.applier.init(&plan.rendered)?;
        }
        if let (true, Some(unit)) = (plan.has(PlanTarget::Registration), &plan.unit) {
            platform.register_service(unit)?;
        }
        if plan.has(PlanTarget::StartAtLogin) {
            platform.set_service_start_at_login(plan.is_start_at_login)?;
        }
        Ok(())
    }

    /// Reads what each place holds now and returns what a deinit removes.
    ///
    /// # Arguments
    ///
    /// * `platform` - The service manager.
    /// * `registration` - The registration as the service manager reads it,
    ///   or `None` under `--dev` or when it cannot be reached.
    ///
    /// # Errors
    ///
    /// * [`AccountSetupError::GitConfig`] when a git configuration file
    ///   cannot be read.
    /// * [`AccountSetupError::Refused`] with the code `home_unknown` when
    ///   the registration's place cannot be named.
    /// * [`AccountSetupError::Registration`] when the registration cannot be
    ///   read.
    pub fn read_deinit_plan(
        &self,
        platform: &dyn Platform,
        registration: Option<ServiceRegistration>,
    ) -> Result<DeinitPlan, AccountSetupError> {
        let applier = &self.rewriter.applier;
        let mut changes = Vec::new();
        if let Some(person) = applier.read_person_config()? {
            let kept = remove_include(&person, applier.include_section());
            push_change(
                &mut changes,
                file_change(
                    place_of(applier.person_config()),
                    PlanTarget::PersonConfig,
                    &text_of(Some(&person)),
                    &text_of(kept.as_deref()),
                ),
            );
        }
        let gluono = applier.read_gluono_config()?;
        push_change(
            &mut changes,
            file_change(
                place_of(applier.gluono_config()),
                PlanTarget::GluonoConfig,
                &text_of(gluono.as_deref()),
                "",
            ),
        );
        let Some(registration) = registration.filter(|found| found.is_registered) else {
            return Ok(DeinitPlan { changes });
        };
        let place = platform.service_unit_place()?;
        let current = platform.service_unit_text()?;
        push_change(
            &mut changes,
            file_change(
                place.text(),
                PlanTarget::Registration,
                current.as_deref().unwrap_or_default(),
                "",
            ),
        );
        if registration.is_start_at_login {
            changes.push(PlanChange {
                place: platform.start_at_login_place()?,
                target: PlanTarget::StartAtLogin,
                lines: vec![PlanLine::new(
                    PlanLineKind::Removed,
                    start_at_login_word(true),
                )],
            });
        }
        Ok(DeinitPlan { changes })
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
    use std::fs;

    use super::*;

    use crate::config::SiteKind;
    use crate::config::UnknownFields;
    use crate::git_setup::{GitConfigApplier, helper_command};
    use crate::platforms::{self, PlatformEnvironment};

    /// A dev account in a scratch directory: the person's file and Gluono's
    /// file side by side, and no registration.
    fn dev_setup(scratch: &Path) -> AccountSetup {
        let person = scratch.join("gitconfig");
        let gluono = scratch.join("gluono.gitconfig");
        let gluono_text = path_text(&gluono);
        AccountSetup {
            rewriter: GitConfigRewriter {
                applier: GitConfigApplier::new(person, gluono, &gluono_text),
                helper_command: helper_command("/usr/bin/gluono", None),
            },
            program: None,
        }
    }

    /// Returns a path as git's configuration names it, with forward
    /// slashes.
    fn path_text(path: &Path) -> String {
        path.display().to_string().replace('\\', "/")
    }

    fn sites() -> Vec<Site> {
        vec![Site {
            kind: SiteKind::Github,
            host: "github.com".to_owned(),
            account: "sample".to_owned(),
            scopes: None,
            is_used_by_git: true,
            unknown_fields: UnknownFields::default(),
        }]
    }

    /// Returns each place of a plan with its lines as `-text` and `+text`.
    fn signed(changes: &[PlanChange]) -> Vec<(String, Vec<String>)> {
        changes
            .iter()
            .map(|change| {
                let lines = change
                    .lines
                    .iter()
                    .map(|line| match line.kind {
                        PlanLineKind::Removed => format!("-{}", line.text),
                        PlanLineKind::Added => format!("+{}", line.text),
                    })
                    .collect();
                (change.place.clone(), lines)
            })
            .collect()
    }

    #[test]
    fn a_new_registration_adds_its_start_at_login_and_a_registered_one_changes_it() {
        let absent = ServiceRegistration::absent();
        let on = ServiceRegistration {
            is_registered: true,
            is_start_at_login: true,
        };
        let added = |text: &str| PlanLine::new(PlanLineKind::Added, text);
        let removed = |text: &str| PlanLine::new(PlanLineKind::Removed, text);
        assert_eq!(start_at_login_lines(absent, true), [added("enabled")]);
        assert_eq!(start_at_login_lines(absent, false), [added("disabled")]);
        assert!(start_at_login_lines(on, true).is_empty());
        assert_eq!(
            start_at_login_lines(on, false),
            [removed("enabled"), added("disabled")]
        );
    }

    #[test]
    fn an_init_plan_is_what_the_init_writes_and_a_second_plan_is_empty() {
        let scratch = tempfile::tempdir().unwrap();
        let setup = dev_setup(scratch.path());
        let person = scratch.path().join("gitconfig");
        fs::write(&person, "[user]\n\tname = Sample\n").unwrap();
        let platform = platforms::current(PlatformEnvironment::default());
        let ports = ServicePorts::unmoved(23246);
        let plan = setup
            .read_init_plan(platform.as_ref(), &sites(), ports, false)
            .unwrap();
        assert!(!plan.is_set_up);
        assert!(plan.has_changes());
        assert!(plan.no_manager.is_none());
        let places = signed(&plan.changes);
        assert_eq!(places.len(), 2);
        assert_eq!(places[0].0, person.display().to_string());
        let gluono = scratch.path().join("gluono.gitconfig");
        let section: Vec<String> = crate::git_setup::include_section(&path_text(&gluono))
            .lines()
            .map(|line| format!("+{line}"))
            .collect();
        assert_eq!(places[0].1[0], "+");
        assert_eq!(places[0].1[1..], section);
        assert_eq!(places[1].0, gluono.display().to_string());
        assert!(places[1].1.iter().all(|line| line.starts_with('+')));
        assert!(
            places[1]
                .1
                .contains(&"+[credential \"https://github.com\"]".to_owned())
        );
        setup.apply_init(platform.as_ref(), &plan).unwrap();
        let written: Vec<String> = fs::read_to_string(&gluono)
            .unwrap()
            .lines()
            .map(|line| format!("+{line}"))
            .collect();
        assert_eq!(places[1].1, written);
        assert_eq!(
            fs::read_to_string(&person).unwrap(),
            format!(
                "[user]\n\tname = Sample\n\n[include]\n\tpath = \"{}\"\n",
                path_text(&gluono)
            )
        );
        let again = setup
            .read_init_plan(platform.as_ref(), &sites(), ports, false)
            .unwrap();
        assert!(again.is_set_up);
        assert!(!again.has_changes(), "{:?}", again.changes);
    }

    #[test]
    fn an_older_file_shows_the_lines_that_change_alone() {
        let scratch = tempfile::tempdir().unwrap();
        let setup = dev_setup(scratch.path());
        let platform = platforms::current(PlatformEnvironment::default());
        let ports = ServicePorts::unmoved(23246);
        let plan = setup
            .read_init_plan(platform.as_ref(), &sites(), ports, false)
            .unwrap();
        setup.apply_init(platform.as_ref(), &plan).unwrap();
        let gluono = scratch.path().join("gluono.gitconfig");
        let text = fs::read_to_string(&gluono).unwrap();
        let older = format!("`gluono {}`", "uninstall");
        fs::write(&gluono, text.replace("`gluono deinit`", &older)).unwrap();
        let plan = setup
            .read_init_plan(platform.as_ref(), &sites(), ports, false)
            .unwrap();
        assert!(plan.is_set_up);
        assert!(plan.has_changes());
        let places = signed(&plan.changes);
        assert_eq!(places.len(), 1);
        assert_eq!(places[0].1.len(), 2);
        assert!(places[0].1[0].starts_with('-') && places[0].1[0].contains("uninstall"));
        assert!(places[0].1[1].starts_with('+') && places[0].1[1].contains("deinit"));
    }

    #[test]
    fn a_deinit_plan_removes_what_the_init_wrote() {
        let scratch = tempfile::tempdir().unwrap();
        let setup = dev_setup(scratch.path());
        let platform = platforms::current(PlatformEnvironment::default());
        let ports = ServicePorts::unmoved(23246);
        assert!(
            setup
                .read_deinit_plan(platform.as_ref(), None)
                .unwrap()
                .changes
                .is_empty()
        );
        let plan = setup
            .read_init_plan(platform.as_ref(), &sites(), ports, true)
            .unwrap();
        setup.apply_init(platform.as_ref(), &plan).unwrap();
        let deinit = setup.read_deinit_plan(platform.as_ref(), None).unwrap();
        let places = signed(&deinit.changes);
        assert_eq!(places.len(), 2);
        for (place, lines) in &places {
            assert!(lines.iter().all(|line| line.starts_with('-')), "{place}");
        }
        assert_eq!(places[0].1.len(), 2, "{:?}", places[0]);
        assert_eq!(
            places[1].1.len(),
            fs::read_to_string(scratch.path().join("gluono.gitconfig"))
                .unwrap()
                .lines()
                .count()
        );
    }
}

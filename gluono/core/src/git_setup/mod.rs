//! What Gluono writes into the person's git: the renderer of Gluono's own
//! git configuration file, the applier that includes it from the person's
//! global file, git's credential helper, and the plan of `gluono init` and
//! `gluono deinit` with the service's registration.

mod account_setup;
mod applier;
mod credential_helper;
mod renderer;
mod setup_plan;

pub use account_setup::{AccountSetup, DeinitPlan, InitPlan, start_at_login_lines};
pub use applier::{
    GitConfigApplier, GitConfigRewriter, IncludeState, add_include, choose_global_config,
    credential_helpers_for, generic_helpers_after, global_config_files, include_section,
    include_state, init_bytes, remove_include, replace_file,
};
pub use credential_helper::{GitCredential, GitCredentialHelper, GitCredentialRequest};
pub use renderer::{
    GitConfigRenderer, config_value, credential_urls, helper_command, service_url,
    site_helper_settings, site_url,
};
pub use setup_plan::{
    PlanChange, PlanLine, PlanLineKind, PlanTarget, file_change, line_diff, start_at_login_word,
};

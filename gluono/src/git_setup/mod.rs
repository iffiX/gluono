//! What Gluono writes into the person's git: the renderer of Gluono's own
//! git configuration file, the applier that includes it from the person's
//! global file, and git's credential helper.

mod applier;
mod credential_helper;
mod renderer;

pub(crate) use applier::replace_file;
pub use applier::{
    GitConfigApplier, GitConfigRewriter, IncludeState, add_include, choose_global_config,
    credential_helpers_for, generic_helpers_after, global_config_files, include_section,
    include_state, remove_include,
};
pub use credential_helper::{GitCredential, GitCredentialHelper, GitCredentialRequest};
pub use renderer::{
    GitConfigRenderer, config_value, credential_urls, helper_command, service_url, site_url,
};

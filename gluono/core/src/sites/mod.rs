//! Sites: the interface of a site kind, the GitHub and GitLab kinds, the sign-in and
//! the token's life, the repositories with their LFS state, their local
//! folders and cloning one, and the cache of what each site answered.

mod github;
mod gitlab;
mod local_folder;
mod repository_clone;
mod repository_listing;
mod site;
mod site_cache;
mod site_http;
mod site_lfs;
mod site_registry;
mod site_token;

pub use github::GithubSite;
pub use gitlab::GitlabSite;
pub use local_folder::remote_repository_of;
pub use local_folder::{FolderRepository, repository_of_folder, repository_of_remote};
pub use local_folder::{canonical_folder, choose_local_folder, is_remote_of};
pub use repository_clone::{
    RepositoryCloneEvent, RepositoryCloneStep, RepositoryCloned, clone_folder, clone_repository,
    continue_clone, https_clone_address,
};
pub use repository_listing::{
    ListedRepository, RepositoryListing, fetch_site, list_repositories, local_folder_of,
};
pub use site::{
    Site, SiteAccount, SiteAddressBook, SiteAddresses, SiteDeviceLogin, SiteFuture, SiteRepository,
    SiteRevision, SiteTokenGrant, SiteTree, SiteTreeFile, push_scope_refusal, repository_prefix,
    site_kind_addresses, site_kind_dev_variables, site_kind_git_user, site_kind_host,
    site_kind_label, site_kind_name, site_kind_of, site_kind_of_host, site_kind_of_prefix_host,
    site_kind_takes_path, site_kind_workflow_scope, site_kinds, site_of,
};
pub use site_cache::{CachedRepository, CachedSite, SiteCache};
pub use site_lfs::{
    SiteLfsCache, SiteObjectsRequest, read_folder_lfs_state, refresh_site_objects,
    site_lfs_check_of_plan, site_objects_of_plan, turn_off_site_lfs,
};
pub use site_registry::{
    SiteState, add_site, check_signed_in, is_workflow_scope_missing, remove_site,
    set_site_used_by_git, site_of_repository, site_of_sign_in, site_state,
};
pub use site_token::{
    check_rejected_token, site_token_after_rejection, site_token_for_host, usable_site_token,
};

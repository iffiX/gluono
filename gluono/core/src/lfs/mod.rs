//! The LFS side: the `.lfsconfig` and `.gitattributes` files of a
//! repository, the LFS state they give it, and configuring them: the
//! suggestion, the plan and its applier, and what each pattern matches. The
//! pointer file, the objects each ref uses, what a clean moves, and the
//! trash. git-lfs's Batch API and the transfers the service relays. The
//! record of a clone whose download of LFS files has not ended, and the
//! files a stopped download left.

mod attribute_files;
mod batch;
mod cleanup_plan;
mod configure_applier;
mod configure_leftover;
mod configure_plan;
mod download_record;
mod file_versions;
mod git_attributes;
mod incomplete_files;
mod lfs_config;
mod lfs_state;
mod lfs_suggestion;
mod pattern_matches;
mod pointer;
mod relay;
mod storage_clean;
mod storage_figures;
mod trash;
mod usage;
mod version_list;

pub use attribute_files::{LfsAttributeFiles, TrackedPattern, is_attributes_path};
pub use batch::{
    LfsAction, LfsActions, LfsBatchRequest, LfsBatchResponse, LfsEndpoint, LfsObjectError,
    LfsObjectRequest, LfsObjectResponse, LfsOperation,
};
pub use cleanup_plan::{LfsCleanupInput, LfsCleanupObject, LfsCleanupPlan, LfsRepositoryCleanup};
pub use configure_applier::{
    LfsConfigureApplier, LfsConfigureEvent, LfsConfigureOutcome, LfsConfigureStep,
    is_gluono_identity, top_folder,
};
pub use configure_leftover::LfsConfigureLeftover;
pub use configure_plan::{
    LfsAddressSetting, LfsAttributesBytes, LfsCommittedFiles, LfsConfigureChoice, LfsConfigurePlan,
    LfsPlannedFile, LfsStorageChoice, shown_address,
};
pub use download_record::{
    clear_download_unfinished, is_download_unfinished, mark_download_unfinished,
};
pub use file_versions::{LfsFileVersion, read_file_versions};
pub use git_attributes::parse_tracked_patterns;
pub use git_attributes::{
    is_trackable_pattern, line_pattern, rewrite_tracked_patterns, tracking_line,
};
pub use incomplete_files::{incomplete_names, remove_left_downloads};
pub use lfs_config::{LfsConfig, LfsStorageAddress};
pub use lfs_state::{LfsState, read_folder_storage};
pub use lfs_suggestion::{LfsSuggestion, scan_suggestions, suggest_patterns};
pub use pattern_matches::{LfsPatternMatch, count_pattern_matches, patterns_of_paths};
pub use pointer::LfsPointer;
pub use relay::{LfsVerifyRequest, RelayedDownload, relay_download, relay_upload, verify_object};
pub use storage_clean::read_in_use;
pub use storage_clean::{
    LfsCleanUsages, local_clones_of, plan_storage_clean, read_clean_usages, read_storage_figures,
};
pub use storage_figures::{
    LfsFileFigures, LfsLocalRepository, LfsPrefixFigures, LfsStorageFigures,
};
pub use trash::LfsInUse;
pub use trash::{LfsObjectMove, LfsPurgeReport, LfsTrash, LfsTrashEntry, LfsTrashListing};
pub use usage::{
    LfsCleanFacts, LfsObjectUse, LfsRemoteFacts, LfsUsage, clean_refusal, read_listed_pointers,
};
pub use version_list::{
    LfsListedFile, LfsListedRepository, LfsListedVersion, LfsVersionList, list_clean, list_trash,
};

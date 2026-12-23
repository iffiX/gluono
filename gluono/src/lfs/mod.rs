//! The LFS side: the `.lfsconfig` and `.gitattributes` files of a
//! repository, and the LFS state they give it. The pointer file, the objects
//! each ref uses, what a clean moves, and the trash. git-lfs's Batch API and
//! the transfers the service relays.

mod batch;
mod cleanup_plan;
mod git_attributes;
mod lfs_config;
mod lfs_state;
mod pointer;
mod relay;
mod storage_figures;
mod trash;
mod usage;

pub use batch::{
    LfsAction, LfsActions, LfsBatchRequest, LfsBatchResponse, LfsEndpoint, LfsObjectError,
    LfsObjectRequest, LfsObjectResponse, LfsOperation,
};
pub use cleanup_plan::{LfsCleanupInput, LfsCleanupObject, LfsCleanupPlan, LfsRepositoryCleanup};
pub use git_attributes::parse_tracked_patterns;
pub use git_attributes::tracked_pattern_of;
pub use lfs_config::{LfsConfig, LfsStorageAddress};
pub use lfs_state::LfsState;
pub use pointer::LfsPointer;
pub use relay::{LfsVerifyRequest, RelayedDownload, relay_download, relay_upload, verify_object};
pub use storage_figures::{
    LfsFileFigures, LfsLocalRepository, LfsPrefixFigures, LfsStorageFigures,
};
pub use trash::{LfsObjectMove, LfsPurgeReport, LfsTrash, LfsTrashEntry};
pub use usage::{LfsCleanFacts, LfsObjectUse, LfsRemoteFacts, LfsUsage, clean_refusal};

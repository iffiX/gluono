//! The storage kinds behind one interface: the S3 kind with its SigV4
//! signer and its providers, the directory kind, the SFTP kind over SSH,
//! and the object layout.

mod backend;
mod directory;
mod object_body;
mod object_layout;
mod s3;
mod s3_date;
mod s3_provider;
mod s3_signature;
mod s3_xml;
mod sftp;
mod sftp_connection;
mod sftp_packet;
mod sftp_setup;
mod ssh_session;

pub use backend::list_every_object;
pub use backend::{
    Backend, BackendFuture, ListPosition, ObjectInfo, ObjectKey, ObjectListPage, ObjectRange,
    SignedMethod, check_backend, directory_address, is_portable_name, open_backend, s3_address,
    sftp_address,
};
pub use directory::DirectoryBackend;
pub use object_body::{ObjectBody, ObjectBodyParts};
pub use object_layout::trash_root_list_prefix;
pub use object_layout::{
    Oid, RepositoryPrefix, object_key, objects_list_prefix, oid_of_key, trash_key,
    trash_list_prefix,
};
pub use object_layout::{check_key, check_list_prefix, is_check_key};
pub use s3::{S3Backend, part_size_for};
pub(crate) use s3_date::amz_stamps;
pub use s3_provider::{
    S3Field, S3Fields, S3Provider, S3ProviderFacts, bucket_address, normalize_endpoint,
};
pub use s3_signature::{S3HeaderSignature, S3SignedParts, S3Signer, sha256_hex, uri_encode};
pub use sftp::{SftpBackend, sftp_location};
pub use sftp_setup::{SftpSignInFields, sftp_host_key, sftp_storage_key, trusted_sftp_host_key};

//! What `storage add`, `storage sign-in` and the window's add share for a
//! Google Drive storage: the folder's name, the storage's default name, the
//! account a sign-in named, the folder found or made in My Drive, and the
//! key of a new sign-in of an existing storage.

use crate::backends::google_drive_api::{DriveApi, DriveKind};
use crate::backends::{GoogleClient, GoogleEndpoints, GoogleGrant, is_portable_name};
use crate::config::UnknownFields;
use crate::config::{GoogleDriveAddress, GoogleDriveKey, is_storage_name};
use crate::constants::{
    GOOGLE_DRIVE_DEFAULT_FOLDER, GOOGLE_DRIVE_DEFAULT_NAME_PREFIX, GOOGLE_DRIVE_ROOT_ALIAS,
    STORAGE_NAME_LENGTH_MAX,
};
use crate::errors::{Refusal, StorageRequestError};

/// Returns a Google Drive storage's address as the window shows it:
/// `<account>/<folder>`.
pub fn google_drive_location(address: &GoogleDriveAddress) -> String {
    format!("{}/{}", address.account, address.folder)
}

/// Returns the name of the folder a new Google Drive storage keeps its
/// objects in: the one given, else `Gluono`.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `storage_field_invalid` for a name
/// that is no portable file name.
pub fn google_drive_folder_name(given: Option<&str>) -> Result<String, Refusal> {
    let name = given.map(str::trim).filter(|name| !name.is_empty());
    match name {
        None => Ok(GOOGLE_DRIVE_DEFAULT_FOLDER.to_owned()),
        Some(name) if is_portable_name(name) && !name.contains('/') => Ok(name.to_owned()),
        Some(_) => Err(Refusal::storage_field_invalid("folder")),
    }
}

/// Returns the default name of a Google Drive storage of an account:
/// `drive-` and the part of its address before the `@`, in lowercase
/// letters, digits and single hyphens.
pub fn google_drive_default_name(account: &str) -> String {
    let local = account.split('@').next().unwrap_or_default();
    let mut name = GOOGLE_DRIVE_DEFAULT_NAME_PREFIX.to_owned();
    for c in local.to_lowercase().chars() {
        let c = if c.is_ascii_lowercase() || c.is_ascii_digit() {
            c
        } else {
            '-'
        };
        if !(c == '-' && name.ends_with('-')) {
            name.push(c);
        }
    }
    let name: String = name.chars().take(STORAGE_NAME_LENGTH_MAX).collect();
    let name = name.trim_end_matches('-').to_owned();
    if is_storage_name(&name) {
        name
    } else {
        GOOGLE_DRIVE_DEFAULT_NAME_PREFIX
            .trim_end_matches('-')
            .to_owned()
    }
}

/// Returns the e-mail address of the account a sign-in named.
///
/// # Errors
///
/// Returns the [`StorageRequestError`] of the request to the Drive API.
pub async fn google_drive_account(
    grant: &GoogleGrant,
    client: GoogleClient,
    endpoints: &GoogleEndpoints,
) -> Result<String, StorageRequestError> {
    let api = DriveApi::new(
        "",
        grant.refresh_token.clone(),
        Some(grant),
        client,
        endpoints,
    )?;
    api.account().await
}

/// Returns the address of a new Google Drive storage: the account and the
/// folder of that name at the top of My Drive that Gluono made, the one
/// made first, or a new one. Gluono sees the folders it made alone, so a
/// second machine of one account finds the first one's folder.
///
/// # Arguments
///
/// * `name` - The storage's name, for the refusals.
/// * `account` - The account [`google_drive_account`] returned.
/// * `folder` - The folder's name.
///
/// # Errors
///
/// Returns the [`StorageRequestError`] of a request to the Drive API.
pub async fn google_drive_address(
    name: &str,
    account: &str,
    folder: &str,
    grant: &GoogleGrant,
    client: GoogleClient,
    endpoints: &GoogleEndpoints,
) -> Result<GoogleDriveAddress, StorageRequestError> {
    let api = DriveApi::new(
        name,
        grant.refresh_token.clone(),
        Some(grant),
        client,
        endpoints,
    )?;
    let mut found = api
        .children(
            &[GOOGLE_DRIVE_ROOT_ALIAS],
            Some(folder),
            Some(DriveKind::Folder),
        )
        .await?;
    found.sort_by(|a, b| {
        a.created_time
            .cmp(&b.created_time)
            .then_with(|| a.id.cmp(&b.id))
    });
    let folder_id = match found.into_iter().next() {
        Some(first) => first.id,
        None => api.create_folder(folder, GOOGLE_DRIVE_ROOT_ALIAS).await?.id,
    };
    Ok(GoogleDriveAddress {
        account: account.to_owned(),
        folder: folder.to_owned(),
        folder_id,
        unknown_fields: UnknownFields::default(),
    })
}

/// Returns the key of a storage's new sign-in.
///
/// # Arguments
///
/// * `name` - The storage's name.
/// * `address` - The storage's address, whose account the sign-in must
///   name.
///
/// # Errors
///
/// * [`StorageRequestError::Refused`] with the code
///   `drive_account_mismatch` when the sign-in named another account.
/// * The [`StorageRequestError`] of the request to the Drive API.
pub async fn google_drive_key_again(
    name: &str,
    address: &GoogleDriveAddress,
    grant: &GoogleGrant,
    client: GoogleClient,
    endpoints: &GoogleEndpoints,
) -> Result<GoogleDriveKey, StorageRequestError> {
    let signed = google_drive_account(grant, client, endpoints).await?;
    if !signed.eq_ignore_ascii_case(&address.account) {
        return Err(Refusal::drive_account_mismatch(name, &address.account, &signed).into());
    }
    Ok(google_drive_key(name, grant))
}

/// Returns the key of a storage from its sign-in's tokens.
pub fn google_drive_key(name: &str, grant: &GoogleGrant) -> GoogleDriveKey {
    GoogleDriveKey {
        name: name.to_owned(),
        refresh_token: grant.refresh_token.clone(),
        unknown_fields: UnknownFields::default(),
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

    #[test]
    fn a_folder_s_name_is_the_one_given_else_gluono() {
        assert_eq!(google_drive_folder_name(None).unwrap(), "Gluono");
        assert_eq!(google_drive_folder_name(Some("  ")).unwrap(), "Gluono");
        assert_eq!(
            google_drive_folder_name(Some(" LFS 资产 ")).unwrap(),
            "LFS 资产"
        );
        for refused in ["a/b", "..", "x:y", "nul"] {
            assert_eq!(
                google_drive_folder_name(Some(refused)).unwrap_err().code(),
                RefusalCode::StorageFieldInvalid,
                "{refused}"
            );
        }
    }

    #[test]
    fn a_default_name_is_drive_and_the_account_s_local_part() {
        assert_eq!(
            google_drive_default_name("Iris.Sample@example.com"),
            "drive-iris-sample"
        );
        assert_eq!(google_drive_default_name("__@example.com"), "drive");
        let long = format!("{}@example.com", "a".repeat(80));
        assert_eq!(
            google_drive_default_name(&long).len(),
            STORAGE_NAME_LENGTH_MAX
        );
    }
}

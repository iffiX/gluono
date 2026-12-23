//! The service's start at login, as the window's switch and
//! `gluono settings` read and change it: `config.json` first, then the
//! service manager's registration.

use std::path::Path;

use crate::config::{ConfigReader, ConfigWriter, MachineConfig};
use crate::control::failure_codes::{config_refusal, registration_refusal};
use crate::errors::Refusal;
use crate::platforms::Platform;

/// Returns whether the service manager starts the service at login, as its
/// registration reads back: `false` under `--dev` and for a service that is
/// not registered.
///
/// # Arguments
///
/// * `is_dev` - Whether Gluono runs under `--dev`, which registers nothing.
///
/// # Errors
///
/// Returns the refusal of a registration that cannot be read.
pub fn read_start_at_login(platform: &dyn Platform, is_dev: bool) -> Result<bool, Refusal> {
    if is_dev {
        return Ok(false);
    }
    let registration = platform
        .service_registration()
        .map_err(|error| registration_refusal(&error))?;
    Ok(registration.is_registered && registration.is_start_at_login)
}

/// Turns the service's start at login on or off: `config.json` first, then
/// the service manager. A manager that refuses puts the setting back. It
/// returns what the registration reads back after.
///
/// # Arguments
///
/// * `platform` - The service manager, and the secrets file's permissions.
/// * `is_dev` - Whether Gluono runs under `--dev`, which registers nothing.
/// * `is_on` - Whether the service starts at login.
///
/// # Errors
///
/// * A [`Refusal`] with the code `service_not_registered` under `--dev` or
///   for a service that is not registered.
/// * The refusal of a registration that cannot be read or changed.
/// * The refusal of a configuration file that cannot be read or written.
pub fn apply_start_at_login(
    config_root: &Path,
    platform: &dyn Platform,
    is_dev: bool,
    is_on: bool,
) -> Result<bool, Refusal> {
    let is_registered = !is_dev
        && platform
            .service_registration()
            .map_err(|error| registration_refusal(&error))?
            .is_registered;
    if !is_registered {
        return Err(Refusal::service_not_registered());
    }
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, platform);
    let mut machine =
        MachineConfig::open(&reader, &writer).map_err(|error| config_refusal(&error))?;
    let before = machine
        .change_start_at_login(is_on, &reader, &writer)
        .map_err(|error| config_refusal(&error))?;
    if let Err(error) = platform.set_service_start_at_login(is_on) {
        let _ = machine.change_start_at_login(before, &reader, &writer);
        return Err(registration_refusal(&error));
    }
    read_start_at_login(platform, is_dev)
}

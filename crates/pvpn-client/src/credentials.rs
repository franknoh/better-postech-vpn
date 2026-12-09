//! Optional password storage in the operating system's credential store
//! (macOS Keychain, Windows Credential Manager, Secret Service on Linux).
//! Passwords are never written to configuration files or logs.

use pvpn_core::state::{AppError, ErrorCode};

const SERVICE: &str = "dev.franknoh.better-postech-vpn";

fn entry(username: &str) -> Result<keyring::Entry, AppError> {
    keyring::Entry::new(SERVICE, username).map_err(map_err)
}

fn map_err(e: keyring::Error) -> AppError {
    match e {
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) => AppError::new(
            ErrorCode::KeyringUnavailable,
            format!("credential store unavailable: {e}"),
        ),
        other => AppError::new(ErrorCode::KeyringUnavailable, other.to_string()),
    }
}

/// Stores the password for `username`.
pub fn store_password(username: &str, password: &str) -> Result<(), AppError> {
    entry(username)?.set_password(password).map_err(map_err)
}

/// Returns the stored password, `Ok(None)` when there is none.
pub fn load_password(username: &str) -> Result<Option<String>, AppError> {
    match entry(username)?.get_password() {
        Ok(p) => Ok(Some(p)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(map_err(e)),
    }
}

/// Deletes the stored password. Succeeds when none exists.
pub fn delete_password(username: &str) -> Result<(), AppError> {
    match entry(username)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(map_err(e)),
    }
}

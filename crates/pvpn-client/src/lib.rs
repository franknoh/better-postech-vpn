//! Client-side services shared by the CLI and the desktop app: configuration
//! storage, OS keyring credentials and the local service connection.
//! Everything here runs unprivileged in the user's session.

pub mod credentials;
pub mod login;
pub mod service;

use std::path::PathBuf;

use pvpn_core::config::{Config, ConfigError};
use pvpn_core::state::{AppError, ErrorCode};

/// Location of the user configuration file.
pub fn config_path() -> Result<PathBuf, AppError> {
    pvpn_core::paths::config_file().ok_or_else(|| {
        AppError::new(
            ErrorCode::Internal,
            "cannot determine the configuration directory",
        )
    })
}

pub fn load_config() -> Result<Config, AppError> {
    Config::load(&config_path()?).map_err(config_err)
}

pub fn save_config(cfg: &Config) -> Result<(), AppError> {
    cfg.save(&config_path()?).map_err(config_err)
}

pub fn config_err(e: ConfigError) -> AppError {
    let code = match e {
        ConfigError::Rule(_) => ErrorCode::InvalidRule,
        _ => ErrorCode::Internal,
    };
    AppError::new(code, e.to_string())
}

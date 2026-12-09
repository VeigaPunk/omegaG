use std::path::PathBuf;

/// `%APPDATA%\ds4cc`. An unset APPDATA preserves the legacy relative-file
/// fallback (`ds4cc.toml`).
pub fn config_dir() -> PathBuf {
    match std::env::var("APPDATA") {
        Ok(appdata) => PathBuf::from(appdata).join("ds4cc"),
        Err(_) => PathBuf::new(),
    }
}

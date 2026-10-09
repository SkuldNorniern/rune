//! Where Rune keeps its files.
//!
//! ```text
//! <data dir>/Rune/
//! └── profiles/<profile id>/engine/<engine>/   engine-owned site data
//! ```

use std::path::PathBuf;

use crate::browser::ProfileId;

/// The per-user application data directory, or the working directory when
/// none can be found.
pub fn data_dir() -> PathBuf {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let base = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share")))
    };
    base.unwrap_or_else(|| PathBuf::from(".")).join("Rune")
}

/// Site data an engine keeps for one profile: cookies, cache, storage.
pub fn engine_dir(profile: ProfileId, engine: &str) -> PathBuf {
    data_dir()
        .join("profiles")
        .join(profile.get().to_string())
        .join("engine")
        .join(engine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_get_separate_engine_dirs() {
        let a = engine_dir(ProfileId::new(1), "system");
        let b = engine_dir(ProfileId::new(2), "system");
        assert_ne!(a, b);
        assert!(a.ends_with("profiles/1/engine/system"));
    }
}

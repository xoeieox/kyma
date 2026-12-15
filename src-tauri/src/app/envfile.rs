//! Where Kyma reads its `.env` from.
//!
//! Order (dotenvy never overrides a variable that is already set):
//!   1. the shell environment
//!   2. `./.env` in the working directory, or a parent of it (dev runs)
//!   3. `.env` in the app-data folder (packaged app launched from Finder/Dock,
//!      where the working directory is `/`)
//!
//! The executable's folder is deliberately not searched: a file planted there
//! would be picked up without the user putting it anywhere.

use std::path::{Path, PathBuf};

use log::{info, warn};
use serde::Serialize;

/// Which `.env` files were consulted, reported to the Settings page.
#[derive(Clone, Debug, Serialize)]
pub struct EnvFiles {
    /// The cwd `.env` that dotenvy loaded, if any.
    pub cwd: Option<String>,
    /// The app-data `.env` path, always filled so the UI can say where to put it.
    pub app_dir: String,
    /// Whether the app-data `.env` existed and loaded.
    pub app_dir_found: bool,
}

/// Load the app-data `.env` after the cwd one (`cwd_loaded` is what
/// `dotenvy::dotenv()` returned), and report both.
pub fn load(cwd_loaded: Option<PathBuf>, app_data_dir: &Path) -> EnvFiles {
    let app_env = app_data_dir.join(".env");
    let app_dir_found = app_env.is_file() && match dotenvy::from_path(&app_env) {
        Ok(()) => {
            info!("[envfile] loaded {}", app_env.display());
            true
        }
        Err(e) => {
            warn!("[envfile] could not load {}: {}", app_env.display(), e);
            false
        }
    };
    EnvFiles {
        cwd: cwd_loaded.map(|p| p.display().to_string()),
        app_dir: app_env.display().to_string(),
        app_dir_found,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A fresh, empty directory under the system temp dir.
    fn temp_app_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kyma-envfile-test-{}-{}-{}",
            tag,
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn app_dir_env_sets_unset_variable() {
        let dir = temp_app_dir("sets");
        let var = "KYMA_TEST_ENVFILE_XYZ_SET";
        std::env::remove_var(var);
        fs::write(dir.join(".env"), format!("{var}=from-app-dir\n")).unwrap();

        let files = load(None, &dir);

        assert!(files.app_dir_found);
        assert_eq!(std::env::var(var).as_deref(), Ok("from-app-dir"));
        assert_eq!(files.cwd, None);
        assert_eq!(files.app_dir, dir.join(".env").display().to_string());
        std::env::remove_var(var);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn already_set_variable_is_not_overridden() {
        let dir = temp_app_dir("keeps");
        let var = "KYMA_TEST_ENVFILE_XYZ_KEEP";
        std::env::set_var(var, "from-shell");
        fs::write(dir.join(".env"), format!("{var}=from-app-dir\n")).unwrap();

        let files = load(None, &dir);

        assert!(files.app_dir_found);
        assert_eq!(std::env::var(var).as_deref(), Ok("from-shell"));
        std::env::remove_var(var);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_app_dir_env_reports_not_found() {
        let dir = temp_app_dir("missing");

        let files = load(Some(PathBuf::from("/some/repo/.env")), &dir);

        assert!(!files.app_dir_found);
        assert_eq!(files.app_dir, dir.join(".env").display().to_string());
        assert_eq!(files.cwd.as_deref(), Some("/some/repo/.env"));
        let _ = fs::remove_dir_all(&dir);
    }
}

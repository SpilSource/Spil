use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use spil_platform::{Paths, PlatformError};

const APP: &str = "spil";

type EnvLookup = dyn Fn(&str) -> Option<OsString> + Send + Sync;

/// Per-user Known Folders, resolved through the `APPDATA` and `LOCALAPPDATA` variables
/// that Windows sets for every session: config roams, everything else stays local.
#[derive(Clone)]
pub struct WindowsPaths {
    env: Arc<EnvLookup>,
}

impl WindowsPaths {
    pub fn new(env: impl Fn(&str) -> Option<OsString> + Send + Sync + 'static) -> Self {
        Self { env: Arc::new(env) }
    }

    #[must_use]
    pub fn from_env() -> Self {
        Self::new(|name| std::env::var_os(name))
    }

    fn known_folder(&self, var: &str) -> Result<PathBuf, PlatformError> {
        (self.env)(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| PlatformError::Unavailable(format!("%{var}% is not an absolute path")))
    }

    fn local(&self, leaf: &str) -> Result<PathBuf, PlatformError> {
        Ok(self.known_folder("LOCALAPPDATA")?.join(APP).join(leaf))
    }
}

impl fmt::Debug for WindowsPaths {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowsPaths").finish_non_exhaustive()
    }
}

impl Paths for WindowsPaths {
    fn config_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.known_folder("APPDATA")?.join(APP))
    }

    fn data_dir(&self) -> Result<PathBuf, PlatformError> {
        self.local("data")
    }

    fn cache_dir(&self) -> Result<PathBuf, PlatformError> {
        self.local("cache")
    }

    fn log_dir(&self) -> Result<PathBuf, PlatformError> {
        self.local("log")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::path::Path;

    use super::*;

    fn paths(vars: &[(&str, &str)]) -> WindowsPaths {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), OsString::from(*v)))
            .collect();
        WindowsPaths::new(move |name| vars.get(name).cloned())
    }

    #[test]
    fn roaming_config_and_local_everything_else() {
        let paths = paths(&[
            ("APPDATA", r"C:\Users\ann\AppData\Roaming"),
            ("LOCALAPPDATA", r"C:\Users\ann\AppData\Local"),
        ]);
        assert_eq!(
            paths.config_dir().unwrap(),
            Path::new(r"C:\Users\ann\AppData\Roaming\spil")
        );
        assert_eq!(
            paths.data_dir().unwrap(),
            Path::new(r"C:\Users\ann\AppData\Local\spil\data")
        );
        assert_eq!(
            paths.cache_dir().unwrap(),
            Path::new(r"C:\Users\ann\AppData\Local\spil\cache")
        );
        assert_eq!(
            paths.log_dir().unwrap(),
            Path::new(r"C:\Users\ann\AppData\Local\spil\log")
        );
    }

    #[test]
    fn empty_or_relative_values_are_unavailable() {
        let paths = paths(&[("APPDATA", ""), ("LOCALAPPDATA", "relative")]);
        assert!(matches!(
            paths.config_dir(),
            Err(PlatformError::Unavailable(_))
        ));
        assert!(matches!(
            paths.data_dir(),
            Err(PlatformError::Unavailable(_))
        ));
    }
}

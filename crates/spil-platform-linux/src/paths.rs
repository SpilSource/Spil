use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use spil_platform::{Paths, PlatformError};

const APP: &str = "spil";

type EnvLookup = dyn Fn(&str) -> Option<OsString> + Send + Sync;

/// XDG Base Directory paths for the `spil` app.
#[derive(Clone)]
pub struct LinuxPaths {
    env: Arc<EnvLookup>,
}

impl LinuxPaths {
    pub fn new(env: impl Fn(&str) -> Option<OsString> + Send + Sync + 'static) -> Self {
        Self { env: Arc::new(env) }
    }

    #[must_use]
    pub fn from_env() -> Self {
        Self::new(|name| std::env::var_os(name))
    }

    /// The XDG spec says to ignore variables that are empty or hold a relative path.
    fn xdg_base(&self, var: &str, home_relative: &str) -> Result<PathBuf, PlatformError> {
        if let Some(dir) = (self.env)(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
        {
            return Ok(dir);
        }
        let home = (self.env)("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| {
                PlatformError::Unavailable(format!("neither ${var} nor $HOME is an absolute path"))
            })?;
        Ok(home.join(home_relative))
    }
}

impl fmt::Debug for LinuxPaths {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinuxPaths").finish_non_exhaustive()
    }
}

impl Paths for LinuxPaths {
    fn config_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.xdg_base("XDG_CONFIG_HOME", ".config")?.join(APP))
    }

    fn data_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.xdg_base("XDG_DATA_HOME", ".local/share")?.join(APP))
    }

    fn cache_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.xdg_base("XDG_CACHE_HOME", ".cache")?.join(APP))
    }

    fn log_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self
            .xdg_base("XDG_STATE_HOME", ".local/state")?
            .join(APP)
            .join("log"))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::path::Path;

    use super::*;

    fn paths(vars: &[(&str, &str)]) -> LinuxPaths {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), OsString::from(*v)))
            .collect();
        LinuxPaths::new(move |name| vars.get(name).cloned())
    }

    #[test]
    fn falls_back_to_home_based_defaults() {
        let paths = paths(&[("HOME", "/home/ann")]);
        assert_eq!(
            paths.config_dir().unwrap(),
            Path::new("/home/ann/.config/spil")
        );
        assert_eq!(
            paths.data_dir().unwrap(),
            Path::new("/home/ann/.local/share/spil")
        );
        assert_eq!(
            paths.cache_dir().unwrap(),
            Path::new("/home/ann/.cache/spil")
        );
        assert_eq!(
            paths.log_dir().unwrap(),
            Path::new("/home/ann/.local/state/spil/log")
        );
    }

    #[test]
    fn xdg_variables_take_precedence() {
        let paths = paths(&[
            ("HOME", "/home/ann"),
            ("XDG_CONFIG_HOME", "/x/config"),
            ("XDG_DATA_HOME", "/x/data"),
            ("XDG_CACHE_HOME", "/x/cache"),
            ("XDG_STATE_HOME", "/x/state"),
        ]);
        assert_eq!(paths.config_dir().unwrap(), Path::new("/x/config/spil"));
        assert_eq!(paths.data_dir().unwrap(), Path::new("/x/data/spil"));
        assert_eq!(paths.cache_dir().unwrap(), Path::new("/x/cache/spil"));
        assert_eq!(paths.log_dir().unwrap(), Path::new("/x/state/spil/log"));
    }

    #[test]
    fn empty_and_relative_xdg_values_are_ignored() {
        let paths = paths(&[
            ("HOME", "/home/ann"),
            ("XDG_CONFIG_HOME", ""),
            ("XDG_DATA_HOME", "relative/data"),
        ]);
        assert_eq!(
            paths.config_dir().unwrap(),
            Path::new("/home/ann/.config/spil")
        );
        assert_eq!(
            paths.data_dir().unwrap(),
            Path::new("/home/ann/.local/share/spil")
        );
    }

    #[test]
    fn missing_home_without_xdg_is_unavailable() {
        let paths = paths(&[]);
        assert!(matches!(
            paths.config_dir(),
            Err(PlatformError::Unavailable(_))
        ));
    }

    #[test]
    fn relative_home_without_xdg_is_unavailable() {
        let paths = paths(&[("HOME", "home/ann")]);
        assert!(matches!(
            paths.config_dir(),
            Err(PlatformError::Unavailable(_))
        ));
    }

    #[test]
    fn xdg_works_without_home() {
        let paths = paths(&[("XDG_CONFIG_HOME", "/x/config")]);
        assert_eq!(paths.config_dir().unwrap(), Path::new("/x/config/spil"));
    }
}

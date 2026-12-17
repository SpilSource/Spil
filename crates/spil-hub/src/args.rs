use std::net::SocketAddr;
use std::path::PathBuf;

use clap::Parser;

#[derive(Debug, Parser)]
#[command(name = "spil-hub", version, about = "Spil hub server")]
pub(crate) struct Args {
    /// Address to listen on
    #[arg(long, env = "SPIL_BIND", default_value = "127.0.0.1:7420")]
    pub(crate) bind: SocketAddr,
    /// Path to the hub SQLite database, or :memory: for a disposable session
    #[arg(long, default_value = "spil.db")]
    pub(crate) database: PathBuf,
    /// Enable the local PC deck with a comma-separated group in priority order
    #[arg(long, value_delimiter = ',')]
    pub(crate) pc_members: Vec<String>,
    /// Optional JSON bindings for the last four PC buttons
    #[arg(long, requires = "pc_members")]
    pub(crate) pc_actions: Option<PathBuf>,
}

#[cfg(test)]
mod tests {
    use std::{env, ffi::OsStr, process, thread};

    use clap::Parser;

    use super::*;

    fn with_bind(value: Option<&str>, check: impl FnOnce()) {
        if env::var_os("SPIL_BIND").as_deref() == value.map(OsStr::new) {
            return check();
        }

        // Rerun just this test without changing the environment of parallel tests.
        let mut child = process::Command::new(env::current_exe().unwrap());
        child.args(["--exact", thread::current().name().unwrap()]);
        child.env_remove("SPIL_BIND");
        if let Some(value) = value {
            child.env("SPIL_BIND", value);
        }
        let output = child.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{output:?}"
        );
    }

    #[test]
    fn binds_to_loopback_by_default() {
        with_bind(None, || {
            let args = Args::try_parse_from(["spil-hub"]).unwrap();
            assert_eq!(args.bind, "127.0.0.1:7420".parse::<SocketAddr>().unwrap());
        });
    }

    #[test]
    fn spil_bind_overrides_default() {
        with_bind(Some("127.0.0.2:8000"), || {
            let args = Args::try_parse_from(["spil-hub"]).unwrap();
            assert_eq!(args.bind, "127.0.0.2:8000".parse::<SocketAddr>().unwrap());
        });
    }

    #[test]
    fn bind_flag_overrides_spil_bind() {
        with_bind(Some("127.0.0.2:8000"), || {
            let args = Args::try_parse_from(["spil-hub", "--bind", "0.0.0.0:9000"]).unwrap();
            assert_eq!(args.bind, "0.0.0.0:9000".parse::<SocketAddr>().unwrap());
        });
    }

    #[test]
    fn database_accepts_an_explicit_path() {
        let args = Args::try_parse_from(["spil-hub", "--database", ":memory:"]);
        assert_eq!(args.unwrap().database, PathBuf::from(":memory:"));
    }

    #[test]
    fn accepts_the_dual_boot_group() {
        let result = Args::try_parse_from(["spil-hub", "--pc-members", "desk-linux,desk-windows"]);
        assert_eq!(result.unwrap().pc_members, ["desk-linux", "desk-windows"]);
    }

    #[test]
    fn invalid_bind_is_rejected() {
        assert!(Args::try_parse_from(["spil-hub", "--bind", "nope"]).is_err());
    }
}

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
    /// Hub-owned config and vendored assets directory
    #[arg(long, default_value = "spil.d")]
    pub(crate) config_dir: PathBuf,
    /// Enable the local PC deck with a comma-separated group in priority order
    #[arg(long, value_delimiter = ',')]
    pub(crate) pc_members: Vec<String>,
    /// Optional JSON bindings for the last four PC buttons
    #[arg(long, requires = "pc_members")]
    pub(crate) pc_actions: Option<PathBuf>,
    /// Canonical browser origin, e.g. https://spil.local:7420. Required off loopback.
    #[arg(long)]
    pub(crate) origin: Option<String>,
    /// Private hub identity, session and encryption keys
    #[arg(long, default_value = "spil.private")]
    pub(crate) security_dir: PathBuf,
    /// Supply a trusted browser certificate chain (PEM)
    #[arg(long, requires_all = ["origin","tls_key"], conflicts_with = "allow_http")]
    pub(crate) tls_cert: Option<PathBuf>,
    /// Matching server private key (PEM)
    #[arg(long, requires = "tls_cert")]
    pub(crate) tls_key: Option<PathBuf>,
    /// Allow a cleartext LAN browser origin; disables agent pairing and mTLS
    #[arg(long, requires = "origin", conflicts_with = "pc_members")]
    pub(crate) allow_http: bool,
    /// Do not advertise a TLS listener over mDNS
    #[arg(long)]
    pub(crate) no_discovery: bool,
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
    fn secure_hub_accepts_a_canonical_origin_and_rejects_partial_tls_config() {
        let args = [
            "spil-hub",
            "--origin",
            "https://spil.local:7420",
            "--security-dir",
            "secrets",
        ];
        assert!(Args::try_parse_from(args).is_ok());
        assert!(Args::try_parse_from(args.into_iter().chain(["--tls-key", "key.pem"])).is_err());
        assert!(Args::try_parse_from(["spil-hub", "--allow-http"]).is_err());
    }

    #[test]
    fn invalid_bind_is_rejected() {
        assert!(Args::try_parse_from(["spil-hub", "--bind", "nope"]).is_err());
    }
}

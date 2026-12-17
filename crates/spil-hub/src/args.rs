use std::net::SocketAddr;

use clap::Parser;

#[derive(Debug, Parser)]
#[command(name = "spil-hub", version, about = "Spil hub server")]
pub(crate) struct Args {
    /// Address to listen on
    #[arg(long, env = "SPIL_BIND", default_value = "127.0.0.1:7420")]
    pub(crate) bind: SocketAddr,
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[test]
    fn binds_to_loopback_by_default() {
        let args = Args::try_parse_from(["spil-hub"]).unwrap();
        assert_eq!(args.bind, "127.0.0.1:7420".parse::<SocketAddr>().unwrap());
    }

    #[test]
    fn bind_flag_overrides_default() {
        let args = Args::try_parse_from(["spil-hub", "--bind", "0.0.0.0:9000"]).unwrap();
        assert_eq!(args.bind.port(), 9000);
    }

    #[test]
    fn invalid_bind_is_rejected() {
        assert!(Args::try_parse_from(["spil-hub", "--bind", "nope"]).is_err());
    }
}

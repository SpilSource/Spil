use anyhow::{Context, Result, ensure};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use base64::prelude::{BASE64_STANDARD, Engine};
use clap::{Parser, Subcommand};
use spil_update::{Kind, MAX_SIZE, SignedRelease};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Create a new base64 PKCS#8 private key and print its base64 public key
    Keygen { file: PathBuf },
    /// Sign a release using SPIL_UPDATE_SIGNING_KEY
    Sign {
        #[arg(long)]
        version: String,
        #[arg(long)]
        target: String,
        #[arg(long,value_parser=["agent","hub","image","package"])]
        kind: String,
        artifact: PathBuf,
    },
    /// Verify a release using SPIL_UPDATE_PUBLIC_KEY
    Verify {
        manifest: PathBuf,
        artifact: PathBuf,
    },
}

fn read(path: &Path, max: u64) -> Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= max,
        "expected a bounded regular file"
    );
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == meta.len(), "file changed");
    Ok(bytes)
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Keygen { file } => {
            let pair = Ed25519KeyPair::generate()
                .ok()
                .context("key generation failed")?;
            let pkcs8 = pair.to_pkcs8v1().ok().context("key encoding failed")?;
            let mut options = fs::OpenOptions::new();
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut secret = options.write(true).create_new(true).open(file)?;
            writeln!(secret, "{}", BASE64_STANDARD.encode(pkcs8))?;
            secret.sync_all()?;
            println!("{}", BASE64_STANDARD.encode(pair.public_key()));
        }
        Command::Sign {
            version,
            target,
            kind,
            artifact,
        } => {
            let encoded = env::var("SPIL_UPDATE_SIGNING_KEY")
                .ok()
                .context("missing signing key")?;
            let der = BASE64_STANDARD
                .decode(encoded.trim())
                .ok()
                .context("invalid signing key")?;
            let pair = Ed25519KeyPair::from_pkcs8(&der)
                .ok()
                .context("invalid signing key")?;
            let kind: Kind = serde_json::from_value(kind.into())?;
            let bytes = read(&artifact, MAX_SIZE)?;
            let mut release = SignedRelease {
                version,
                target,
                kind,
                sha256: spil_update::digest(&bytes),
                size: bytes.len() as u64,
                signature: String::new(),
            };
            release.signature = BASE64_STANDARD.encode(
                pair.try_sign(release.message()?.as_bytes())
                    .ok()
                    .context("signing failed")?,
            );
            println!("{}", serde_json::to_string(&release)?);
        }
        Command::Verify { manifest, artifact } => {
            let key = env::var("SPIL_UPDATE_PUBLIC_KEY")
                .ok()
                .context("missing verification key")?;
            let release: SignedRelease = serde_json::from_slice(&read(&manifest, 4096)?)?;
            release.verify(&key, &read(&artifact, MAX_SIZE)?)?;
        }
    }
    Ok(())
}

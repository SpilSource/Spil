//! A private sibling directory keeps staging on the same filesystem. The old
//! process supervises the new one until it authenticates to its paired hub.
use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsString,
    fs,
    io::Write,
    path::Path,
    process::{Child, Command},
    time::{Duration, Instant},
};

#[cfg(all(test, unix))]
mod tests;

pub(super) fn install(verified: &[u8], version: &str, args: &[OsString]) -> Result<()> {
    let exe = std::env::current_exe()?;
    let (_, healthy) = replace(&exe, verified, args, Duration::from_secs(60))?;
    if !healthy {
        eprintln!("Update {version} failed its health check; restarted the previous agent");
    }
    Ok(())
}

fn replace(
    exe: &Path,
    bytes: &[u8],
    args: &[OsString],
    timeout: Duration,
) -> Result<(Child, bool)> {
    let parent = exe.parent().context("missing installation directory")?;
    let meta = exe.symlink_metadata()?;
    ensure!(meta.is_file(), "invalid agent executable");
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let stage = builder.prefix(".spil-update-").tempdir_in(parent)?;
    let next = stage.path().join("candidate");
    let old = stage.path().join("previous");
    let marker = stage.path().join("ready");
    {
        let mut output = fs::File::create_new(&next)?;
        output.write_all(bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            output.set_permissions(fs::Permissions::from_mode(0o700))?;
        }
        output.sync_all()?;
    }
    // Windows permits a running image to be renamed but not overwritten.
    #[cfg(windows)]
    fs::rename(exe, &old)?;
    #[cfg(unix)]
    fs::hard_link(exe, &old)?;
    // Keep recovery bytes even if a later filesystem operation fails.
    let dir = stage.keep();
    let mut command = Command::new(exe);
    command.args(args);
    let installed = fs::rename(&next, exe);
    if installed.is_ok()
        && let Ok(mut child) = command.env("SPIL_UPDATE_HEALTH", &marker).spawn()
    {
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if marker.is_file() => {
                    let _ = fs::remove_dir_all(dir);
                    return Ok((child, true));
                }
                Ok(None) if start.elapsed() < timeout => {
                    std::thread::sleep(Duration::from_millis(100))
                }
                _ => {
                    let _ = child.kill();
                    child.wait()?;
                    break;
                }
            }
        }
    }
    if cfg!(windows) || installed.is_ok() {
        fs::rename(&old, exe)
            .with_context(|| format!("restore the previous executable from {}", old.display()))?;
    }
    let _ = fs::remove_dir_all(dir);
    Ok((command.env_remove("SPIL_UPDATE_HEALTH").spawn()?, false))
}

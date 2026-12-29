//! Offline, operator-authored shortcuts. Only the invoked `press` reads credentials.

use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};

mod validate;

/// Generate a launcher and global hotkey for review in a new ./spil-<title> directory
#[derive(Debug, Args)]
pub(crate) struct Shortcuts {
    platform: Platform,
    /// Saved profile ID
    #[arg(long)]
    profile: String,
    /// Reusable button ID
    #[arg(long)]
    button: String,
    /// Launcher title (1–64 ASCII letters, digits, spaces, underscores or hyphens)
    #[arg(long)]
    title: String,
    /// Ctrl+Alt+L, or Super+L / Super+Shift+L on Hyprland; use any letter or digit
    #[arg(long)]
    hotkey: String,
    /// Absolute path to the installed spil-agent or spil-agent.exe
    #[arg(long)]
    agent: String,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Platform {
    Hyprland,
    Windows,
}

pub(crate) fn run(args: Shortcuts) -> Result<()> {
    let dir = args.generate(Path::new("."))?;
    println!(
        "Generated {}. Review before installing (docs/shortcuts.md).",
        dir.display()
    );
    Ok(())
}

impl Shortcuts {
    fn generate(&self, parent: &Path) -> Result<PathBuf> {
        ensure!(validate::id(&self.profile), "invalid profile ID");
        ensure!(validate::id(&self.button), "invalid button ID");
        ensure!(validate::title(&self.title), "invalid shortcut title");
        ensure!(
            validate::agent(self.platform, &self.agent),
            "expected an absolute, literal path to the installed agent"
        );
        let hotkey = self.hotkey.to_ascii_uppercase();
        let (modifiers, key) = validate::hotkey(self.platform, &hotkey)?;

        let stem = format!("spil-{}", self.title.to_ascii_lowercase().replace(' ', "-"));
        let dir = parent.join(&stem);
        fs::create_dir(&dir).with_context(|| format!("need a new directory: {}", dir.display()))?;
        let write = |name: &str, text: String| -> Result<()> {
            let path = dir.join(name);
            File::create_new(&path)
                .and_then(|mut file| file.write_all(text.as_bytes()))
                .with_context(|| format!("could not write {}", path.display()))
        };
        let title = &self.title;
        let agent = &self.agent;
        let press = format!("press --profile {} --button {}", self.profile, self.button);
        match self.platform {
            Platform::Hyprland => {
                // Hyprland passes the command to a shell. Desktop Exec has its own
                // quoting rules. The path alphabet excludes escapes in both and in Lua.
                let command = format!("'{agent}' {press}");
                let mods = modifiers.replace('+', " ");
                write(
                    &format!("{stem}.conf"),
                    format!("bind = {mods}, {key}, exec, {command}\n"),
                )?;
                let chord = hotkey.replace('+', " + ");
                write(
                    &format!("{stem}.lua"),
                    format!("hl.bind(\"{chord}\", hl.dsp.exec_cmd(\"{command}\"))\n"),
                )?;
                write(
                    &format!("{stem}.desktop"),
                    format!(
                        "[Desktop Entry]\nType=Application\nName=Spil - {title}\n\
                     Exec=\"{agent}\" {press}\nTerminal=false\n"
                    ),
                )?;
            }
            Platform::Windows => {
                write(
                    "install.ps1",
                    format!(
                        include_str!("shortcuts/install.ps1.in"),
                        agent = agent,
                        title = title,
                        press = press,
                        hotkey = hotkey
                    ),
                )?;
            }
        }
        Ok(dir)
    }
}

#[cfg(test)]
mod tests;

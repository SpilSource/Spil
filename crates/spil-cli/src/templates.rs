use anyhow::{Result, ensure};
use clap::{Args, Subcommand};
use spil_config::Workspace;
use spil_model::id::ProfileId;
use spil_templates::{TemplateApproval, TemplateMode, TemplateRequest};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, Args)]
pub(crate) struct Templates {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Resolve a Git revision and print its typed input declarations
    Inspect { source: String },
    /// Preview an installation, update or detachment against current HEAD
    Plan(Selection),
    /// Commit a previously reviewed template plan
    Apply(Apply),
    /// Export a saved effective profile into a new directory
    Export {
        profile: ProfileId,
        #[arg(long)]
        name: String,
        destination: PathBuf,
    },
}

fn nonempty(value: &str) -> Result<String, &'static str> {
    if value.trim().is_empty() {
        return Err("nonempty value required");
    }
    Ok(value.into())
}

fn mode(value: &str) -> Result<TemplateMode, &'static str> {
    match value {
        "linked" => Ok(TemplateMode::Linked),
        "ejected" => Ok(TemplateMode::Ejected),
        "eject" => Ok(TemplateMode::Eject),
        _ => Err("expected linked, ejected or eject"),
    }
}

#[derive(Debug, Args)]
struct Selection {
    #[arg(value_parser=nonempty)]
    source: String,
    #[arg(long,value_parser=nonempty)]
    name: String,
    /// Full commit from inspect
    #[arg(long,value_parser=nonempty)]
    commit: String,
    /// JSON object containing typed input values
    #[arg(long)]
    inputs: Option<PathBuf>,
    /// linked (install/update), ejected (import a copy) or eject (detach offline)
    #[arg(long,default_value="linked",value_parser=mode)]
    mode: TemplateMode,
}

impl Selection {
    fn request(self, base: String) -> Result<TemplateRequest> {
        let inputs = if let Some(path) = self.inputs {
            let mut data = Vec::new();
            std::fs::File::open(path)?
                .take(1_048_577)
                .read_to_end(&mut data)?;
            ensure!(data.len() <= 1_048_576, "input file exceeds 1 MiB");
            serde_json::from_slice(&data)?
        } else {
            BTreeMap::new()
        };
        Ok(TemplateRequest {
            base,
            source: self.source,
            name: self.name,
            commit: self.commit,
            mode: self.mode,
            inputs,
        })
    }
}

#[derive(Debug, Args)]
struct Apply {
    #[command(flatten)]
    selection: Selection,
    #[arg(long,value_parser=nonempty)]
    base: String,
    #[arg(long,value_parser=nonempty)]
    token: String,
    /// Repeat once for each changed effect, indexed from zero
    #[arg(long)]
    approve: Vec<usize>,
}

impl Apply {
    fn approval(mut self) -> Result<TemplateApproval> {
        self.approve.sort_unstable();
        ensure!(
            self.approve.windows(2).all(|pair| pair[0] != pair[1]),
            "duplicate approval"
        );
        Ok(TemplateApproval {
            request: self.selection.request(self.base)?,
            token: self.token,
            approved: self.approve,
        })
    }
}

pub(crate) fn run(args: Templates, root: &Path, private: &Path) -> Result<()> {
    let open = || Workspace::open(root, private);
    let output = match args.command {
        Command::Inspect { source } => {
            serde_json::to_string_pretty(&spil_templates::inspect(&source)?)?
        }
        Command::Plan(selection) => {
            let ws = open()?;
            let request = selection.request(ws.revision().into())?;
            serde_json::to_string_pretty(&spil_templates::plan(&ws, &request)?)?
        }
        Command::Apply(input) => {
            let revision = spil_templates::apply(&mut open()?, &input.approval()?, "cli")?;
            serde_json::json!({"revision":revision}).to_string()
        }
        Command::Export {
            profile,
            name,
            destination,
        } => {
            let files = spil_templates::export(open()?.config(), &profile, &name)?;
            write_export(&destination, &files)?;
            serde_json::to_string_pretty(&files.keys().collect::<Vec<_>>())?
        }
    };
    println!("{output}");
    Ok(())
}

fn write_export(destination: &Path, files: &BTreeMap<String, String>) -> Result<()> {
    use cap_fs_ext::DirExt;
    use cap_std::fs::{Dir, OpenOptions};
    for path in files.keys() {
        if path == "template.yaml" {
            continue;
        }
        let Some((kind, stem)) = path.strip_suffix(".yaml").and_then(|p| p.split_once('/')) else {
            anyhow::bail!("unexpected export path")
        };
        let device = stem.split('.').next().unwrap_or_default();
        ensure!(
            matches!(kind, "buttons" | "pages" | "profiles")
                && ProfileId::new(stem).is_ok()
                && !matches!(device, "con" | "prn" | "aux" | "nul")
                && !matches!(
                    device.as_bytes(),
                    [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9']
                ),
            "unsafe export path"
        );
    }
    std::fs::create_dir(destination)?;
    let dir = Dir::open_ambient_dir(destination, cap_std::ambient_authority())?;
    for kind in ["buttons", "pages", "profiles"] {
        if files.keys().any(|p| p.starts_with(&format!("{kind}/"))) {
            dir.create_dir(kind)?
        }
    }
    for (path, text) in files {
        let opts = OpenOptions::new().write(true).create_new(true).clone();
        let mut file = match path.split_once('/') {
            Some((kind, name)) => dir.open_dir_nofollow(kind)?.open_with(name, &opts)?,
            None => dir.open_with(path, &opts)?,
        };
        file.write_all(text.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

use std::path::Path;

use anyhow::{Context, Result, bail};
use spil_protocol::methods::method_ts_signatures;

use crate::render;
use crate::tree::{self, Tree};

const README: &str = "Generated from Rust types; do not edit by hand.\n\
    Run `cargo +stable xtask codegen` from the repository root to regenerate.\n";

fn ts_config() -> ts_rs::Config {
    ts_rs::Config::new().with_large_int("number")
}

fn export(
    source: &str,
    generate: fn(&ts_rs::Config) -> Result<(), ts_rs::ExportError>,
) -> Result<(&str, Tree)> {
    let staging = tempfile::tempdir()?;
    let config = ts_config().with_out_dir(staging.path());
    generate(&config).with_context(|| format!("exporting {source} types"))?;
    Ok((source, tree::read(staging.path())?))
}

fn typescript() -> Result<Tree> {
    let mut files = tree::merge([
        export("protocol", spil_protocol::export_typescript)?,
        export("model", spil_model::schema::export_typescript)?,
        export("hub", spil_hub::export_typescript)?,
    ])?;
    // ts-rs leaves spaces before line breaks on documented fields.
    for bytes in files.values_mut() {
        let text = std::str::from_utf8(bytes)?;
        let mut clean = String::with_capacity(text.len());
        for line in text.lines() {
            clean.push_str(line.trim_end());
            clean.push('\n');
        }
        *bytes = clean.into_bytes();
    }
    let names = files
        .keys()
        .filter(|path| !path.contains('/'))
        .filter_map(|path| path.strip_suffix(".ts").map(str::to_owned))
        .collect();
    let methods = method_ts_signatures(&ts_config());
    let methods = render::methods_ts(&methods, &names);
    files.insert("methods.ts".into(), methods.into_bytes());
    files.insert("index.ts".into(), render::barrel(&files).into_bytes());
    files.insert("README.md".into(), README.as_bytes().to_vec());
    Ok(files)
}

fn schemas() -> Result<Tree> {
    let mut files = Tree::new();
    for (name, schema) in spil_model::schema::json_schemas() {
        let mut bytes = serde_json::to_vec_pretty(&schema)?;
        bytes.push(b'\n');
        files.insert(format!("{name}.schema.json"), bytes);
    }
    Ok(files)
}

pub(crate) fn run(root: &Path, check: bool) -> Result<()> {
    let mut changes = Vec::new();
    for (target, generated) in [("web/src/lib/gen", typescript()?), ("schemas", schemas()?)] {
        let path = root.join(target);
        if !check {
            tree::write(&path, &generated).with_context(|| format!("writing {target}"))?;
            continue;
        }
        let actual = tree::read(&path).with_context(|| format!("reading {target}"))?;
        let drift = tree::diff(&generated, &actual);
        if drift.is_empty() {
            continue;
        }
        for (kind, files) in [
            ("missing", drift.missing),
            ("stale", drift.stale),
            ("changed", drift.changed),
        ] {
            for file in files {
                changes.push(format!("{kind}: {target}/{file}"));
            }
        }
    }
    if !changes.is_empty() {
        bail!(
            "generated files are out of date; run `cargo +stable xtask codegen`\n{}",
            changes.join("\n")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn generated_modules_have_no_trailing_whitespace() -> Result<()> {
        for (path, bytes) in typescript()? {
            let module = std::str::from_utf8(&bytes)?;
            assert!(module.lines().all(|line| line.trim_end() == line), "{path}");
        }
        Ok(())
    }

    #[test]
    fn exports_the_wire_types_and_config_schemas_reproducibly() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        run(root, false)?;
        let ts = root.join("web/src/lib/gen");
        let schemas = root.join("schemas");
        assert!(ts.join("HealthResponse.ts").is_file());
        assert!(
            fs::read_to_string(ts.join("HealthResponse.ts"))?.contains("protocol_version: number")
        );
        assert!(fs::read_to_string(ts.join("StateDelta.ts"))?.contains("seq: number"));
        assert!(fs::read_to_string(ts.join("methods.ts"))?.contains("session.hello"));
        assert!(fs::read_to_string(ts.join("index.ts"))?.contains("./serde_json/JsonValue"));
        assert!(fs::read_to_string(ts.join("README.md"))?.contains("do not edit"));
        for (kind, schema) in spil_model::schema::json_schemas() {
            let contents = fs::read_to_string(schemas.join(format!("{kind}.schema.json")))?;
            assert_eq!(
                contents,
                format!("{}\n", serde_json::to_string_pretty(&schema)?)
            );
        }
        run(root, true)
    }

    #[test]
    fn check_reports_both_targets_without_repairing_them() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        assert!(run(root, true).is_err());
        assert!(!root.join("web").exists());
        run(root, false)?;
        let ts = root.join("web/src/lib/gen");
        let schemas = root.join("schemas");
        fs::remove_file(ts.join("methods.ts"))?;
        fs::write(ts.join("stale.ts"), "obsolete")?;
        fs::write(schemas.join("page.schema.json"), "{}")?;
        let error = run(root, true).unwrap_err().to_string();
        for line in [
            "missing: web/src/lib/gen/methods.ts",
            "stale: web/src/lib/gen/stale.ts",
            "changed: schemas/page.schema.json",
        ] {
            assert!(error.contains(line), "{error}");
        }
        assert!(!ts.join("methods.ts").exists());
        assert_eq!(fs::read_to_string(ts.join("stale.ts"))?, "obsolete");
        assert_eq!(fs::read_to_string(schemas.join("page.schema.json"))?, "{}");
        run(root, false)?;
        run(root, true)
    }
}

mod codegen;
mod render;
mod tree;

use std::path::Path;

use clap::Parser;

#[derive(Debug, Parser)]
enum Task {
    /// Generate TypeScript bindings and JSON Schemas from the Rust types.
    Codegen {
        /// Report missing, stale or changed files without updating them.
        #[arg(long)]
        check: bool,
    },
}

fn main() -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    match Task::parse() {
        Task::Codegen { check } => codegen::run(&root, check),
    }
}

//! External four-key deck. See docs/surface-sdk.md.

use anyhow::{Context, Result};
use spil_surface_sdk::{
    ControlContent, LayoutSelect, Render, SecretString, SurfaceClient, SurfaceDecl,
    protocol::{ControlDecl, ControlKind, DisplayTier, GridPos, GridSize},
};
use std::env;
use tokio::io::{AsyncBufReadExt, BufReader};

fn manifest() -> SurfaceDecl {
    SurfaceDecl {
        id: "terminal".into(),
        kind: "terminal".into(),
        grid: GridSize { cols: 4, rows: 1 },
        controls: (0..4)
            .map(|col| ControlDecl {
                id: (col + 1).to_string().into(),
                kind: ControlKind::Button,
                at: GridPos::cell(col, 0),
            })
            .collect(),
        display: DisplayTier::Rich,
    }
}

fn draw(view: &Render) {
    if !view.online() {
        match view.error {
            Some(error) => eprintln!("Offline: {error}. Retrying…"),
            None => eprintln!("Synchronizing…"),
        }
        return;
    }
    if let Some(info) = &view.layout {
        println!("Profile {:?} / {:?}", info.profile, info.title);
    }
    for (id, content) in &view.controls {
        match content {
            ControlContent::Rich(button) => {
                let status = if !button.available {
                    "unavailable"
                } else if button.active {
                    "active"
                } else {
                    "ready"
                };
                println!("{id}: {:?} ({status}, {:?})", button.label, button.activity);
            }
            ControlContent::Clear => println!("{id}: —"),
            other => println!("{id}: {other:?}"),
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let usage = "Set SPIL_HUB, SPIL_FINGERPRINT and SPIL_SURFACE_TOKEN, then enter 1–4, home, back or quit.";
    if env::args().nth(1).as_deref() == Some("--help") {
        println!("{usage}");
        return Ok(());
    }
    let client = SurfaceClient::connect(
        &env::var("SPIL_HUB").context(usage)?,
        &env::var("SPIL_FINGERPRINT").context(usage)?,
        SecretString::new(env::var("SPIL_SURFACE_TOKEN").map_err(|_| anyhow::anyhow!(usage))?),
        manifest(),
    )?;
    let mut render = client.watch();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    println!("Enter 1–4, home, back or quit.");
    draw(&render.borrow_and_update());
    loop {
        tokio::select! {
            result = render.changed() => {
                result?;
                draw(&render.borrow_and_update());
            }
            line = lines.next_line() => {
                let Some(line) = line? else { break };
                let result = match line.trim() {
                    "quit" => break,
                    "home" => client.select(LayoutSelect::Home).await,
                    "back" => client.select(LayoutSelect::Back).await,
                    key => client.tap(key).await,
                };
                if let Err(error) = result {
                    eprintln!("Input: {error}");
                }
            }
        }
    }
    Ok(())
}

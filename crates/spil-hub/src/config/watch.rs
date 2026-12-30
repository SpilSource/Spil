use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{path::PathBuf, sync::Weak, time::Duration};
use tokio::sync::mpsc;

use super::Editor;

pub(super) fn start(root: PathBuf, editor: Weak<Editor>) {
    let (wake, mut events) = mpsc::channel(1);
    let base = root.clone();
    let on_event = move |event: notify::Result<Event>| {
        let changed = match event {
            Err(_) => true,
            Ok(event) => {
                !matches!(event.kind, EventKind::Access(_))
                    && event.paths.iter().any(|path| {
                        let Ok(relative) = path.strip_prefix(&base) else {
                            return false;
                        };
                        matches!(
                            relative.iter().next().and_then(|p| p.to_str()),
                            Some(
                                "buttons"
                                    | "pages"
                                    | "profiles"
                                    | "connectors"
                                    | "contexts.yaml"
                                    | "machines.yaml"
                                    | "app-aliases.yaml"
                                    | "surfaces.yaml"
                                    | "templates.yaml"
                                    | "spil.lock"
                                    | "assets.lock.yaml"
                            )
                        )
                    })
            }
        };
        if changed {
            let _ = wake.try_send(());
        }
    };
    let watcher = RecommendedWatcher::new(on_event, Config::default().with_follow_symlinks(false))
        .and_then(|mut w| {
            w.watch(&root, RecursiveMode::Recursive)?;
            Ok(w)
        });
    if let Err(error) = &watcher {
        tracing::warn!(%error,"configuration notifications unavailable; using periodic scan");
    }
    tokio::spawn(async move {
        // A periodic scan also covers dropped notifications and Git-only changes.
        loop {
            if watcher.is_ok() && !events.is_closed() {
                if let Ok(Some(())) =
                    tokio::time::timeout(Duration::from_secs(30), events.recv()).await
                {
                    tokio::time::sleep(Duration::from_millis(350)).await;
                    let _ = events.try_recv();
                }
            } else {
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            let Some(editor) = editor.upgrade() else {
                break;
            };
            if let Err(error) = tokio::task::spawn_blocking(move || editor.reload()).await {
                tracing::error!(%error,"configuration worker failed");
            }
        }
    });
}

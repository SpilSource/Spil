use std::{sync::Arc, time::Duration};

use axum::http::StatusCode;
use spil_model::button::{ActionStep, Button};
use spil_protocol::render::Activity;
use tokio::sync::{mpsc, oneshot};

use super::{
    Change, Layout, Snapshot,
    scheduler::{Cancellation, Submission},
};
use crate::{AppState, config::Revision, security::HttpResult};

const OFFLINE: StatusCode = StatusCode::SERVICE_UNAVAILABLE;
const STALE: StatusCode = StatusCode::CONFLICT;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Shortcut {
    profile: spil_model::id::ProfileId,
    button: spil_model::id::ButtonId,
}

pub(crate) async fn shortcut(
    axum::extract::State(hub): axum::extract::State<AppState>,
    axum::Extension(peer): axum::Extension<crate::security::TlsPeer>,
    axum::Json(input): axum::Json<Shortcut>,
) -> HttpResult<StatusCode> {
    let security = hub.security()?;
    let lease = security.certificate(&peer).await?;
    if !hub
        .pc
        .as_ref()
        .is_some_and(|pc| pc.members().contains(&lease.device.name))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    security.limit("agent.press", 240).await?;
    let revision = hub.editor()?.active.borrow().clone();
    // Flattening also removes unplaced and profile-deleted buttons.
    let view = spil_model::profile::flatten(&revision.config, &input.profile)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let button = view
        .buttons
        .get(&input.button)
        .ok_or(StatusCode::NOT_FOUND)?;
    security.audit("agent.press", &lease.device.id).await?;
    test(&hub, &revision, button).await?;
    Ok(StatusCode::NO_CONTENT)
}

struct Job {
    hub: AppState,
    revision: Arc<Revision>,
    snapshot: Snapshot,
    button: Button,
    surface: Option<mpsc::Sender<Change>>,
}

impl Job {
    async fn execute(&self, cancel: Cancellation) -> HttpResult<()> {
        let steps = self.snapshot.steps(&self.button).ok_or(STALE)?;
        let editor = self.hub.config.as_ref().ok_or(OFFLINE)?;
        let mut active = editor.active.subscribe();
        for step in steps {
            if cancel.cancelled()
                || self.surface.as_ref().is_some_and(mpsc::Sender::is_closed)
                || !Arc::ptr_eq(&active.borrow(), &self.revision)
            {
                return Err(STALE);
            }
            match step {
                ActionStep::Delay { delay_ms } => {
                    let elapsed = tokio::select! {
                        result=cancel.delay(Duration::from_millis((*delay_ms).into()))=>result,
                        _=active.changed()=>false,
                        ()=async {match &self.surface {
                            Some(tx)=>tx.closed().await,
                            None=>std::future::pending().await,
                        }}=>false,
                    };
                    if !elapsed {
                        return Err(STALE);
                    }
                }
                ActionStep::Invoke(call) => {
                    self.snapshot
                        .invoke(&self.hub, &self.revision.config, call)
                        .await?;
                }
                _ => {
                    let tx = self
                        .surface
                        .as_ref()
                        .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
                    tx.send(Change::Step(step.clone()))
                        .await
                        .map_err(|_| STALE)?;
                }
            }
        }
        Ok(())
    }
}

pub(crate) async fn test(
    hub: &AppState,
    revision: &Arc<Revision>,
    button: &Button,
) -> HttpResult<()> {
    if button.all_steps().any(|s| {
        matches!(
            s,
            ActionStep::Navigate { .. } | ActionStep::Home | ActionStep::Back
        )
    }) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let studio = hub.subscribe().await.ok_or(OFFLINE)?;
    let snapshot = Snapshot::capture(hub, &revision.config, &studio.snapshot).await;
    let job = Job {
        hub: hub.clone(),
        revision: revision.clone(),
        snapshot,
        button: button.clone(),
        surface: None,
    };
    let (tx, rx) = oneshot::channel();
    let scheduler = &hub.config.as_ref().ok_or(OFFLINE)?.scheduler;
    scheduler.submit(
        button.id.clone(),
        button.press_policy,
        move |cancel| async move {
            let _ = tx.send(job.execute(cancel).await);
        },
    );
    rx.await.map_err(|_| STALE)?
}

impl Layout {
    pub(crate) async fn press(&self, hub: &AppState, index: usize) {
        let Some(id) = self
            .frame
            .as_ref()
            .and_then(|frame| frame.bindings.get(&index))
        else {
            return;
        };
        let Some(button) = self.view.buttons.get(id) else {
            return;
        };
        let Some(editor) = &hub.config else { return };
        let Some(studio) = hub.subscribe().await else {
            return;
        };
        let snapshot = Snapshot::capture(hub, &self.current.config, &studio.snapshot).await;
        // A release can race a failover, state transition or reload which is
        // already committed but hasn't reached the socket's receive loop.
        if snapshot != self.snapshot || !Arc::ptr_eq(&editor.active.borrow(), &self.current) {
            return;
        }
        let tx = self.send.clone();
        let job = Job {
            hub: hub.clone(),
            revision: self.current.clone(),
            snapshot,
            button: button.clone(),
            surface: Some(tx.clone()),
        };
        let outcome =
            editor
                .scheduler
                .submit(id.clone(), button.press_policy, move |cancel| async move {
                    let id = job.button.id.clone();
                    if tx
                        .send(Change::Activity(id.clone(), Activity::Pending))
                        .await
                        .is_err()
                    {
                        return;
                    }
                    let result = job.execute(cancel).await;
                    let activity = if result.is_ok() {
                        Activity::Done
                    } else {
                        Activity::Failed
                    };
                    let _ = tx.send(Change::Activity(id, activity)).await;
                });
        if outcome == Submission::Full {
            let _ = self
                .send
                .try_send(Change::Activity(id.clone(), Activity::Failed));
        }
    }
}

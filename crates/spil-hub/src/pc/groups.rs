use axum::http::StatusCode;
use spil_model::config::Config;
use spil_model::id::MachineGroupId;

use super::*;
use crate::security::HttpResult;

#[derive(Debug, Default)]
pub(super) struct Availability {
    ready: bool,
    changed_at: u64,
}

impl Registry {
    // OBS names are private to configured layouts, not the legacy PC stream.
    fn layout_snapshot(&self, group: &MachineGroup) -> (Arc<StateSnapshot>, u64) {
        let (mut snapshot, selection) = self.snapshot_for(group);
        if let Some((_, peer)) = self.select(group).0
            && let Some(entries) = &peer.entries
        {
            for (key, value) in entries.iter().filter(|(k, _)| k.starts_with("obs.")) {
                Arc::make_mut(&mut snapshot)
                    .entries
                    .insert(key.clone(), value.clone());
            }
        }
        (snapshot, selection)
    }

    pub(super) fn refresh_groups(&mut self) {
        let seq = *self.changes.borrow() + 1;
        // The socket removes peers before refresh. Keep readiness history for
        // every CLI member, including those currently between sessions.
        for (name, state) in &mut self.availability {
            let ready = self.peers.get(name).is_some_and(|p| p.entries.is_some());
            if ready != state.ready {
                state.ready = ready;
                state.changed_at = seq;
            }
        }
        self.changes.send_replace(seq);
    }

    pub(super) fn select<'a>(
        &'a self,
        group: &'a MachineGroup,
    ) -> (Option<(&'a str, &'a Peer)>, u64) {
        // Only the winner and higher-priority members can change this route.
        // Include offline members so a temporary takeover invalidates old taps
        // even if no layout observed it. State-only updates keep the token.
        let mut selection = 0;
        let active = group.members.iter().find_map(|name| {
            let state = self.availability.get(name)?;
            selection = selection.max(state.changed_at);
            let peer = self.peers.get(name)?;
            state.ready.then_some((name.as_str(), peer))
        });
        (active, selection)
    }

    pub(super) fn snapshot_for(&self, group: &MachineGroup) -> (Arc<StateSnapshot>, u64) {
        if group.id.as_str() == "pc" {
            return (self.snapshot.clone(), self.selection);
        }
        let (active, selection) = self.select(group);
        let snapshot = StateSnapshot {
            stream: group.id.as_str().into(),
            seq: (*self.changes.borrow()).min(MAX_SEQUENCE),
            entries: project(active),
        };
        (Arc::new(snapshot), selection)
    }
}

impl Pc {
    pub(crate) fn group_changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub(crate) async fn groups(
        &self,
        config: &Config,
    ) -> BTreeMap<String, (Arc<StateSnapshot>, u64)> {
        let registry = self.registry.lock().await;
        let mut groups = BTreeMap::from([("pc".into(), registry.layout_snapshot(&self.group))]);
        for group in config
            .machines
            .values()
            .filter(|g| !matches!(g.id.as_str(), "mock" | "pc" | "obs"))
        {
            groups.insert(group.id.to_string(), registry.layout_snapshot(group));
        }
        groups
    }

    pub(crate) async fn invoke_group(
        &self,
        group: &str,
        config: &Config,
        machine: &str,
        selection: u64,
        action: ActionInvoke,
    ) -> HttpResult<ActionPhase> {
        if group == "pc" {
            return self.invoke(machine, selection, action).await;
        }
        let id = MachineGroupId::new(group).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let group = config
            .machines
            .get(&id)
            .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
        self.invoke_on(group, machine, selection, action).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;

    async fn setup() -> (AppState, Config) {
        let hub = AppState::open(":memory:")
            .await
            .unwrap()
            .with_paired_pc(
                vec!["main".into(), "linux".into(), "win".into()],
                PcBindings::default(),
            )
            .unwrap();
        let config = serde_json::from_value(json!({"machines": {
            "pc": {"id":"pc","members":["win"]},
            "desk": {"id":"desk","members":["other","win","linux"]},
            "disabled": {"id":"disabled","members":["other"]}
        }}))
        .unwrap();
        (hub, config)
    }

    async fn connect(pc: &Pc, name: &str) -> mpsc::Receiver<ActionInvoke> {
        let (send, commands) = mpsc::channel(1);
        pc.registry.lock().await.peers.insert(
            name.into(),
            Peer {
                actions: vec!["media.play_pause".into()],
                catalog: Default::default(),
                entries: None,
                send,
            },
        );
        commands
    }

    fn state(os: &str, focus: &str) -> Option<Entries> {
        Some(Entries::from([
            ("os".into(), StateValue::Known(json!(os))),
            ("focused_app".into(), StateValue::Known(json!(focus))),
        ]))
    }

    fn action() -> ActionInvoke {
        ActionInvoke {
            invocation: "test".into(),
            action: "media.play_pause".into(),
            params: json!({}),
        }
    }

    async fn disconnect(pc: &Pc, name: &str) {
        let mut registry = pc.registry.lock().await;
        registry.peers.remove(name);
        registry.refresh(&pc.group);
    }

    #[tokio::test]
    async fn configured_order_is_limited_to_enabled_ready_members_and_pc_is_reserved() {
        let (hub, config) = setup().await;
        let pc = hub.pc.unwrap();
        for name in ["main", "linux", "other"] {
            connect(&pc, name).await;
            pc.update(name, state("linux", "editor")).await;
        }
        connect(&pc, "win").await;
        let before = pc.groups(&config).await;
        let mut changes = pc.group_changes();
        assert_eq!(before.len(), 3);
        assert_eq!(before["pc"], pc.selected().await);
        assert_eq!(
            before["pc"].0.entries["machine"],
            StateValue::Known(json!("main"))
        );
        assert_eq!(before["disabled"].0.entries["machine"], StateValue::Unknown);
        assert_eq!(
            before["desk"].0.entries["machine"],
            StateValue::Known(json!("linux"))
        );
        pc.update("win", state("windows", "game.exe")).await;
        assert!(changes.has_changed().unwrap());
        changes.borrow_and_update();
        let after = pc.groups(&config).await;
        assert_eq!(after["pc"], before["pc"]);
        let desk = &after["desk"].0;
        assert_eq!(desk.stream.as_str(), "desk");
        assert_eq!(desk.entries["machine"], StateValue::Known(json!("win")));
        assert_eq!(desk.entries["os"], StateValue::Known(json!("windows")));
        assert_eq!(
            desk.entries["focused_app"],
            StateValue::Known(json!("game.exe"))
        );
        assert_eq!(
            desk.entries["actions"],
            StateValue::Known(json!(["media.play_pause"]))
        );
        assert_eq!(desk.entries["volume"], StateValue::Unknown);
        disconnect(&pc, "win").await;
        assert!(changes.has_changed().unwrap());
        assert_eq!(
            pc.groups(&config).await["desk"].0.entries,
            before["desk"].0.entries
        );
    }

    #[tokio::test]
    async fn stale_taps_fail_even_without_an_intermediate_layout_read() {
        let (hub, config) = setup().await;
        let pc = hub.pc.unwrap();
        let mut commands = connect(&pc, "linux").await;
        pc.update("linux", state("linux", "editor")).await;
        let first = pc.groups(&config).await["desk"].1;
        connect(&pc, "win").await;
        pc.update("win", state("windows", "game.exe")).await;
        disconnect(&pc, "win").await;
        assert_eq!(
            pc.invoke_group("desk", &config, "linux", first, action())
                .now_or_never(),
            Some(Err(StatusCode::CONFLICT))
        );
        assert!(commands.try_recv().is_err());
        let second = pc.groups(&config).await["desk"].1;
        disconnect(&pc, "linux").await;
        let mut replacement = connect(&pc, "linux").await;
        pc.update("linux", state("linux", "editor")).await;
        assert_eq!(
            pc.invoke_group("desk", &config, "linux", second, action())
                .now_or_never(),
            Some(Err(StatusCode::CONFLICT))
        );
        assert!(replacement.try_recv().is_err());
    }

    #[tokio::test]
    async fn focus_and_lower_priority_changes_preserve_the_route_and_share_the_busy_slot() {
        let (hub, config) = setup().await;
        let pc = hub.pc.as_ref().unwrap();
        let mut main = connect(pc, "main").await;
        pc.update("main", state("linux", "editor")).await;
        let mut win = connect(pc, "win").await;
        pc.update("win", state("windows", "game.exe")).await;
        let groups = pc.groups(&config).await;
        let changes = pc.group_changes();
        pc.update("win", state("windows", "chat.exe")).await;
        assert!(changes.has_changed().unwrap());
        connect(pc, "linux").await;
        pc.update("linux", state("linux", "editor")).await;
        let invoke = pc.invoke_group("desk", &config, "win", groups["desk"].1, action());
        tokio::pin!(invoke);
        assert!(invoke.as_mut().now_or_never().is_none());
        assert_eq!(win.try_recv().unwrap().action, "media.play_pause");
        assert_eq!(
            pc.invoke("main", groups["pc"].1, action()).await,
            Err(StatusCode::CONFLICT)
        );
        assert!(main.try_recv().is_err());
        pc.transition("win", ActionPhase::Running, &hub).await;
        pc.transition("win", ActionPhase::Done, &hub).await;
        assert_eq!(invoke.await, Ok(ActionPhase::Done));
    }
}

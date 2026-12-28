//! Traits and helpers for writing Spil connectors, in-process or external.

mod catalog;
mod client;

use std::{collections::BTreeMap, fmt, sync::Arc};

use spil_protocol::{
    ActionInvoke, ActionPhase, Capabilities, CatalogPage, CatalogQuery, ConnectorEvent, StateValue,
};
use tokio::sync::{broadcast, mpsc, oneshot, watch};

pub use catalog::{CatalogError, catalog_search};
pub use client::{Client, ClientError};

/// One invocation and its single terminal reply. A closed reply channel means the
/// caller has gone away; skip queued work that has not yet started.
pub type ActionRequest = (ActionInvoke, oneshot::Sender<ActionPhase>);
pub type ActionSender = mpsc::Sender<ActionRequest>;
/// The current complete set of connector-relative keys. `None` means offline.
pub type StateReceiver = watch::Receiver<Option<Arc<BTreeMap<String, StateValue>>>>;

/// Object-safe port shared by in-process workers and external connector proxies.
/// Accessors return handles to the same worker, never a new worker per call.
pub trait Connector: Send + Sync {
    fn id(&self) -> &str;
    fn capabilities(&self) -> Capabilities;
    fn actions(&self) -> ActionSender;
    fn state(&self) -> StateReceiver;
    /// Subscribe to future, non-replayed events.
    fn events(&self) -> Option<broadcast::Receiver<ConnectorEvent>> {
        None
    }
    /// Override for catalogs larger than the declarations in `session.hello`.
    fn search(&self, query: &CatalogQuery) -> Result<CatalogPage, CatalogError> {
        catalog_search(&self.capabilities(), query)
    }
}

/// Adapter for a worker with static declarations and bounded Tokio channels.
#[derive(Clone)]
pub struct ChannelConnector {
    id: String,
    capabilities: Arc<Capabilities>,
    actions: ActionSender,
    state: StateReceiver,
    events: Option<broadcast::Sender<ConnectorEvent>>,
}

impl fmt::Debug for ChannelConnector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChannelConnector")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl ChannelConnector {
    pub fn new(
        id: impl Into<String>,
        capabilities: Capabilities,
        actions: ActionSender,
        state: StateReceiver,
    ) -> Self {
        Self {
            id: id.into(),
            capabilities: Arc::new(capabilities),
            actions,
            state,
            events: None,
        }
    }

    #[must_use]
    pub fn with_events(mut self, sender: broadcast::Sender<ConnectorEvent>) -> Self {
        self.events = Some(sender);
        self
    }
}

impl Connector for ChannelConnector {
    fn id(&self) -> &str {
        &self.id
    }
    fn capabilities(&self) -> Capabilities {
        self.capabilities.as_ref().clone()
    }
    fn actions(&self) -> ActionSender {
        self.actions.clone()
    }
    fn state(&self) -> StateReceiver {
        self.state.clone()
    }
    fn events(&self) -> Option<broadcast::Receiver<ConnectorEvent>> {
        self.events.as_ref().map(broadcast::Sender::subscribe)
    }
    fn search(&self, query: &CatalogQuery) -> Result<CatalogPage, CatalogError> {
        catalog_search(&self.capabilities, query)
    }
}

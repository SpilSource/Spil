use std::{collections::BTreeMap, sync::Arc};

use serde::Deserialize;
use serde_json::{Number, Value};
use spil_protocol::StateValue;

use super::{Catalog, Error, State, service::entity_id};

pub(super) const MAX_ENTITIES: usize = 20_000;

#[derive(Deserialize)]
struct Entity {
    entity_id: String,
    state: String,
    last_updated: Option<String>,
}

impl Entity {
    fn validate(&self) -> Result<(), Error> {
        if !entity_id(&self.entity_id) {
            return Err(Error::Protocol);
        }
        if self.state.len() > 1024 || self.last_updated.as_ref().is_some_and(|s| s.len() > 64) {
            return Err(Error::Limit);
        }
        Ok(())
    }

    fn value(self) -> StateValue {
        let domain = self.entity_id.split('.').next().unwrap_or_default();
        if matches!(self.state.as_str(), "unknown" | "unavailable") {
            return StateValue::Unknown;
        }
        let value = match (domain, self.state.as_str()) {
            ("input_text" | "text" | "input_select" | "select", _) => Value::String(self.state),
            (_, "on" | "true") => Value::Bool(true),
            (_, "off" | "false") => Value::Bool(false),
            ("sensor" | "input_number" | "number" | "counter" | "zone", s) => {
                match s.parse::<Number>() {
                    Ok(n) => Value::Number(n),
                    Err(_) => Value::String(self.state),
                }
            }
            _ => Value::String(self.state),
        };
        StateValue::Known(value)
    }
}

#[derive(Deserialize)]
pub(super) struct Snapshot {
    result: Vec<Entity>,
}

#[derive(Deserialize)]
pub(super) struct Change {
    pub(super) entity_id: String,
    // Explicit null removes an entity. A missing field is a malformed event.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    new_state: Option<Entity>,
}

impl Snapshot {
    pub(super) fn merge(self, mut changes: BTreeMap<String, Change>) -> Result<Catalog, Error> {
        if self.result.len() > MAX_ENTITIES {
            return Err(Error::Limit);
        }
        let mut catalog = Catalog::new();
        for entity in self.result {
            entity.validate()?;
            if let Some(change) = changes.get(&entity.entity_id) {
                let Some(new) = &change.new_state else {
                    continue;
                };
                // HA emits UTC ISO timestamps. Keep the event unless the
                // snapshot demonstrably includes a more recent state.
                let newer = matches!((&new.last_updated, &entity.last_updated),
                    (Some(a), Some(b)) if b > a);
                if !newer {
                    continue;
                }
                changes.remove(&entity.entity_id);
            }
            catalog.insert(entity.entity_id.clone(), entity.value());
        }
        for (id, change) in changes {
            if let Some(entity) = change.new_state {
                catalog.insert(id, entity.value());
            }
        }
        if catalog.len() > MAX_ENTITIES {
            return Err(Error::Limit);
        }
        Ok(catalog)
    }
}

impl Change {
    pub(super) fn parse(text: &str) -> Result<Self, Error> {
        #[derive(Deserialize)]
        struct Frame {
            event: Event,
        }
        #[derive(Deserialize)]
        struct Event {
            event_type: String,
            data: Change,
        }

        let Frame { event } = serde_json::from_str(text).map_err(|_| Error::Protocol)?;
        let change = event.data;
        if event.event_type != "state_changed" || !entity_id(&change.entity_id) {
            return Err(Error::Protocol);
        }
        if let Some(entity) = &change.new_state {
            entity.validate()?;
            if entity.entity_id != change.entity_id {
                return Err(Error::Protocol);
            }
        }
        Ok(change)
    }

    pub(super) fn publish(self, state: &State) -> Result<(), Error> {
        let value = self.new_state.map(Entity::value);
        let mut result = Ok(());
        state.send_if_modified(|slot| {
            let Some(catalog) = slot else { return false };
            let old = catalog.get(&self.entity_id);
            if old == value.as_ref() {
                return false;
            }
            if old.is_none() && catalog.len() >= MAX_ENTITIES {
                result = Err(Error::Limit);
                return false;
            }
            let catalog = Arc::make_mut(catalog);
            if let Some(value) = value {
                catalog.insert(self.entity_id, value);
            } else {
                catalog.remove(&self.entity_id);
            }
            true
        });
        result
    }
}

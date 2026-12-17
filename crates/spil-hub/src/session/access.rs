use crate::{api::devices::DeviceInfo, deck::Deck};

const PC_IDS: [&str; 12] = [
    "pc.play",
    "pc.previous",
    "pc.next",
    "pc.stop",
    "pc.quieter",
    "pc.louder",
    "pc.mute",
    "pc.focus",
    "pc.shortcut1",
    "pc.shortcut2",
    "pc.shortcut3",
    "pc.shortcut4",
];

// Permissions follow the hub's binding, never a caller-supplied control ID.
pub(super) fn allowed(device: Option<&DeviceInfo>, pc: bool, index: usize) -> bool {
    let Some(device) = device else {
        return true;
    };
    let id = if pc {
        PC_IDS.get(index).copied()
    } else {
        Deck::button_id(index)
    };
    id.is_some_and(|id| device.buttons.is_empty() || device.buttons.iter().any(|b| b == id))
}

impl DeviceInfo {
    pub(super) fn visible(&self, pc: bool, key: &str) -> bool {
        if self.buttons.is_empty() {
            return true;
        }
        if !pc {
            return self.buttons.iter().any(|id| id == key);
        }
        match key {
            "machine" | "os" => true,
            "focused_app" => allowed(Some(self), true, 7),
            "volume" => allowed(Some(self), true, 4) || allowed(Some(self), true, 5),
            "muted" => allowed(Some(self), true, 6),
            _ => false,
        }
    }
}

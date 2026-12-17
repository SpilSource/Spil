use spil_platform::{Input, Key, KeyChord, Modifier, NamedKey, PlatformError};
use wayland_client::protocol::wl_registry::{Event, WlRegistry};
use wayland_client::{Connection, Dispatch, QueueHandle};

use crate::command::Tool;

#[derive(Default)]
struct Registry {
    seat: bool,
    keyboard: bool,
}

impl Dispatch<WlRegistry, ()> for Registry {
    fn event(
        state: &mut Self,
        _: &WlRegistry,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Event::Global { interface, .. } = event {
            state.seat |= interface == "wl_seat";
            state.keyboard |= interface == "zwp_virtual_keyboard_manager_v1";
        }
    }
}

pub(super) fn keyboard_available() -> bool {
    // Never consume an inherited, single-use socket intended for a Wayland client.
    if std::env::var_os("WAYLAND_SOCKET").is_some() {
        return false;
    }
    let Ok(connection) = Connection::connect_to_env() else {
        return false;
    };
    let mut queue = connection.new_event_queue();
    let _registry = connection.display().get_registry(&queue.handle(), ());
    let mut state = Registry::default();
    queue.roundtrip(&mut state).is_ok() && state.seat && state.keyboard
}

pub(super) struct Wtype(pub(super) Tool);

impl Input for Wtype {
    fn press_chord(&self, chord: &KeyChord) -> Result<(), PlatformError> {
        let key = keysym(chord.key())?;
        let modifiers: Vec<_> = chord
            .modifiers()
            .map(|modifier| match modifier {
                Modifier::Ctrl => "ctrl",
                Modifier::Shift => "shift",
                Modifier::Alt => "alt",
                Modifier::Meta => "logo",
            })
            .collect();
        let mut args = Vec::new();
        for &modifier in &modifiers {
            args.extend(["-M", modifier]);
        }
        args.extend(["-k", &key]);
        for &modifier in modifiers.iter().rev() {
            args.extend(["-m", modifier]);
        }
        self.0.run(&args)
    }

    fn type_text(&self, text: &str) -> Result<(), PlatformError> {
        if text.contains('\0') {
            return Err(PlatformError::InvalidArgument("NUL in text".into()));
        }
        self.0.run(&["--", text])
    }
}

fn keysym(key: Key) -> Result<String, PlatformError> {
    let name = match key {
        Key::Char(c) if !c.is_control() => return Ok(format!("U{:04X}", u32::from(c))),
        Key::Char(_) => return Err(PlatformError::InvalidArgument("control character".into())),
        Key::Named(named) => match named {
            NamedKey::Enter => "Return",
            NamedKey::Escape => "Escape",
            NamedKey::Tab => "Tab",
            NamedKey::Space => "space",
            NamedKey::Backspace => "BackSpace",
            NamedKey::Delete => "Delete",
            NamedKey::Insert => "Insert",
            NamedKey::Home => "Home",
            NamedKey::End => "End",
            NamedKey::PageUp => "Page_Up",
            NamedKey::PageDown => "Page_Down",
            NamedKey::Up => "Up",
            NamedKey::Down => "Down",
            NamedKey::Left => "Left",
            NamedKey::Right => "Right",
            NamedKey::Function(n @ 1..=24) => return Ok(format!("F{n}")),
            NamedKey::Function(_) => {
                return Err(PlatformError::InvalidArgument("expected F1..F24".into()));
            }
        },
    };
    Ok(name.into())
}

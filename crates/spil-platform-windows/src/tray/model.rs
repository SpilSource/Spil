use std::sync::{Arc, Mutex};

use spil_platform::{MenuCallback, TrayMenuItem};

#[derive(Default)]
pub(super) struct Menus(Mutex<Option<Arc<Menu>>>);

struct Menu {
    items: Vec<TrayMenuItem>,
    on_select: MenuCallback,
}

impl Menus {
    fn current(&self) -> Option<Arc<Menu>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(super) fn replace(&self, items: Vec<TrayMenuItem>, on_select: MenuCallback) {
        self.update(Some(Arc::new(Menu { items, on_select })));
    }

    pub(super) fn clear(&self) {
        self.update(None);
    }

    fn update(&self, next: Option<Arc<Menu>>) {
        // A callback's captures may also run code on drop.
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let previous = std::mem::replace(&mut *current, next);
        drop(current);
        drop(previous);
    }

    pub(super) fn choose(&self, popup: impl FnOnce(&[TrayMenuItem]) -> i32) {
        let Some(menu) = self.current() else { return };
        if menu.items.is_empty() {
            return;
        }
        // TPM_RETURNCMD returns a one-based position, or zero on cancellation.
        let Ok(command) = usize::try_from(popup(&menu.items)) else {
            return;
        };
        let Some(item) = command.checked_sub(1).and_then(|i| menu.items.get(i)) else {
            return;
        };
        // A replacement may reuse positions, IDs or even the same callback. Only
        // the actual snapshot shown to the user can authorize this selection.
        if self
            .current()
            .is_some_and(|current| Arc::ptr_eq(&menu, &current))
        {
            (menu.on_select)(&item.id);
        }
    }
}

pub(super) fn label(text: &str) -> Vec<u16> {
    let mut literal = String::new();
    for ch in text.chars() {
        match ch {
            '&' => literal.push_str("&&"),
            '\0' => literal.push_str("\\0"),
            c if c.is_control() => literal.extend(c.escape_default()),
            c => literal.push(c),
        }
    }
    literal.encode_utf16().chain([0]).collect()
}

pub(super) fn fixed<const N: usize>(text: &str) -> [u16; N] {
    let mut buffer = [0; N];
    let mut used = 0;
    for ch in text.chars() {
        if used + ch.len_utf16() >= N {
            break;
        }
        let ch = if ch == '\0' {
            char::REPLACEMENT_CHARACTER
        } else {
            ch
        };
        used += ch.encode_utf16(&mut buffer[used..]).len();
    }
    buffer
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn item(id: &str) -> TrayMenuItem {
        TrayMenuItem {
            id: id.into(),
            label: format!("Approve {id}"),
        }
    }

    #[test]
    fn replacing_an_open_popup_invalidates_its_selection() {
        let menus = Menus::default();
        let (send, received) = mpsc::channel();
        let callback: MenuCallback = Arc::new(move |id| send.send(id.to_owned()).unwrap());
        menus.replace(vec![item("old")], callback.clone());
        menus.choose(|items| {
            assert_eq!(items, [item("old")]);
            menus.replace(vec![item("new")], callback);
            1
        });
        for result in [0, -1, 2] {
            menus.choose(|_| result);
        }
        assert!(received.try_recv().is_err());
        menus.choose(|_| 1);
        assert_eq!(received.try_recv().as_deref(), Ok("new"));
    }

    #[test]
    fn callback_can_replace_itself_and_change_the_ids() {
        let menus = Arc::new(Menus::default());
        let weak = Arc::downgrade(&menus);
        let (send, received) = mpsc::channel();
        menus.replace(
            vec![item("deny"), item("approve")],
            Arc::new(move |id| {
                send.send(id.to_owned()).unwrap();
                let send = send.clone();
                weak.upgrade().unwrap().replace(
                    vec![item("done")],
                    Arc::new(move |id| send.send(id.to_owned()).unwrap()),
                );
            }),
        );
        menus.choose(|_| 2);
        menus.choose(|_| 1);
        assert_eq!(received.try_iter().collect::<Vec<_>>(), ["approve", "done"]);
    }

    #[test]
    fn win32_menu_syntax_cannot_hide_or_reformat_the_action() {
        assert_eq!(
            String::from_utf16(&label("A&B\tC\0D\nE")).unwrap(),
            "A&&B\\tC\\0D\\nE\0"
        );
    }

    #[test]
    fn shell_buffers_terminate_without_splitting_surrogates() {
        assert_eq!(fixed::<4>("a🦀!"), [97, 0xd83e, 0xdd80, 0]);
        assert_eq!(fixed::<3>("a🦀!"), [97, 0, 0]);
        assert_eq!(fixed::<4>("a\0b"), [97, 0xfffd, 98, 0]);
    }
}

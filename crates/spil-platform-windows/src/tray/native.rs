use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use spil_platform::{PlatformError, TrayMenuItem, TrayStatus};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Controls::WC_STATICW;
use windows::Win32::UI::Shell::{
    DefSubclassProc, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_RESPECT_QUIET_TIME,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFY_ICON_MESSAGE, NOTIFYICONDATAW, SetWindowSubclass,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DestroyWindow, DispatchMessageW, EndMenu,
    GetCursorPos, GetMessageW, IDI_ERROR, IDI_INFORMATION, IDI_WARNING, LoadIconW, MF_STRING, MSG,
    PostMessageW, PostQuitMessage, RegisterWindowMessageW, SetForegroundWindow, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CLOSE, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{Owned, PCWSTR, w};

use super::model::{Menus, fixed, label};

const TRAY_EVENT: u32 = WM_APP + 1;
const SHOW_MENU: u32 = WM_APP + 2;
const RESTORE: u32 = WM_APP + 3;
const STOP: u32 = WM_APP + 4;

fn unavailable(error: impl std::fmt::Display) -> PlatformError {
    PlatformError::Unavailable(format!("Windows tray: {error}"))
}

pub(super) struct Session {
    // Opaque cross-thread window identifier. Only the pump owns/destroys the HWND.
    hwnd: usize,
    worker: Option<JoinHandle<()>>,
    status: Arc<Mutex<TrayStatus>>,
}

impl Session {
    pub(super) fn start(menus: Arc<Menus>) -> Result<Self, PlatformError> {
        let status = Arc::new(Mutex::new(TrayStatus::Offline));
        let current = status.clone();
        let (ready, started) = mpsc::sync_channel(0);
        let worker = thread::Builder::new()
            .name("spil-tray".into())
            .spawn(move || match Window::create() {
                Ok(window) => {
                    if ready.send(Ok(window.0.0 as usize)).is_ok() {
                        window.run(&menus, &current);
                    }
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            })?;
        let hwnd = started.recv().map_err(unavailable)??;
        Ok(Self {
            hwnd,
            worker: Some(worker),
            status,
        })
    }

    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as _)
    }

    pub(super) fn set_status(&self, status: TrayStatus) -> Result<(), PlatformError> {
        let mut current = self.status.lock().unwrap_or_else(|e| e.into_inner());
        icon(self.hwnd(), NIM_MODIFY, status)?;
        *current = status;
        Ok(())
    }

    pub(super) fn notify(&self, title: &str, body: &str) -> Result<(), PlatformError> {
        shell(
            NIM_MODIFY,
            &NOTIFYICONDATAW {
                uFlags: NIF_INFO,
                dwInfoFlags: NIIF_INFO | NIIF_RESPECT_QUIET_TIME,
                szInfoTitle: fixed(title),
                szInfo: fixed(body),
                ..identity(self.hwnd())
            },
        )
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if post(self.hwnd(), STOP).is_ok()
            && let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            // A callback can release the last platform reference on the pump itself.
            let _ = worker.join();
        }
    }
}

fn identity(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

#[allow(unsafe_code)]
fn shell(operation: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> Result<(), PlatformError> {
    // SAFETY: cbSize matches the initialized structure. Its inline strings are
    // terminated, and the shell copies the data before returning.
    if unsafe { Shell_NotifyIconW(operation, data) }.as_bool() {
        Ok(())
    } else {
        Err(unavailable("Shell_NotifyIconW failed"))
    }
}

#[allow(unsafe_code)]
fn icon(
    hwnd: HWND,
    operation: NOTIFY_ICON_MESSAGE,
    status: TrayStatus,
) -> Result<(), PlatformError> {
    let (resource, tip) = match status {
        TrayStatus::Connected => (IDI_INFORMATION, "Spil — Connected"),
        TrayStatus::Degraded => (IDI_WARNING, "Spil — Degraded"),
        TrayStatus::Offline => (IDI_ERROR, "Spil — Offline"),
    };
    // SAFETY: predefined system resources return shared icons, never DestroyIcon.
    let handle = unsafe { LoadIconW(None, resource) }.map_err(unavailable)?;
    shell(
        operation,
        &NOTIFYICONDATAW {
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
            hIcon: handle,
            szTip: fixed(tip),
            uCallbackMessage: TRAY_EVENT,
            ..identity(hwnd)
        },
    )
}

struct Window(HWND);

impl Window {
    #[allow(unsafe_code)]
    fn create() -> Result<Self, PlatformError> {
        // A hidden top-level window receives TaskbarCreated after Explorer restarts.
        // SAFETY: the built-in class and title are static wide strings. No parent,
        // menu or caller-owned data is passed to the window procedure.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                WC_STATICW,
                w!("Spil"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
        }
        .map_err(unavailable)?;
        let window = Self(hwnd);
        // SAFETY: this thread owns hwnd. The subclass receives only a numeric
        // message ID, and its function pointer remains valid until destruction.
        unsafe {
            let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
            if taskbar == 0
                || !SetWindowSubclass(hwnd, Some(subclass), 1, taskbar as usize).as_bool()
            {
                return Err(unavailable("cannot register tray events"));
            }
        }
        icon(hwnd, NIM_ADD, TrayStatus::Offline)?;
        Ok(window)
    }

    #[allow(unsafe_code)]
    fn run(&self, menus: &Menus, status: &Mutex<TrayStatus>) {
        let mut msg = MSG::default();
        // SAFETY: GetMessageW writes a live MSG on this window's owning thread.
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
            if msg.hwnd == self.0 && msg.message == SHOW_MENU {
                // Never enter user code through an extern "system" frame.
                menus.choose(|items| popup(self.0, items).unwrap_or(0));
            } else if msg.hwnd == self.0 && msg.message == RESTORE {
                let current = status.lock().unwrap_or_else(|e| e.into_inner());
                let _ = icon(self.0, NIM_ADD, *current);
            } else {
                // SAFETY: dispatch only messages provided by GetMessageW above.
                unsafe { DispatchMessageW(&msg) };
            }
        }
    }
}

impl Drop for Window {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        let _ = shell(NIM_DELETE, &identity(self.0));
        // SAFETY: only the creating thread owns Window, including on startup errors.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

#[allow(unsafe_code)]
fn post(hwnd: HWND, message: u32) -> windows::core::Result<()> {
    // SAFETY: private messages carry no pointers or borrowed state.
    unsafe { PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0)) }
}

#[allow(unsafe_code)]
unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    taskbar: usize,
) -> LRESULT {
    match message {
        TRAY_EVENT if matches!(lparam.0 as u32, WM_LBUTTONUP | WM_RBUTTONUP) => {
            let _ = post(hwnd, SHOW_MENU);
        }
        m if m == taskbar as u32 => {
            let _ = post(hwnd, RESTORE);
        }
        STOP => {
            // SAFETY: shutdown also runs in TrackPopupMenu's nested message loop.
            // Both calls apply only to this dedicated window thread.
            unsafe {
                let _ = EndMenu();
                PostQuitMessage(0);
            }
        }
        WM_CLOSE => {} // Only Session can initiate destruction.
        // SAFETY: forward the subclass callback's original arguments unmodified.
        _ => return unsafe { DefSubclassProc(hwnd, message, wparam, lparam) },
    }
    LRESULT(0)
}

#[allow(unsafe_code)]
fn popup(hwnd: HWND, items: &[TrayMenuItem]) -> windows::core::Result<i32> {
    // SAFETY: the returned menu has a single owner on the window thread.
    let menu = unsafe { Owned::new(CreatePopupMenu()?) };
    for (index, item) in items.iter().enumerate() {
        let text = label(&item.label);
        // SAFETY: MF_STRING copies the terminated label during the call.
        unsafe { AppendMenuW(*menu, MF_STRING, index + 1, PCWSTR(text.as_ptr())) }?;
    }
    let mut point = POINT::default();
    // SAFETY: the cursor position is writable, and both handles stay live for
    // the modal call. TPM_RETURNCMD returns an ID instead of posting WM_COMMAND.
    let selected = unsafe {
        GetCursorPos(&mut point)?;
        let _ = SetForegroundWindow(hwnd);
        TrackPopupMenu(
            *menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        )
    };
    // Required by TrackPopupMenu for dismissal on subsequent tray clicks.
    let _ = post(hwnd, WM_NULL);
    Ok(selected.0)
}

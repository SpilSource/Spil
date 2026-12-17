use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;

use spil_platform::{FocusCallback, FocusedWindow, PlatformError, Subscription, WindowInfo};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, GetMessageW, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    WINEVENT_OUTOFCONTEXT, WM_APP,
};
use windows::core::Owned;

use crate::process;

#[derive(Debug)]
pub(crate) struct Foreground;

impl FocusedWindow for Foreground {
    #[allow(unsafe_code)]
    fn current(&self) -> Result<Option<WindowInfo>, PlatformError> {
        // SAFETY: This returns a borrowed HWND or null, both handled by window().
        window(unsafe { GetForegroundWindow() })
    }

    fn watch(&self, on_change: FocusCallback) -> Result<Subscription, PlatformError> {
        let (ready, started) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let worker = thread::Builder::new()
            .name("spil-foreground".into())
            .spawn(move || {
                let (id, _hook) = match install_hook() {
                    Ok(installed) => installed,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready.send(Ok(id)).is_ok() {
                    watch_events(on_change, &stop);
                }
            })?;
        let id = started.recv().map_err(|_| {
            PlatformError::Unavailable("foreground watcher failed to start".into())
        })??;

        Ok(Subscription::new(move || {
            // A callback may drop its own subscription, so never join it here.
            cancelled.store(true, Ordering::Release);
            if !worker.is_finished() {
                post(id, WAKE, LPARAM(0));
            }
        }))
    }
}

#[allow(unsafe_code)]
fn window(hwnd: HWND) -> Result<Option<WindowInfo>, PlatformError> {
    if hwnd.is_invalid() {
        return Ok(None);
    }
    let mut pid = 0;
    // SAFETY: The optional out pointer is valid for this call. Win32 validates
    // the borrowed HWND, which can disappear between a focus event and lookup.
    if unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) } == 0 {
        return Ok(None);
    }
    let process_name = process::name(pid)?;
    // SAFETY: The slice carries its own writable length, including room for
    // NUL. A changing caption can be truncated but cannot overrun it.
    let title = unsafe {
        let len = GetWindowTextLengthW(hwnd).clamp(0, 32_767) as usize;
        let mut title = vec![0u16; len + 1];
        let copied = GetWindowTextW(hwnd, &mut title);
        String::from_utf16_lossy(&title[..copied as usize])
    };
    Ok(Some(WindowInfo {
        process_name,
        title,
    }))
}

const CHANGED: u32 = WM_APP;
const WAKE: u32 = WM_APP + 1;

#[allow(unsafe_code)]
fn install_hook() -> Result<(u32, Owned<HWINEVENTHOOK>), PlatformError> {
    // SAFETY: PeekMessage creates this thread's message queue before the ID
    // is published. Out-of-context delivery uses our static callback on this
    // thread only. Owned unregisters the hook here on the installing thread.
    unsafe {
        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        if hook.is_invalid() {
            return Err(PlatformError::Unavailable("SetWinEventHook failed".into()));
        }
        Ok((GetCurrentThreadId(), Owned::new(hook)))
    }
}

#[allow(unsafe_code)]
extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    // SAFETY: The thread ID is read on the hook thread. Queue only the handle
    // value so user callbacks cannot reenter or unwind across the Win32 ABI.
    post(
        unsafe { GetCurrentThreadId() },
        CHANGED,
        LPARAM(hwnd.0 as isize),
    );
}

#[allow(unsafe_code)]
fn post(thread: u32, event: u32, value: LPARAM) {
    // SAFETY: Private thread messages contain only integers, no borrowed data.
    let _ = unsafe { PostThreadMessageW(thread, event, WPARAM(0), value) };
}

#[allow(unsafe_code)]
fn watch_events(on_change: FocusCallback, cancelled: &AtomicBool) {
    let mut msg = MSG::default();
    // SAFETY: GetMessage writes a live MSG on this dedicated hook thread.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        if msg.message == CHANGED {
            let info = window(HWND(msg.lParam.0 as _)).unwrap_or_default();
            if !cancelled.load(Ordering::Acquire) {
                on_change(info);
            }
        }
    }
}

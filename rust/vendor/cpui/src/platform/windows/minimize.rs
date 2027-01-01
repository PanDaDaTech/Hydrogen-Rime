//! Minimizing a frameless window to the taskbar on Windows.
//!
//! winit's window procedure answers every `WM_NCCALCSIZE` of an undecorated window
//! with `0` ("the client area is the whole window rectangle"). While a window is
//! being minimized that rectangle is the legacy minimized caption stub on the
//! desktop, so Windows leaves a small strip on screen instead of docking the window
//! into the taskbar.
//!
//! This module installs a small window subclass before asking winit to minimize.
//! The subclass lets `DefWindowProcW` compute the non-client area whenever the
//! window is iconic, and leaves every other message to winit's own chain.

use std::cell::RefCell;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, IsIconic, WM_NCCALCSIZE, WM_NCDESTROY,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// `SetWindowSubclass` cookie id ("cpum"). Must differ from `frame.rs`, `badge.rs`
/// and `caption.rs` so the subclasses coexist independently.
const SUBCLASS_ID: usize = 0x6370_756d;

thread_local! {
    static INSTALLED: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

fn hwnd_of(window: &Window) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

pub(crate) fn minimize_window(window: &Window) {
    let Some(hwnd) = hwnd_of(window) else {
        window.set_minimized(true);
        return;
    };
    let already = INSTALLED.with(|set| set.borrow().contains(&(hwnd as usize)));
    if !already {
        // SAFETY: `hwnd` is a live top-level window owned by this thread. We pass
        // no state pointer (`dwRefData` = 0); the subclass removes itself on
        // `WM_NCDESTROY` and never dereferences caller data.
        let ok = unsafe { SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, 0) } != 0;
        if ok {
            INSTALLED.with(|set| {
                set.borrow_mut().push(hwnd as usize);
            });
        }
    }
    window.set_minimized(true);
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_NCCALCSIZE && wparam != 0 {
        // SAFETY: `hwnd` is a live window owned by this thread.
        if unsafe { IsIconic(hwnd) } != 0 {
            // Let the system compute the minimized non-client rectangle so the
            // window docks into the taskbar rather than becoming a desktop stub.
            // winit's handler touches no state on `WM_NCCALCSIZE`, so bypassing it
            // here for iconic windows is safe.
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        }
    }
    if message == WM_NCDESTROY {
        INSTALLED.with(|set| {
            set.borrow_mut().retain(|&h| h != hwnd as usize);
        });
        // SAFETY: remove this subclass registration; the live window handle is
        // only used during this call, then `DefSubclassProc` tears down the chain.
        unsafe { RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID) };
    }
    // SAFETY: forward to the next procedure in the window's subclass chain.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

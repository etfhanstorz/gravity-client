//! Keyboard/mouse from the web app, injected with SendInput into the game window,
//! plus small window helpers the launcher uses too.

use std::collections::HashSet;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsIconic, PostMessageW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    WM_CLOSE,
};

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut std::ffi::c_void)
}

/// The biggest visible window owned by `pid` (the game window).
pub fn find_window_for_pid(pid: u32) -> Option<isize> {
    let windows = windows_capture::window::Window::enumerate().ok()?;
    windows
        .into_iter()
        .filter(|w| w.process_id().ok() == Some(pid))
        .filter(|w| w.title().map(|t| !t.is_empty()).unwrap_or(false))
        .max_by_key(|w| w.width().unwrap_or(0) as i64 * w.height().unwrap_or(0) as i64)
        .map(|w| w.as_raw_hwnd() as isize)
}

pub fn is_foreground(h: isize) -> bool {
    unsafe { GetForegroundWindow() == hwnd(h) }
}

pub fn focus(h: isize) {
    unsafe {
        if IsIconic(hwnd(h)).as_bool() {
            let _ = ShowWindow(hwnd(h), SW_RESTORE);
        }
        // Windows only lets the foreground process change focus; a synthetic Alt
        // tap counts as user input and lifts that lock.
        send(&[key_input(0x38, false, false), key_input(0x38, false, true)]);
        let _ = SetForegroundWindow(hwnd(h));
    }
}

/// Asks the window to close, the same as clicking X: Minecraft saves and quits.
pub fn request_close(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

fn send(inputs: &[INPUT]) {
    unsafe {
        SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn key_input(scan: u16, extended: bool, up: bool) -> INPUT {
    let mut flags = KEYEVENTF_SCANCODE;
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn mouse_input(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// KeyboardEvent.code -> (set-1 scancode, extended). Windows/Meta keys are left out on purpose.
pub fn scancode(code: &str) -> Option<(u16, bool)> {
    let letters = "QWERTYUIOP";
    let row2 = "ASDFGHJKL";
    let row3 = "ZXCVBNM";
    if let Some(k) = code.strip_prefix("Key") {
        let c = k.chars().next()?;
        if let Some(i) = letters.find(c) {
            return Some((0x10 + i as u16, false));
        }
        if let Some(i) = row2.find(c) {
            return Some((0x1E + i as u16, false));
        }
        if let Some(i) = row3.find(c) {
            return Some((0x2C + i as u16, false));
        }
        return None;
    }
    if let Some(d) = code.strip_prefix("Digit") {
        let n: u16 = d.parse().ok()?;
        return Some((if n == 0 { 0x0B } else { 0x01 + n }, false));
    }
    if let Some(f) = code.strip_prefix('F') {
        if let Ok(n) = f.parse::<u16>() {
            return match n {
                1..=10 => Some((0x3A + n, false)),
                11 => Some((0x57, false)),
                12 => Some((0x58, false)),
                _ => None,
            };
        }
    }
    let v = match code {
        "Escape" => (0x01, false),
        "Minus" => (0x0C, false),
        "Equal" => (0x0D, false),
        "Backspace" => (0x0E, false),
        "Tab" => (0x0F, false),
        "BracketLeft" => (0x1A, false),
        "BracketRight" => (0x1B, false),
        "Enter" => (0x1C, false),
        "ControlLeft" => (0x1D, false),
        "Semicolon" => (0x27, false),
        "Quote" => (0x28, false),
        "Backquote" => (0x29, false),
        "ShiftLeft" => (0x2A, false),
        "Backslash" => (0x2B, false),
        "Comma" => (0x33, false),
        "Period" => (0x34, false),
        "Slash" => (0x35, false),
        "ShiftRight" => (0x36, false),
        "NumpadMultiply" => (0x37, false),
        "AltLeft" => (0x38, false),
        "Space" => (0x39, false),
        "CapsLock" => (0x3A, false),
        "Numpad7" => (0x47, false),
        "Numpad8" => (0x48, false),
        "Numpad9" => (0x49, false),
        "NumpadSubtract" => (0x4A, false),
        "Numpad4" => (0x4B, false),
        "Numpad5" => (0x4C, false),
        "Numpad6" => (0x4D, false),
        "NumpadAdd" => (0x4E, false),
        "Numpad1" => (0x4F, false),
        "Numpad2" => (0x50, false),
        "Numpad3" => (0x51, false),
        "Numpad0" => (0x52, false),
        "NumpadDecimal" => (0x53, false),
        "ControlRight" => (0x1D, true),
        "AltRight" => (0x38, true),
        "NumpadEnter" => (0x1C, true),
        "NumpadDivide" => (0x35, true),
        "ArrowUp" => (0x48, true),
        "ArrowLeft" => (0x4B, true),
        "ArrowRight" => (0x4D, true),
        "ArrowDown" => (0x50, true),
        "Home" => (0x47, true),
        "End" => (0x4F, true),
        "PageUp" => (0x49, true),
        "PageDown" => (0x51, true),
        "Insert" => (0x52, true),
        "Delete" => (0x53, true),
        _ => return None,
    };
    Some(v)
}

/// Injects input for one viewer and remembers what it holds, so a dropped
/// connection never leaves W or a mouse button stuck down.
pub struct Injector {
    pub hwnd: isize,
    keys: HashSet<(u16, bool)>,
    buttons: HashSet<u8>,
}

impl Injector {
    pub fn new(hwnd: isize) -> Self {
        Self {
            hwnd,
            keys: HashSet::new(),
            buttons: HashSet::new(),
        }
    }

    /// Only type into the game, never whatever else is in front.
    fn ready(&self) -> bool {
        if is_foreground(self.hwnd) {
            return true;
        }
        focus(self.hwnd);
        is_foreground(self.hwnd)
    }

    pub fn key(&mut self, code: &str, down: bool) {
        let Some((scan, ext)) = scancode(code) else {
            return;
        };
        if down && !self.ready() {
            return;
        }
        if down {
            self.keys.insert((scan, ext));
        } else if !self.keys.remove(&(scan, ext)) {
            return;
        }
        send(&[key_input(scan, ext, !down)]);
    }

    pub fn move_by(&mut self, dx: i32, dy: i32) {
        if is_foreground(self.hwnd) {
            send(&[mouse_input(dx, dy, 0, MOUSEEVENTF_MOVE)]);
        }
    }

    pub fn button(&mut self, b: u8, down: bool) {
        if down && !self.ready() {
            return;
        }
        if down {
            self.buttons.insert(b);
        } else if !self.buttons.remove(&b) {
            return;
        }
        let (flags, data) = match (b, down) {
            (0, true) => (MOUSEEVENTF_LEFTDOWN, 0),
            (0, false) => (MOUSEEVENTF_LEFTUP, 0),
            (1, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
            (1, false) => (MOUSEEVENTF_MIDDLEUP, 0),
            (2, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
            (2, false) => (MOUSEEVENTF_RIGHTUP, 0),
            (3, d) => (
                if d {
                    MOUSEEVENTF_XDOWN
                } else {
                    MOUSEEVENTF_XUP
                },
                1,
            ),
            (4, d) => (
                if d {
                    MOUSEEVENTF_XDOWN
                } else {
                    MOUSEEVENTF_XUP
                },
                2,
            ),
            _ => return,
        };
        send(&[mouse_input(0, 0, data, flags)]);
    }

    pub fn wheel(&mut self, notches: i32) {
        if is_foreground(self.hwnd) && notches != 0 {
            send(&[mouse_input(0, 0, -notches * 120, MOUSEEVENTF_WHEEL)]);
        }
    }

    pub fn release_all(&mut self) {
        for (scan, ext) in self.keys.drain().collect::<Vec<_>>() {
            send(&[key_input(scan, ext, true)]);
        }
        for b in self.buttons.clone() {
            self.button(b, false);
        }
    }
}

impl Drop for Injector {
    fn drop(&mut self) {
        self.release_all();
    }
}

#[cfg(test)]
mod tests {
    use super::scancode;
    #[test]
    fn codes() {
        assert_eq!(scancode("KeyW"), Some((0x11, false)));
        assert_eq!(scancode("KeyA"), Some((0x1E, false)));
        assert_eq!(scancode("KeyM"), Some((0x32, false)));
        assert_eq!(scancode("Digit1"), Some((0x02, false)));
        assert_eq!(scancode("Digit0"), Some((0x0B, false)));
        assert_eq!(scancode("F3"), Some((0x3D, false)));
        assert_eq!(scancode("F11"), Some((0x57, false)));
        assert_eq!(scancode("ArrowUp"), Some((0x48, true)));
        assert_eq!(scancode("MetaLeft"), None);
    }
}

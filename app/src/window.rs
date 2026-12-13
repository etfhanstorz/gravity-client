//! Small window helpers: find the game's window and ask it to close.

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
    PostMessageW, WM_CLOSE,
};
use windows::core::BOOL;

struct Search {
    pid: u32,
    best: Option<(i64, isize)>,
}

unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let search = unsafe { &mut *(lparam.0 as *mut Search) };
    unsafe {
        let mut owner = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
        if owner == search.pid
            && IsWindowVisible(hwnd).as_bool()
            && GetWindowTextLengthW(hwnd) > 0
        {
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok() {
                let area = (r.right - r.left) as i64 * (r.bottom - r.top) as i64;
                if search.best.is_none_or(|(a, _)| area > a) {
                    search.best = Some((area, hwnd.0 as isize));
                }
            }
        }
    }
    true.into()
}

/// The biggest visible window owned by `pid` (the game window).
pub fn find_window_for_pid(pid: u32) -> Option<isize> {
    let mut search = Search { pid, best: None };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize));
    }
    search.best.map(|(_, h)| h)
}

/// Asks the window to close, the same as clicking X: Minecraft saves and quits.
pub fn request_close(h: isize) {
    unsafe {
        let _ = PostMessageW(
            Some(HWND(h as *mut std::ffi::c_void)),
            WM_CLOSE,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

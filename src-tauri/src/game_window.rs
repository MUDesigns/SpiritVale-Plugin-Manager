//! Locate the SpiritVale client window and report its client-area bounds.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameClientRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub pid: u32,
    pub minimized: bool,
    pub foreground: bool,
}

pub fn query() -> Option<GameClientRect> {
    #[cfg(target_os = "windows")]
    {
        windows_query()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

pub fn is_game_foreground() -> bool {
    #[cfg(target_os = "windows")]
    {
        if let Some(game) = windows_query() {
            return game.foreground || foreground_is_our_process();
        }
        false
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn foreground_is_our_process() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };
        unsafe {
            let hwnd: HWND = GetForegroundWindow();
            if hwnd.is_null() {
                return false;
            }
            let mut pid: u32 = 0;
            let _ = GetWindowThreadProcessId(hwnd, &mut pid);
            pid != 0 && pid == GetCurrentProcessId()
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn rects_intersect(
    ax: i32,
    ay: i32,
    aw: i32,
    ah: i32,
    bx: i32,
    by: i32,
    bw: i32,
    bh: i32,
) -> bool {
    ax < bx + bw && bx < ax + aw && ay < by + bh && by < ay + ah
}

#[cfg(target_os = "windows")]
fn windows_query() -> Option<GameClientRect> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClientRect, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible,
    };

    struct Search {
        ours: u32,
        best: Option<(HWND, u32, i32)>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam as *mut Search) };
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }
        let mut pid: u32 = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == 0 || pid == search.ours {
            return 1;
        }
        let mut title = [0u16; 256];
        let len = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
        if len <= 0 {
            return 1;
        }
        let text = String::from_utf16_lossy(&title[..len as usize]);
        let score = window_title_score(&text);
        if score <= 0 {
            return 1;
        }
        if search.best.map(|(_, _, s)| s).unwrap_or(0) < score {
            search.best = Some((hwnd, pid, score));
        }
        1
    }

    let mut search = Search {
        ours: unsafe { GetCurrentProcessId() },
        best: None,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), &mut search as *mut Search as LPARAM);
    }
    let (hwnd, pid, _) = search.best?;

    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetClientRect(hwnd, &mut client) } == 0 {
        return None;
    }
    let mut origin = POINT {
        x: client.left,
        y: client.top,
    };
    if unsafe { ClientToScreen(hwnd, &mut origin) } == 0 {
        return None;
    }
    let width = client.right - client.left;
    let height = client.bottom - client.top;
    if width <= 0 || height <= 0 {
        return None;
    }

    let fg = unsafe { GetForegroundWindow() };
    let mut fg_pid: u32 = 0;
    if !fg.is_null() {
        unsafe { GetWindowThreadProcessId(fg, &mut fg_pid) };
    }

    Some(GameClientRect {
        x: origin.x,
        y: origin.y,
        width,
        height,
        pid,
        minimized: unsafe { IsIconic(hwnd) } != 0,
        foreground: fg_pid == pid,
    })
}

fn window_title_score(title: &str) -> i32 {
    let trimmed = title.trim();
    if trimmed.eq_ignore_ascii_case("SpiritVale") {
        return 3;
    }
    if trimmed.to_ascii_lowercase().starts_with("spiritvale") {
        return 2;
    }
    0
}

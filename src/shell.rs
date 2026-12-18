use std::io::Write;
use windows_sys::Win32::Graphics::Dwm::*;
fn valid_exe(p: &Path) -> bool {
    p.is_absolute()
        && !p.to_string_lossy().starts_with("\\\\")
        && p.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("mpv.exe"))
        && p.is_file()
}
thread_local! {static GIF:std::cell::RefCell<Option<(HWND,animation::Animation,bool)>>=const{std::cell::RefCell::new(None)};}
unsafe fn draw_gif(h: HWND, dc: HDC, a: &animation::Animation, fill: bool) -> bool {
    let mut rect = zeroed();
    GetClientRect(h, &mut rect);
    let (width, height) = (rect.right, rect.bottom);
    let (x, y) = (
        width as f64 / a.width as f64,
        height as f64 / a.height as f64,
    );
    let z = if fill { x.max(y) } else { x.min(y) };
    let (dw, dh) = (
        (a.width as f64 * z).round() as i32,
        (a.height as f64 * z).round() as i32,
    );
    let mut b: BITMAPINFO = zeroed();
    b.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as _;
    b.bmiHeader.biWidth = a.width as _;
    b.bmiHeader.biHeight = -(a.height as i32);
    b.bmiHeader.biPlanes = 1;
    b.bmiHeader.biBitCount = 32;
    if !fill {
        FillRect(dc, &rect, GetStockObject(BLACK_BRUSH) as _);
    }
    let n = StretchDIBits(
        dc,
        (width - dw) / 2,
        (height - dh) / 2,
        dw,
        dh,
        0,
        0,
        a.width as _,
        a.height as _,
        a.pixels.as_ptr() as _,
        &b,
        DIB_RGB_COLORS,
        SRCCOPY,
    );
    n != 0 && n != -1
}
unsafe extern "system" fn surface(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        let mut ps = zeroed();
        let dc = BeginPaint(h, &mut ps);
        GIF.with_borrow(|slot| {
            if let Some((_, a, fill)) = slot.as_ref().filter(|(owner, _, _)| *owner == h) {
                if draw_gif(h, dc, a, *fill) {
                    stats(|s| s.wall_paints += 1)
                } else {
                    stats(|s| s.wall_fail += 1)
                }
            }
        });
        EndPaint(h, &ps);
        return 0;
    }
    DefWindowProcW(h, msg, w, l)
}
impl Player {
    unsafe fn pause(&mut self, yes: bool) {
        if self.paused == yes {
            return;
        }
        if self.child.is_some() {
            let cmd = if yes {
                "set pause yes\n"
            } else {
                "set pause no\n"
            };
            if fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&self.pipe)
                .and_then(|mut f| f.write_all(cmd.as_bytes()))
                .is_err()
            {
                return;
            }
        }
        if yes {
            ShowWindow(self.host, SW_HIDE);
        } else if !self.band.reveal(self.host) {
            stats(|s| s.status = BAD_BAND);
            self.failed = true;
            return;
        }
        self.paused = yes;
        if !yes {
            InvalidateRect(self.host, null(), 0);
            UpdateWindow(self.host);
        }
    }
}
unsafe fn window_class(h: HWND) -> String {
    let mut buf = [0u16; 80];
    let n = GetClassNameW(h, buf.as_mut_ptr(), 80);
    String::from_utf16_lossy(&buf[..n as usize])
}
unsafe fn shell(h: HWND) -> bool {
    desktop_active(false, false, &window_class(h))
}
struct Occlusion {
    blocker: HWND,
    dock: [i32; 4],
    work: [i32; 4],
    screen: [i32; 2],
    focus: HWND,
    plane: HWND,
    dock_overlap: bool,
    dock_full: bool,
    full: bool,
}
unsafe extern "system" fn covered(h: HWND, out: LPARAM) -> BOOL {
    if IsWindowVisible(h) == 0 || IsIconic(h) != 0 || shell(h) || h == GetShellWindow() {
        return 1;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(h, &mut pid);
    if pid == GetCurrentProcessId() {
        return 1;
    }
    let mut r: RECT = zeroed();
    if GetWindowRect(h, &mut r) == 0 {
        return 1;
    }
    let state = &mut *(out as *mut Occlusion);
    let rect = [r.left, r.top, r.right, r.bottom];
    let full = covers(rect, state.screen, IsZoomed(h) != 0, state.work);
    let clash = overlaps(rect, state.dock);
    if !full && !clash {
        return 1;
    }
    let flags = ex(h);
    if is_obstacle(
        flags & WS_EX_TOOLWINDOW != 0,
        flags & WS_EX_NOACTIVATE != 0,
        h == state.focus,
        flags & WS_EX_TRANSPARENT != 0,
        cloaked(h),
    ) {
        // Keep the wallpaper's existing full/covered check separate from dock stacking.
        state.full |= full;
        let (dock_overlap, dock_full) =
            dock_obstacle(clash, full, below(state.plane, h), h == state.focus);
        if dock_overlap || dock_full {
            state.blocker = h;
        }
        state.dock_overlap |= dock_overlap;
        state.dock_full |= dock_full;
        if state.full && state.dock_full {
            return 0;
        }
    }
    1
}
unsafe fn visibility(h: HWND, enabled: bool) -> Policy {
    let fg = GetForegroundWindow();
    let desk = desktop_active(
        fg == h || IsChild(h, fg) != 0,
        fg != 0 && fg == GetShellWindow(),
        &window_class(fg),
    );
    let shell = GetShellWindow();
    let icon_root = icon_owner();
    let plane = if below(shell, icon_root) || icon_root == 0 {
        shell
    } else {
        icon_root
    };
    let work = work_area();
    let mut rect = zeroed();
    GetWindowRect(h, &mut rect);
    let mut state = Occlusion {
        blocker: 0,
        dock: [rect.left, rect.top, rect.right, rect.bottom],
        work: [work.left, work.top, work.right, work.bottom],
        screen: [GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)],
        focus: fg,
        plane,
        dock_overlap: false,
        dock_full: false,
        full: false,
    };
    if enabled || desk {
        EnumWindows(Some(covered), &mut state as *mut _ as _);
    }
    let previous = TRACE.with_borrow(|s| (s.reason, s.placement, s.foreground, s.obstacle));
    let why = reason(desk, state.dock_full, state.dock_overlap);
    stats(|s| {
        if why != s.reason {
            s.previous = s.reason;
            s.reason = why;
        }
        s.obstacle = state.blocker;
        s.foreground = fg;
    });
    let blocker = state.blocker;
    let state = Policy {
        dock: policy(desk && !state.dock_overlap, state.dock_full, false).dock,
        pause: policy(desk, state.full, enabled).pause,
    };
    if OVERLAY.with(|b| b.get()) {
        if IsWindowVisible(h) == 0 || ex(h) & WS_EX_TOPMOST == 0 {
            SetWindowPos(
                h,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            InvalidateRect(h, null(), 0);
        }
        stats(|s| s.placement = "temporary overlay");
        return state; // Wallpaper pause remains the independent desktop policy.
    }
    if state.dock {
        let behind = below(plane, h);
        if IsWindowVisible(h) == 0 || IsIconic(h) != 0 || behind || cloaked(h) {
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
            arrange(h);
            // SetWindowPos inserts behind its second argument. Use the window immediately
            // above Explorer, but never insert relative to a topmost window.
            let mut after = GetWindow(plane, GW_HWNDPREV);
            if after == h {
                after = GetWindow(h, GW_HWNDPREV);
            }
            if after == 0 || ex(after) & WS_EX_TOPMOST != 0 {
                after = HWND_TOP;
            }
            let ok = SetWindowPos(
                h,
                after,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            if ok == 0 {
                let e = GetLastError();
                stats(|s| s.dock_error = e)
            }
            InvalidateRect(h, null(), 0);
            UpdateWindow(h);
        }
        let placement = if IsWindowVisible(h) == 0 {
            "show failed"
        } else if cloaked(h) {
            "cloaked"
        } else if below(plane, h) {
            "behind shell"
        } else if alpha(h) == Some(0) {
            "zero alpha"
        } else {
            "shown"
        };
        stats(|s| s.placement = placement);
    } else {
        if IsWindowVisible(h) != 0 {
            ShowWindow(h, SW_HIDE);
        }
        stats(|s| s.placement = "hidden by policy");
    }

    if previous != (why, TRACE.with_borrow(|s| s.placement), fg, blocker) {
        record_visibility(h, fg);
    }
    state
}

use windows_sys::Win32::UI::Accessibility::*;
static DOCK: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
unsafe extern "system" fn foreground(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    let h = DOCK.load(std::sync::atomic::Ordering::Relaxed);
    if h != 0 {
        PostMessageW(h, WM_APP + 5, 0, 0);
    }
}

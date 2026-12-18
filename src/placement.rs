use crate::presentation::*;
fn array(r: RECT) -> [i32; 4] {
    [r.left, r.top, r.right, r.bottom]
}
unsafe fn bounds(h: HWND) -> [i32; 4] {
    let mut r = zeroed();
    GetWindowRect(h, &mut r);
    array(r)
}
unsafe fn screen() -> [i32; 2] {
    [GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)]
}
unsafe fn work_area() -> RECT {
    let mut r: RECT = zeroed();
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of_val(&mi) as _;
    if GetMonitorInfoW(
        MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
        &mut mi,
    ) != 0
    {
        r = mi.rcWork
    } else {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut _ as _, 0);
    }
    let [left, top, right, bottom] = valid_work(array(r), screen());
    RECT {
        left,
        top,
        right,
        bottom,
    }
}
unsafe fn owner_pid(h: HWND) -> u32 {
    let mut pid = 0;
    GetWindowThreadProcessId(h, &mut pid);
    pid
}
unsafe fn ex(h: HWND) -> u32 {
    GetWindowLongW(h, GWL_EXSTYLE) as u32
}
unsafe fn style(h: HWND) -> u32 {
    GetWindowLongW(h, GWL_STYLE) as u32
}
unsafe fn below(top: HWND, bottom: HWND) -> bool {
    if top == 0 || bottom == 0 || top == bottom {
        return false;
    }
    let mut n = top;
    for _ in 0..512 {
        n = GetWindow(n, GW_HWNDNEXT);
        if n == 0 {
            return false;
        }
        if n == bottom {
            return true;
        }
    }
    false
}
unsafe fn child_class(parent: HWND, name: &str) -> HWND {
    FindWindowExW(parent, 0, wide(name).as_ptr(), null())
}
#[derive(Clone, Copy, Debug)]
struct Band {
    strategy: Strategy,
    parent: HWND,
    icons: HWND,
    worker: HWND,
    root: HWND,
}
unsafe fn icon_owner() -> HWND {
    let desktop = GetShellWindow();
    let mut n = GetTopWindow(0);
    for _ in 0..512 {
        if n == 0 {
            break;
        }
        if matches!(window_class(n).as_str(), "WorkerW" | "Progman")
            && owner_pid(n) == owner_pid(desktop)
            && child_class(n, "SHELLDLL_DefView") != 0
        {
            return n;
        }
        n = GetWindow(n, GW_HWNDNEXT);
    }
    desktop
}
unsafe fn locate_band() -> Option<Band> {
    let prog = FindWindowW(wide("Progman").as_ptr(), null());
    let pid = owner_pid(GetShellWindow());
    if prog == 0 || pid == 0 || owner_pid(prog) != pid {
        return None;
    }
    let mut root = GetTopWindow(0);
    for _ in 0..512 {
        if root == 0 {
            break;
        }
        if owner_pid(root) == pid && matches!(window_class(root).as_str(), "Progman" | "WorkerW") {
            let icons = child_class(root, "SHELLDLL_DefView");
            if icons != 0 && owner_pid(icons) == pid {
                let layered = ex(icons) & WS_EX_LAYERED != 0
                    && (child_class(root, "WorkerW") != 0
                        || ex(root) & WS_EX_NOREDIRECTIONBITMAP != 0);
                let mut w = if layered {
                    GetWindow(icons, GW_HWNDNEXT)
                } else {
                    GetWindow(root, GW_HWNDNEXT)
                };
                for _ in 0..512 {
                    if w == 0 {
                        break;
                    }
                    if window_class(w) == "WorkerW"
                        && owner_pid(w) == pid
                        && IsWindowVisible(w) != 0
                        && child_class(w, "SHELLDLL_DefView") == 0
                        && intersects_primary(bounds(w), screen())
                    {
                        let nested = GetParent(w) == root && below(icons, w);
                        let classic = style(w) & WS_CHILD == 0 && below(root, w);
                        if let Some(strategy) = choose_layout(layered, nested, classic) {
                            return Some(Band {
                                strategy,
                                parent: if nested { root } else { w },
                                icons,
                                worker: w,
                                root,
                            });
                        }
                    }
                    w = GetWindow(w, GW_HWNDNEXT);
                }
            }
        }
        root = GetWindow(root, GW_HWNDNEXT);
    }
    None
}
const NO_BAND:&str="Windows is not ready to display the live wallpaper. Try Resume wallpaper after Explorer has loaded.";
const BAD_BAND: &str =
    "Windows changed the desktop layout and wallpaper playback stopped. Try Resume wallpaper.";
const DRAW_FAIL: &str = "This GIF could not display. Try choosing another GIF.";
unsafe fn band() -> Result<Band, &'static str> {
    if let Some(b) = locate_band() {
        return Ok(b);
    }
    let prog = FindWindowW(wide("Progman").as_ptr(), null());
    if prog != 0 && owner_pid(prog) == owner_pid(GetShellWindow()) {
        for (a, b) in [(0xd, 1), (0, 0)] {
            if SendMessageTimeoutW(prog, 0x052c, a, b, SMTO_ABORTIFHUNG, 800, null_mut()) == 0 {
                let code = GetLastError();
                stats(|s| s.attach_error = code);
            }
            if let Some(found) = locate_band() {
                return Ok(found);
            }
        }
    }
    Err(NO_BAND)
}
impl Band {
    unsafe fn valid(&self, h: HWND, visible: bool) -> bool {
        let pid = owner_pid(GetShellWindow());
        if pid == 0
            || h == 0
            || owner_pid(h) != GetCurrentProcessId()
            || GetParent(h) != self.parent
            || style(h) & (WS_CHILD | WS_POPUP) != WS_CHILD
            || ex(h) & WS_EX_TOPMOST != 0
        {
            return false;
        }
        if [self.root, self.icons, self.worker, self.parent]
            .iter()
            .any(|&v| owner_pid(v) != pid)
            || GetParent(self.icons) != self.root
            || window_class(self.icons) != "SHELLDLL_DefView"
            || window_class(self.worker) != "WorkerW"
            || IsWindowVisible(self.worker) == 0
            || cloaked(self.parent)
            || cloaked(self.root)
        {
            return false;
        }
        if visible && (IsWindowVisible(h) == 0 || cloaked(h)) {
            return false;
        }
        let [w, ht] = screen();
        if bounds(h) != [0, 0, w, ht] || !intersects_primary(bounds(self.parent), [w, ht]) {
            return false;
        }
        match self.strategy {
            Strategy::Classic => {
                self.parent == self.worker
                    && below(self.root, self.worker)
                    && child_class(self.worker, "SHELLDLL_DefView") == 0
            }
            Strategy::Raised => {
                self.root == self.parent
                    && GetParent(self.worker) == self.root
                    && ex(self.icons) & WS_EX_LAYERED != 0
                    && below(self.icons, h)
                    && below(h, self.worker)
                    && ex(h) & WS_EX_LAYERED != 0
                    && alpha(h) == Some(255)
            }
        }
    }
    unsafe fn reveal(&self, h: HWND) -> bool {
        if !self.valid(h, false) {
            return false;
        }
        let after = match self.strategy {
            Strategy::Raised => self.icons,
            Strategy::Classic => HWND_TOP,
        };
        let ok = SetWindowPos(
            h,
            after,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOSIZE | SWP_NOMOVE,
        ) != 0
            && self.valid(h, true);
        if !ok {
            ShowWindow(h, SW_HIDE);
        }
        ok
    }
    unsafe fn attach(&self) -> Result<HWND, &'static str> {
        let dpi = GetWindowDpiAwarenessContext(self.parent);
        let old = SetThreadDpiAwarenessContext(dpi);
        if old == 0 {
            return Err("Explorer DPI context unavailable. Try Resume wallpaper.");
        }
        let raised = self.strategy == Strategy::Raised;
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | if raised { WS_EX_LAYERED } else { 0 },
            wide("TidelineSurface").as_ptr(),
            null(),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            0,
            0,
            GetModuleHandleW(null()),
            null(),
        );
        let result = (|| {
            if h == 0 {
                return Err("Wallpaper window creation failed. Try Resume wallpaper.");
            }
            if raised && SetLayeredWindowAttributes(h, 0, 255, LWA_ALPHA) == 0 {
                return Err("Layered wallpaper unavailable. Try Resume wallpaper.");
            }
            // Never show the temporary popup. Convert it to a child before cross-process parenting.
            SetWindowLongW(h, GWL_STYLE, ((style(h) & !WS_POPUP) | WS_CHILD) as _);
            if style(h) & (WS_POPUP | WS_CHILD) != WS_CHILD {
                return Err(BAD_BAND);
            }
            SetLastError(0);
            let prior = SetParent(h, self.parent);
            let e = GetLastError();
            if (prior == 0 && e != 0) || GetParent(h) != self.parent {
                SetLastError(e);
                return Err("SetParent failed. Try Resume wallpaper.");
            }
            let mut pt = POINT { x: 0, y: 0 };
            if ScreenToClient(self.parent, &mut pt) == 0 {
                return Err(BAD_BAND);
            }
            let [w, ht] = screen();
            if SetWindowPos(
                h,
                if raised { self.icons } else { HWND_TOP },
                pt.x,
                pt.y,
                w,
                ht,
                SWP_NOACTIVATE | SWP_FRAMECHANGED,
            ) == 0
                || !self.valid(h, false)
            {
                return Err(BAD_BAND);
            }
            Ok(h)
        })();
        let code = GetLastError();
        SetThreadDpiAwarenessContext(old);
        if result.is_err() {
            let snapshot = describe(h);
            stats(|s| {
                s.attach_error = code;
                s.last_host = snapshot;
            });
            if h != 0 {
                DestroyWindow(h);
            }
        }
        result
    }
}

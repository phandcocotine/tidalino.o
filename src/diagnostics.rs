#[derive(Default, Clone)]
struct Stats {
    trace: std::collections::VecDeque<String>,
    last_host: String,
    reason: &'static str,
    previous: &'static str,
    obstacle: HWND,
    foreground: HWND,
    dock_paints: u64,
    dock_fail: u64,
    dock_error: u32,
    wall_paints: u64,
    wall_frames: u64,
    wall_fail: u64,
    preview_paints: u64,
    preview_frames: u64,
    preview_gif_paints: u64,
    preview_error: &'static str,
    attach_error: u32,
    attempt: Option<Band>,
    status: &'static str,
    video_profile: &'static str,
    video_status: &'static str,
    placement: &'static str,
}
thread_local! {
 static TRACE:std::cell::RefCell<Stats>=Default::default();
 static SAMPLE:std::cell::RefCell<Option<animation::Animation>>=const{std::cell::RefCell::new(None)};
}
fn stats(f: impl FnOnce(&mut Stats)) {
    TRACE.with_borrow_mut(f)
}
unsafe fn alpha(h: HWND) -> Option<u8> {
    let mut a = 0;
    let mut flags = 0;
    (GetLayeredWindowAttributes(h, null_mut(), &mut a, &mut flags) != 0 && flags & LWA_ALPHA != 0)
        .then_some(a)
}
unsafe fn cloaked(h: HWND) -> bool {
    let mut c = 0u32;
    DwmGetWindowAttribute(h, DWMWA_CLOAKED as _, &mut c as *mut _ as _, 4);
    c != 0
}
unsafe fn describe(h: HWND) -> String {
    if h == 0 || IsWindow(h) == 0 {
        return "absent".into();
    }
    format!("class={} style={:08x} ex={:08x} bounds={:?} visible={} minimized={} cloaked={} dpi={} alpha={:?}",safe_class(&window_class(h)),style(h),ex(h),bounds(h),IsWindowVisible(h),IsIconic(h),cloaked(h),GetDpiForWindow(h),alpha(h))
}
unsafe fn preview(h: HWND, gif: bool) -> HWND {
    let title = wide(if gif {
        "Tidalino — Included GIF preview"
    } else {
        "Tidalino — Dock preview (display only)"
    });
    let class = wide("TidelinePreview");
    let mut prev = FindWindowW(class.as_ptr(), title.as_ptr());
    if prev != 0 && owner_pid(prev) == GetCurrentProcessId() {
        ShowWindow(prev, SW_RESTORE);
        SetForegroundWindow(prev);
        return prev;
    }
    let asset = if gif {
        match animation::Animation::open(&sample_path()) {
            Ok(a) => Some(a),
            Err(e) => {
                stats(|s| s.preview_error = e);
                warn(h, e);
                return 0;
            }
        }
    } else {
        None
    };
    let area = work_area();
    let width = 720.min(area.right - area.left);
    let height = (if gif { 440 } else { 240 }).min(area.bottom - area.top);
    prev = CreateWindowExW(
        0,
        class.as_ptr(),
        title.as_ptr(),
        WS_OVERLAPPEDWINDOW,
        (area.left + area.right - width) / 2,
        (area.top + area.bottom - height) / 2,
        width,
        height,
        0,
        0,
        GetModuleHandleW(null()),
        null(),
    );
    if prev == 0 {
        warn(h, "The preview window could not be created.");
        return 0;
    }
    SetWindowLongPtrW(prev, GWLP_USERDATA, if gif { 2 } else { 1 });
    if let Some(a) = asset {
        let delay = a.delay;
        SAMPLE.with_borrow_mut(|s| *s = Some(a));
        SetTimer(prev, 1, delay, None);
    }
    ShowWindow(prev, SW_SHOWNORMAL);
    InvalidateRect(prev, null(), 0);
    UpdateWindow(prev);
    SetForegroundWindow(prev);
    prev
}
unsafe extern "system" fn preview_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let kind = GetWindowLongPtrW(h, GWLP_USERDATA);
    match msg {
        WM_PAINT if kind != 0 => {
            let mut ps = zeroed();
            let dc = BeginPaint(h, &mut ps);
            let mut rect = zeroed();
            GetClientRect(h, &mut rect);
            let bg = CreateSolidBrush(0x927047);
            FillRect(dc, &rect, bg);
            DeleteObject(bg);
            if kind == 2 {
                SAMPLE.with_borrow(|a| {
                    if let Some(a) = a {
                        if draw_gif(h, dc, a, false) {
                            stats(|s| s.preview_gif_paints += 1)
                        } else {
                            stats(|s| s.preview_error = "GIF blit failed")
                        }
                    }
                });
            } else {
                VIEW.with_borrow(|v| {
                    let (_, _, width, step) = layout(
                        0,
                        rect.right.max(1),
                        rect.bottom,
                        v.icons.len(),
                        GetDpiForWindow(h) as i32,
                    );
                    let view = View {
                        icons: v.icons.clone(),
                        step,
                        width,
                        hover: -1,
                        theme: v.theme,
                        panel: v.panel.clone(),
                        expanded: v.expanded,
                        ..Default::default()
                    };
                    SetViewportOrgEx(
                        dc,
                        (rect.right - width) / 2,
                        (rect.bottom - view.geometry().height(view.expanded)) / 2,
                        null_mut(),
                    );
                    if view.render(dc) {
                        stats(|s| s.preview_paints += 1)
                    } else {
                        stats(|s| s.preview_error = "Dock blit failed")
                    }
                });
            }
            EndPaint(h, &ps);
            0
        }
        WM_TIMER if kind == 2 => {
            let next = SAMPLE
                .with_borrow_mut(|a| a.as_mut().and_then(|a| a.advance().ok().map(|_| a.delay)));
            if let Some(delay) = next {
                stats(|s| s.preview_frames += 1);
                SetTimer(h, 1, delay, None);
                InvalidateRect(h, null(), 0);
            } else {
                KillTimer(h, 1);
                stats(|s| s.preview_error = "GIF decode failed");
            }
            0
        }
        WM_DESTROY if kind == 2 => {
            KillTimer(h, 1);
            SAMPLE.with_borrow_mut(|a| *a = None);
            0
        }
        _ => DefWindowProcW(h, msg, w, l),
    }
}
unsafe fn gui_test() -> i32 {
    let mut c = Config::load();
    c.items.clear();
    c.items.push(
        std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
    );
    VIEW.with_borrow_mut(|v| v.reload(&c));
    let a = preview(0, false);
    let b = preview(0, true);
    if a == 0 || b == 0 {
        return 3;
    }
    let timer = SetTimer(0, 0, 1800, None);
    if timer == 0 {
        return 4;
    }
    let mut m: MSG = zeroed();
    while GetMessageW(&mut m, 0, 0, 0) > 0 {
        if m.hwnd == 0 && m.message == WM_TIMER && m.wParam == timer {
            break;
        }
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    KillTimer(0, timer);
    DestroyWindow(a);
    DestroyWindow(b);
    if TRACE
        .with_borrow(|s| s.preview_paints > 0 && s.preview_gif_paints > 1 && s.preview_frames > 0)
    {
        0
    } else {
        5
    }
}

unsafe fn record_visibility(h: HWND, fg: HWND) {
    let (decision, placement, blocker, paints) =
        TRACE.with_borrow(|s| (s.reason, s.placement, s.obstacle, s.dock_paints));
    let entry = format!(
        "{} | {} | fg={} blocker={} alpha={:?} paints={} rect={:?}",
        decision,
        placement,
        safe_class(&window_class(fg)),
        safe_class(&window_class(blocker)),
        alpha(h),
        paints,
        bounds(h)
    );
    stats(|s| {
        if s.trace.len() == 16 {
            s.trace.pop_front();
        }
        s.trace.push_back(entry);
    });
}

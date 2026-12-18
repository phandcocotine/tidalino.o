use super::*;
use crate::recovery::*;
include!("tray.rs");
include!("startup.rs");
include!("bundled_mpv.rs");
include!("optimizer_win.rs");
thread_local! { static OVERLAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
use std::{
    ffi::OsStr,
    fs,
    io::Read,
    mem::*,
    os::windows::{ffi::OsStrExt, io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command},
    ptr::*,
    sync::mpsc::*,
    time::{Duration, Instant},
};
use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Sessions;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{JobObjects::*, LibraryLoader::*, Threading::*},
    UI::{
        Controls::Dialogs::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*,
        WindowsAndMessaging::*,
    },
};
#[link(name = "runtimeobject")]
extern "system" {
    fn RoInitialize(kind: u32) -> i32;
}
fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}
unsafe fn warn(h: HWND, s: &str) {
    MessageBoxW(
        h,
        wide(s).as_ptr(),
        wide("Tidalino").as_ptr(),
        MB_ICONWARNING,
    );
}
unsafe fn choose(h: HWND, title: &str) -> Option<String> {
    let mut buf = [0u16; 32768];
    let mut f: OPENFILENAMEW = zeroed();
    let t = wide(title);
    f.lStructSize = size_of_val(&f) as _;
    f.hwndOwner = h;
    f.lpstrFile = buf.as_mut_ptr();
    f.nMaxFile = buf.len() as _;
    f.lpstrTitle = t.as_ptr();
    f.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_DONTADDTORECENT | OFN_NODEREFERENCELINKS;
    if GetOpenFileNameW(&mut f) == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(
        &buf[..buf.iter().position(|v| *v == 0)?],
    ))
}
struct Config {
    file: PathBuf,
    auto: bool,
    items: Vec<String>,
    wall: String,
    cover: bool,
    theme: GlassTheme,
    low_gpu: bool,
}
impl Config {
    fn load() -> Self {
        let file = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
            .join("Tideline")
            .join("settings.txt");
        let win = std::env::var("SystemRoot").unwrap();
        let mut c = Self {
            auto: fs::read_to_string(file.with_file_name("pause.txt")).unwrap_or_default() != "off",
            theme: GlassTheme::parse(
                &fs::read_to_string(file.with_file_name("theme.txt")).unwrap_or_default(),
            ),
            low_gpu: fs::read_to_string(file.with_file_name("video-renderer.txt"))
                .map_or(true, |s| s != "quality"),
            file,
            items: vec![
                format!("{win}\\explorer.exe"),
                format!("{win}\\System32\\notepad.exe"),
                format!("{win}\\System32\\calc.exe"),
                format!("{win}\\System32\\mspaint.exe"),
            ],
            wall: String::new(),
            cover: true,
        };
        if let Ok(s) = fs::read_to_string(&c.file) {
            let mut l = s.lines();
            c.cover = l.next() != Some("fit");
            c.wall = l.next().unwrap_or("").into();
            c.items = l
                .filter(|p| !p.is_empty())
                .take(MAX)
                .map(String::from)
                .collect()
        }
        c
    }
    fn save(&self) -> std::io::Result<()> {
        fs::create_dir_all(self.file.parent().unwrap())?;
        fs::write(self.file.with_file_name("theme.txt"), self.theme.name())?;
        fs::write(
            self.file.with_file_name("pause.txt"),
            if self.auto { "on" } else { "off" },
        )?;
        fs::write(
            &self.file,
            format!(
                "{}\n{}\n{}\n",
                if self.cover { "fill" } else { "fit" },
                self.wall,
                self.items.join("\n")
            ),
        )
    }
}
include!("placement.rs");
include!("diagnostics.rs");
struct Player {
    band: Band,
    failed: bool,
    host: HWND,
    job: HANDLE,
    child: Option<Child>,
    paused: bool,
    pipe: String,
    probe: Option<fs::File>,
    response: Vec<u8>,
}
impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            let snapshot = describe(self.host);
            stats(|s| s.last_host = snapshot);
            GIF.with_borrow_mut(|slot| {
                if slot
                    .as_ref()
                    .is_some_and(|(owner, _, _)| *owner == self.host)
                {
                    *slot = None;
                }
            });
            if let Some(c) = &mut self.child {
                let _ = c.kill();
                let _ = c.wait();
            }
            if self.job != 0 {
                CloseHandle(self.job);
            }
            if self.host != 0 && IsWindow(self.host) != 0 {
                let mut pid = 0;
                GetWindowThreadProcessId(self.host, &mut pid);
                if pid == GetCurrentProcessId() {
                    DestroyWindow(self.host);
                }
            }
        }
    }
}
impl Player {
    unsafe fn start(
        target: &str,
        cover: bool,
        exe: Option<&Path>,
        profile: video::Profile,
        low_gpu: bool,
    ) -> Result<Self, &'static str> {
        let path = Path::new(target);
        if !path.is_absolute() || !path.is_file() || target.starts_with("\\\\") {
            return Err("Choose an existing local media file.");
        }
        let anim = if is_gif(path) {
            Some(animation::Animation::open(path)?)
        } else {
            None
        };
        let layer = band()?;
        stats(|s| s.attempt = Some(layer));
        let mut p = Self {
            band: layer,
            host: layer.attach()?,
            failed: false,
            job: CreateJobObjectW(null(), null()),
            child: None,
            paused: false,
            probe: None,
            response: Vec::new(),
            pipe: format!(
                r"\\.\pipe\tideline-{}-{}",
                GetCurrentProcessId(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ),
        };
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if p.host == 0
            || p.job == 0
            || SetInformationJobObject(
                p.job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as _,
                size_of_val(&info) as _,
            ) == 0
        {
            return Err("Cannot create playback surface or cleanup job.");
        }
        if !p.band.reveal(p.host) {
            return Err(BAD_BAND);
        }
        if let Some(a) = anim {
            let old = GIF.with_borrow_mut(|slot| slot.replace((p.host, a, cover)));
            let before = TRACE.with_borrow(|s| s.wall_paints);
            InvalidateRect(p.host, null(), 0);
            UpdateWindow(p.host);
            if TRACE.with_borrow(|s| s.wall_paints == before) {
                GIF.with_borrow_mut(|slot| *slot = old);
                return Err(DRAW_FAIL);
            }
            return Ok(p);
        }
        let child = Command::new(exe.ok_or("The bundled video player is missing.")?)
            .arg(format!("--input-ipc-server={}", p.pipe))
            .creation_flags(0x08000000)
            .args(options(cover))
            .args(video::profile_options(profile))
            .args(video::renderer_options(
                low_gpu && profile != video::Profile::FastD3d11,
            ))
            .arg(video::wid_arg(p.host as i64))
            .current_dir(
                exe.and_then(Path::parent)
                    .ok_or("Video player folder unavailable.")?,
            )
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .arg("--")
            .arg(path)
            .spawn()
            .map_err(|_| {
                "The video player could not start. Check the mpv setup instructions in START-HERE.txt."
            })?;
        let proc = child.as_raw_handle() as HANDLE;
        p.child = Some(child);
        if AssignProcessToJobObject(p.job, proc) == 0 {
            return Err("Cannot supervise mpv. Playback stopped.");
        }
        Ok(p)
    }
    /// Poll only bytes already waiting in mpv's local pipe; no decoder wait on the UI thread.
    unsafe fn ipc_probe<T>(
        &mut self,
        request: &[u8],
        read: impl Fn(&[u8]) -> Option<T>,
    ) -> Option<T> {
        use windows_sys::Win32::System::Pipes::PeekNamedPipe;
        if self.probe.is_none() {
            let Ok(mut f) = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&self.pipe)
            else {
                return None;
            };
            if f.write_all(request).is_err() {
                return None;
            }
            self.probe = Some(f);
        }
        let Some(f) = self.probe.as_mut() else {
            return None;
        };
        let mut bytes = 0;
        if PeekNamedPipe(
            f.as_raw_handle() as HANDLE,
            null_mut(),
            0,
            null_mut(),
            &mut bytes,
            null_mut(),
        ) == 0
        {
            self.probe = None;
            self.response.clear();
            return None;
        }
        if bytes == 0 {
            return None;
        }
        let mut chunk = [0u8; 512];
        let limit = (bytes as usize).min(chunk.len());
        match f.read(&mut chunk[..limit]) {
            Ok(n) => self.response.extend_from_slice(&chunk[..n]),
            Err(_) => {
                self.probe = None;
                self.response.clear();
                return None;
            }
        }
        if let Some(end) = self.response.iter().rposition(|b| *b == b'\n') {
            let ready = self.response[..end].split(|b| *b == b'\n').find_map(read);
            self.probe = None;
            self.response.clear();
            ready
        } else {
            if self.response.len() > 4096 {
                self.probe = None;
                self.response.clear();
            }
            None
        }
    }

    unsafe fn output_ready(&mut self) -> bool {
        self.ipc_probe(video::READY_QUERY, |line| {
            video::output_ready(line).then_some(())
        })
        .is_some()
    }
}
struct VideoAttempt {
    player: Player,
    target: String,
    exe: PathBuf,
    cover: bool,
    profile: video::Profile,
    low_gpu: bool,
    until: Instant,
    explicit: bool,
}
impl VideoAttempt {
    unsafe fn launch(
        target: String,
        cover: bool,
        exe: PathBuf,
        profile: video::Profile,
        explicit: bool,
        low_gpu: bool,
    ) -> Result<Self, &'static str> {
        stats(|s| {
            s.video_profile = profile.label();
            s.video_status = "waiting for video output";
        });
        let player = Player::start(&target, cover, Some(&exe), profile, low_gpu)?;
        Ok(Self {
            player,
            target,
            exe,
            cover,
            profile,
            low_gpu,
            until: Instant::now() + Duration::from_secs(6),
            explicit,
        })
    }
}
const VIDEO_TIMER: usize = 6;
const VIDEO_FAIL: &str = "This video did not start. Try another local H.264 MP4 or make a copy with Optimize and use video.";
unsafe fn video_failure(h: HWND, explicit: bool, error: &'static str) {
    stats(|s| {
        s.video_status = error;
        s.status = "video start failed";
    });
    if explicit {
        warn(h, error);
    }
}
unsafe fn accept_player(
    h: HWND,
    c: &mut Config,
    active: &mut Option<Player>,
    mut next: Player,
    target: String,
    plan: &Plan,
) {
    KillTimer(h, 4);
    drop(active.take());
    if c.wall != target && commit(&mut c.wall, Some(target), plan) && c.save().is_err() {
        warn(
            h,
            "Playing for this session only. Settings could not be saved.",
        );
    }
    next.pause(visibility(h, c.auto).pause);
    GIF.with_borrow(|slot| {
        if let Some((owner, a, _)) = slot {
            if *owner == next.host {
                SetTimer(h, 4, a.delay, None);
            }
        }
    });
    stats(|s| s.status = "attached");
    *active = Some(next);
}

mod media;
use media::{Input, Panel};
include!("shell.rs");
#[derive(Clone, Copy)]
enum EditPress {
    Done,
    Shortcut { from: usize, to: Option<usize> },
}

#[derive(Default)]
struct View {
    icons: Vec<HICON>,
    step: i32,
    width: i32,
    expanded: bool,
    editing: bool,
    edit_press: Option<EditPress>,
    track_since: Option<std::time::Instant>,
    expanded_since: Option<std::time::Instant>,
    marquee_visible: std::cell::Cell<bool>,
    theme: GlassTheme,
    panel: Panel,
    lifts: [f32; MAX],

    hover: i32,
}
thread_local! {static VIEW:std::cell::RefCell<View>=Default::default();}
impl View {
    unsafe fn reload(&mut self, c: &Config) {
        self.theme = c.theme;
        for i in self.icons.drain(..) {
            if i != 0 {
                DestroyIcon(i);
            }
        }
        for path in &c.items {
            let mut info: SHFILEINFOW = zeroed();
            SHGetFileInfoW(
                wide(path).as_ptr(),
                0,
                &mut info,
                size_of_val(&info) as _,
                SHGFI_ICON,
            );
            self.icons.push(info.hIcon);
        }
    }
    fn slot(&self, x: i32, y: i32) -> i32 {
        if self.step <= 0 {
            return -1;
        }
        self.geometry()
            .dock_slot(x, y, self.expanded)
            .map(|i| i as i32)
            .unwrap_or(-1)
    }
}
include!("view.rs");
unsafe fn arrange(h: HWND) {
    let r = work_area();
    let (x, y, expanded, g) = VIEW.with_borrow_mut(|v| {
        let (x, base_y, w, s) = layout(
            r.left,
            r.right,
            r.bottom,
            v.icons.len(),
            GetDpiForWindow(h) as i32,
        );
        v.step = s;
        v.width = w;
        let g = v.geometry();
        (
            x,
            base_y - if v.expanded { g.stack } else { 0 },
            v.expanded,
            g,
        )
    });
    let moved = SetWindowPos(
        h,
        0,
        x,
        y,
        g.width,
        g.height(expanded),
        SWP_NOACTIVATE | SWP_NOZORDER,
    );
    if moved == 0 {
        let code = GetLastError();
        stats(|s| s.dock_error = code);
    }
    let base = if expanded { g.stack } else { 0 };
    let region = CreateRoundRectRgn(
        0,
        base,
        g.width + 1,
        base + g.dock_h + 1,
        g.px(58),
        g.px(58),
    );
    if expanded {
        let upper = CreateRoundRectRgn(0, 0, g.panel_w + 1, g.panel_h + 1, g.px(55), g.px(55));
        CombineRgn(region, region, upper, RGN_OR);
        DeleteObject(upper);
    }
    if SetWindowRgn(h, region, 1) == 0 {
        DeleteObject(region);
    }
    InvalidateRect(h, null(), 0);
}
const COLLAPSE_MEDIA: u32 = WM_APP + 6;
const MARQUEE_TIMER: usize = 5;
const EDIT_DOCK: u32 = 34;

fn mouse_xy(l: LPARAM) -> (i32, i32) {
    (l as i16 as i32, (l >> 16) as i16 as i32)
}

unsafe fn clear_edit_press(h: HWND) {
    if VIEW.with_borrow_mut(|v| v.edit_press.take().is_some()) {
        if GetCapture() == h {
            ReleaseCapture();
        }
        InvalidateRect(h, null(), 0);
    }
}

// The hook exists only while the panel is open. It never captures or suppresses input.
unsafe extern "system" fn click_away(code: i32, event: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && matches!(
            event as u32,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
        )
    {
        let h = DOCK.load(std::sync::atomic::Ordering::Relaxed);
        let pt = (*(data as *const MSLLHOOKSTRUCT)).pt;
        if h != 0 && WindowFromPoint(pt) != h {
            PostMessageW(h, COLLAPSE_MEDIA, 0, 0);
        }
    }
    CallNextHookEx(0, code, event, data)
}

unsafe fn collapse_media(h: HWND, hook: &mut HHOOK) {
    if *hook != 0 {
        UnhookWindowsHookEx(std::mem::take(hook));
    }
    let changed = VIEW.with_borrow_mut(|v| std::mem::replace(&mut v.expanded, false));
    if changed {
        arrange(h);
    }
}
unsafe fn menu(h: HWND, c: &Config, active: bool, optimizing: bool) -> u32 {
    let m = CreatePopupMenu();
    let add = |id, s: &str| {
        AppendMenuW(m, MF_STRING, id, wide(s).as_ptr());
    };
    add(
        25,
        if OVERLAY.with(|b| b.get()) {
            "Return to desktop-only mode"
        } else {
            "Bring dock forward  ·  Ctrl+Alt+Space"
        },
    );
    let startup = current_startup_state().ok();
    AppendMenuW(
        m,
        MF_STRING
            | if startup == Some(StartupState::Current) {
                MF_CHECKED
            } else {
                0
            },
        26,
        wide(if startup == Some(StartupState::Stale) {
            "Update launch at sign-in to this copy"
        } else {
            "Launch at Windows sign-in"
        })
        .as_ptr(),
    );
    let themes = CreatePopupMenu();
    if themes != 0 {
        for (i, t) in GlassTheme::ALL.into_iter().enumerate() {
            AppendMenuW(
                themes,
                MF_STRING | if t == c.theme { MF_CHECKED } else { 0 },
                40 + i,
                wide(t.name()).as_ptr(),
            );
        }
        if AppendMenuW(m, MF_POPUP, themes as usize, wide("Glass &theme").as_ptr()) == 0 {
            DestroyMenu(themes);
        }
    }
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    AppendMenuW(
        m,
        MF_STRING | if c.low_gpu { MF_CHECKED } else { 0 },
        28,
        wide("Low GPU video rendering").as_ptr(),
    );
    if active {
        add(29, "Pause wallpaper (keep selection)");
    }
    AppendMenuW(
        m,
        MF_STRING | if c.auto { MF_CHECKED } else { 0 },
        20,
        wide("Pause when screen is covered").as_ptr(),
    );
    add(1, "&Choose wallpaper…");
    if optimizing {
        add(32, "Cancel video optimization…");
    } else {
        let copies = CreatePopupMenu();
        if copies != 0 {
            for (id, label) in [
                (30, "1080p / up to 30 fps (recommended)"),
                (31, "Keep up to 4K / 24 fps"),
            ] {
                AppendMenuW(copies, MF_STRING, id, wide(label).as_ptr());
            }
            if AppendMenuW(
                m,
                MF_POPUP,
                copies as usize,
                wide("Optimize and use video").as_ptr(),
            ) == 0
            {
                DestroyMenu(copies);
            }
        }
    }

    if !c.wall.is_empty() {
        add(
            2,
            if active {
                "&Stop wallpaper"
            } else {
                "&Forget wallpaper"
            },
        )
    }
    if !active && !c.wall.is_empty() {
        add(3, "&Resume wallpaper")
    }
    add(
        4,
        if c.cover {
            "Switch to &fit"
        } else {
            "Switch to &fill"
        },
    );
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    let editing = VIEW.with_borrow(|v| v.editing);
    add(
        EDIT_DOCK as usize,
        if editing {
            "Finish &editing dock"
        } else {
            "&Edit dock"
        },
    );
    if c.items.len() < MAX {
        add(5, "&Add shortcut…")
    }
    for (i, path) in c.items.iter().enumerate() {
        let name = Path::new(path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .replace('&', "&&");
        add(10 + i, &format!("Remove  ·  {name}"));
    }
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    if !editing {
        add(6, "&Now Playing");
    }
    add(7, "E&xit Tidalino");
    let mut pt = zeroed();
    GetCursorPos(&mut pt);
    SetForegroundWindow(h);
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, h, null());
    PostMessageW(h, WM_NULL, 0, 0);
    DestroyMenu(m);
    id as _
}
unsafe fn leave_overlay(h: HWND, previous: HWND) {
    let restore =
        GetForegroundWindow() == h && previous != 0 && previous != h && IsWindow(previous) != 0;
    ShowWindow(h, SW_HIDE);
    SetWindowPos(
        h,
        HWND_NOTOPMOST,
        0,
        0,
        0,
        0,
        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
    );
    if restore {
        SetForegroundWindow(previous);
    }
}

static SHELL_READY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        n if n != 0 && n == SHELL_READY.load(std::sync::atomic::Ordering::Relaxed) => {
            PostMessageW(h, WM_APP + 3, 0, 0);
        }
        TRAY_EVENT if w == 1 => {
            if matches!(
                l as u32,
                WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU | NIN_SELECT | NIN_KEYSELECT
            ) {
                PostMessageW(h, TRAY_MENU, 0, 0);
            }
        }
        WM_PAINT => VIEW.with_borrow(|v| v.paint(h)),
        WM_ERASEBKGND => return 1,
        WM_DESTROY => PostQuitMessage(0),
        WM_CAPTURECHANGED => {
            // Synchronous notification; discard the preview, not the saved order.
            if VIEW.with_borrow_mut(|v| v.edit_press.take().is_some()) {
                InvalidateRect(h, null(), 0);
            }
            return DefWindowProcW(h, msg, w, l);
        }
        WM_CANCELMODE => {
            clear_edit_press(h);
            return DefWindowProcW(h, msg, w, l);
        }
        WM_MOUSEMOVE | 0x02a3 => {
            let hover = if msg == 0x02a3 {
                -1
            } else {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as _,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut t);
                VIEW.with_borrow(|v| v.slot(l as i16 as i32, (l >> 16) as i32))
            };
            VIEW.with_borrow_mut(|v| {
                if v.hover != hover {
                    v.hover = hover;
                    SetTimer(h, 3, 16, None);
                    InvalidateRect(h, null(), 0);
                }
            });
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
            PostMessageW(h, WM_APP + 1, msg as _, 0);
        }
        _ => return DefWindowProcW(h, msg, w, l),
    }
    0
}

pub unsafe fn run() {
    if std::env::args_os().nth(1).as_deref() == Some(OsStr::new("--check-bundled-player")) {
        let ok = bundled_mpv().is_some_and(|p| {
            Command::new(&p)
                .arg("--version")
                .current_dir(p.parent().unwrap())
                .creation_flags(0x08000000)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        });
        std::process::exit(if ok { 0 } else { 2 });
    }
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let prev = wide("TidelinePreview");
    let prevclass = WNDCLASSW {
        lpfnWndProc: Some(preview_proc),
        hInstance: GetModuleHandleW(null()),
        hCursor: LoadCursorW(0, IDC_ARROW),
        lpszClassName: prev.as_ptr(),
        ..zeroed()
    };
    RegisterClassW(&prevclass);
    if std::env::args_os().nth(1).as_deref() == Some(OsStr::new("--gui-smoke")) {
        std::process::exit(gui_test())
    }
    let at_sign_in = std::env::args_os().nth(1).as_deref() == Some(OsStr::new("--startup"));
    let lock = CreateMutexW(null(), 0, wide("Local\\TidelineDock01").as_ptr());
    let exists = GetLastError() == ERROR_ALREADY_EXISTS;
    let name = wide("TidelineRecovery022");
    if lock == 0 {
        warn(0, "Could not initialize Tidalino.");
        return;
    }
    if exists {
        if at_sign_in {
            CloseHandle(lock);
            return;
        }
        let other = FindWindowW(name.as_ptr(), null());
        if other == 0 || PostMessageW(other, RELAUNCH, 0, 0) == 0 {
            warn(
                0,
                "Another version of Tidalino is running. Exit that version before starting the new build.",
            );
        }
        CloseHandle(lock);
        return;
    }
    let instance = GetModuleHandleW(null());
    let class = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        hCursor: LoadCursorW(0, IDC_ARROW),
        lpszClassName: name.as_ptr(),
        ..zeroed()
    };
    RegisterClassW(&class);
    let surfname = wide("TidelineSurface");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(surface),
        hInstance: instance,
        lpszClassName: surfname.as_ptr(),
        ..zeroed()
    };
    RegisterClassW(&wc);
    let h = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_LAYERED,
        name.as_ptr(),
        wide("Tidalino").as_ptr(),
        WS_POPUP,
        0,
        0,
        1,
        1,
        0,
        0,
        instance,
        null(),
    );
    if h == 0 {
        warn(0, "Could not create dock.");
        return;
    }
    // Restore the known 0.1 constant-alpha GDI presentation without TOPMOST.
    if SetLayeredWindowAttributes(h, 0, 226, LWA_ALPHA) == 0 {
        let code = GetLastError();
        stats(|s| s.dock_error = code);
        SetWindowLongW(h, GWL_EXSTYLE, WS_EX_TOOLWINDOW as _);
        SetWindowPos(
            h,
            0,
            0,
            0,
            0,
            0,
            SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
    let mut c = Config::load();
    let _ = fs::create_dir_all(c.file.parent().unwrap());
    VIEW.with_borrow_mut(|v| {
        v.reload(&c);
        v.hover = -1;
    });
    arrange(h);
    DOCK.store(h, std::sync::atomic::Ordering::Relaxed);
    let hook = SetWinEventHook(
        EVENT_SYSTEM_FOREGROUND,
        EVENT_SYSTEM_FOREGROUND,
        0,
        Some(foreground),
        0,
        0,
        WINEVENT_OUTOFCONTEXT,
    );
    visibility(h, c.auto);
    SetTimer(h, 1, 1000, None);
    SetTimer(h, 2, 200, None);
    let mut motion = 1i32;
    SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut motion as *mut _ as _, 0);
    let mut drag_kind = 0;
    let mut dragging = false;
    let hot = RegisterHotKey(h, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'D' as _);
    let overlay_hot = RegisterHotKey(h, 2, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_SPACE as u32);
    let mut last_focus = 0;
    let mut edit_overlay = false;
    let mut menu_focus = 0;
    let mut click_hook = 0;
    let mut marquee_timer = false;
    let mut collapsed_poll = 0u32;
    let (ask, requests) = sync_channel::<(String, Input)>(4);
    let (send, replies) = channel();
    std::thread::spawn(move || {
        RoInitialize(1);
        while let Ok((target, cmd)) = requests.recv() {
            let state = media::update(&target, cmd).unwrap_or_else(|_| Panel {
                title: "No active media".into(),
                artist: "Start playback in a compatible app".into(),
                ..Default::default()
            });
            if send.send(state).is_err() {
                break;
            }
            PostMessageW(h, WM_APP + 4, 0, 0);
        }
    });
    let mut player: Option<Player> = None;
    let mut video: Option<VideoAttempt> = None;
    let mut optimization: Option<Optimization> = None;
    SHELL_READY.store(
        RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
        std::sync::atomic::Ordering::Relaxed,
    );
    let mut tray = add_tray(h);
    let mut retry = 0;
    let mut quiet = true;
    let mut reflow = 5u8;
    let mut last_area = array(work_area());
    let mut m: MSG = zeroed();
    let mut sign_in_retries = if at_sign_in { 5 } else { 0 };
    if !c.wall.is_empty() {
        if at_sign_in {
            retry = 2;
        } else {
            PostMessageW(h, WM_APP + 2, 0, 0);
        }
    }
    while GetMessageW(&mut m, 0, 0, 0) > 0 {
        let mut action = 0;
        let mut save = false;
        let mut restart = false;
        let mut optimized = None;
        match m.message {
            n if n == WM_APP + 3 && m.hwnd == h => {
                tray = add_tray(h);
                reflow = 6;
                let checking_video = video.take().is_some();
                if player.take().is_some() || checking_video || retry > 0 {
                    retry = 2;
                }
                arrange(h);
            }
            WM_HOTKEY if m.hwnd == h && m.wParam == 2 => {
                action = if VIEW.with_borrow(|v| v.editing) && OVERLAY.with(|b| b.get()) {
                    if edit_overlay {
                        EDIT_DOCK
                    } else {
                        25
                    }
                } else {
                    25
                };
            }
            WM_KEYDOWN
                if m.hwnd == h
                    && m.wParam == VK_ESCAPE as usize
                    && VIEW.with_borrow(|v| v.editing) =>
            {
                action = EDIT_DOCK;
            }
            COLLAPSE_MEDIA if m.hwnd == h => {
                if dragging {
                    dragging = false;
                    ReleaseCapture();
                }
                collapse_media(h, &mut click_hook);
            }
            WM_KEYDOWN
                if m.hwnd == h
                    && m.wParam == VK_ESCAPE as usize
                    && VIEW.with_borrow(|v| v.expanded) =>
            {
                collapse_media(h, &mut click_hook)
            }
            WM_MBUTTONDOWN | WM_XBUTTONDOWN if m.hwnd == h => {
                if VIEW.with_borrow(|v| {
                    !v.geometry()
                        .panel_contains(m.lParam as i16 as i32, (m.lParam >> 16) as i16 as i32)
                }) {
                    collapse_media(h, &mut click_hook);
                }
            }
            WM_KEYDOWN
                if m.hwnd == h && m.wParam == VK_ESCAPE as usize && OVERLAY.with(|b| b.get()) =>
            {
                action = 25
            }
            WM_RBUTTONUP | WM_HOTKEY | TRAY_MENU | RELAUNCH if m.hwnd == h => {
                let origin = match m.message {
                    WM_HOTKEY => Entry::Hotkey,
                    TRAY_MENU => Entry::Tray,
                    RELAUNCH => Entry::Relaunch,
                    _ => Entry::Dock,
                };
                if m.message != WM_RBUTTONUP
                    || VIEW.with_borrow(|v| {
                        !v.geometry()
                            .panel_contains(m.lParam as i16 as i32, (m.lParam >> 16) as i16 as i32)
                    })
                {
                    collapse_media(h, &mut click_hook);
                }
                if menu_allowed(origin, IsWindowVisible(h) != 0) {
                    clear_edit_press(h);
                    menu_focus = GetForegroundWindow();
                    action = menu(h, &c, player.is_some(), optimization.is_some());
                    reflow = 5;
                }
            }
            WM_LBUTTONDOWN if m.hwnd == h && VIEW.with_borrow(|v| v.editing) => {
                let (x, y) = mouse_xy(m.lParam);
                let pressed = VIEW.with_borrow_mut(|v| {
                    let g = v.geometry();
                    v.edit_press = if let Some(from) = g.shortcut_slot(x, y) {
                        Some(EditPress::Shortcut {
                            from,
                            to: Some(from),
                        })
                    } else if g.dock_slot(x, y, false) == Some(g.icons) {
                        Some(EditPress::Done)
                    } else {
                        None
                    };
                    v.edit_press.is_some()
                });
                if pressed {
                    SetCapture(h);
                    if GetCapture() != h {
                        clear_edit_press(h);
                    }
                    InvalidateRect(h, null(), 0);
                }
            }
            WM_MOUSEMOVE if m.hwnd == h && VIEW.with_borrow(|v| v.editing) => {
                let (x, y) = mouse_xy(m.lParam);
                let changed = VIEW.with_borrow_mut(|v| {
                    let next = v.geometry().shortcut_slot(x, y);
                    match v.edit_press.as_mut() {
                        Some(EditPress::Shortcut { to, .. }) if *to != next => {
                            *to = next;
                            true
                        }
                        _ => false,
                    }
                });
                if changed {
                    InvalidateRect(h, null(), 0);
                }
            }
            WM_LBUTTONDOWN if m.hwnd == h => {
                let input = VIEW.with_borrow(|v| {
                    v.input(
                        m.lParam as i16 as i32,
                        (m.lParam >> 16) as i16 as i32,
                        false,
                    )
                });
                if matches!(input, Some(Input::Volume(_) | Input::Seek(_))) {
                    drag_kind = if matches!(input, Some(Input::Seek(_))) {
                        1
                    } else {
                        2
                    };
                    dragging = true;
                    SetCapture(h);
                }
            }
            WM_MOUSEMOVE if dragging => {
                let x = m.lParam as i16 as i32;
                let y = VIEW.with_borrow(|v| v.control_y(drag_kind));
                VIEW.with_borrow_mut(|v| match v.input(x, y, true) {
                    Some(Input::Volume(f)) => v.panel.volume = Some(f),
                    Some(Input::Seek(f)) => {
                        v.panel.elapsed = (v.panel.duration as f64 * f as f64) as i64
                    }
                    _ => {}
                });
                InvalidateRect(h, null(), 0);
            }
            n if n == WM_APP + 4 => {
                if let Some(state) = replies.try_iter().last() {
                    if !dragging {
                        VIEW.with_borrow_mut(|v| {
                            if v.panel.title != state.title
                                || v.panel.artist != state.artist
                                || v.panel.id != state.id
                            {
                                let now = std::time::Instant::now();
                                v.track_since = Some(now);
                                v.expanded_since = Some(now);
                            }
                            v.panel = state;
                        });
                        InvalidateRect(h, null(), 0);
                    }
                }
            }
            n if m.hwnd == h && ((n == WM_TIMER && m.wParam == 2) || n == WM_APP + 5) => {
                if m.message == WM_APP + 5 {
                    reflow = 3
                }
                let area = array(work_area());
                if area != last_area {
                    clear_edit_press(h);
                    last_area = area;
                    reflow = 4
                }
                if reflow > 0 {
                    arrange(h);
                    reflow -= 1;
                }
                let state = visibility(h, c.auto && player.is_some());
                if IsWindowVisible(h) == 0 {
                    clear_edit_press(h);
                    collapse_media(h, &mut click_hook);
                }
                if let Some(p) = &mut player {
                    if IsWindow(p.host) != 0 && GetParent(p.host) != 0 {
                        p.pause(state.pause)
                    }
                }
            }
            WM_PAINT if m.hwnd == h => {
                DispatchMessageW(&m);
                let needed =
                    IsWindowVisible(h) != 0 && VIEW.with_borrow(|v| v.marquee_visible.get());
                if needed && !marquee_timer {
                    marquee_timer = SetTimer(h, MARQUEE_TIMER, 40, None) != 0;
                } else if !needed && marquee_timer {
                    KillTimer(h, MARQUEE_TIMER);
                    marquee_timer = false;
                }
            }
            WM_TIMER if m.hwnd == h && m.wParam == MARQUEE_TIMER => {
                if IsWindowVisible(h) == 0 {
                    KillTimer(h, MARQUEE_TIMER);
                    marquee_timer = false;
                } else {
                    InvalidateRect(h, null(), 0);
                }
            }
            WM_TIMER if m.hwnd == h && m.wParam == 3 => {
                let mut more = false;
                VIEW.with_borrow_mut(|v| {
                    for i in 0..v.icons.len() {
                        let goal = if v.hover == i as i32 && motion != 0 {
                            1.0
                        } else {
                            0.0
                        };
                        let d = goal - v.lifts[i];
                        if d.abs() < 0.025 {
                            v.lifts[i] = goal
                        } else {
                            v.lifts[i] += d * 0.36;
                            more = true;
                        }
                    }
                });
                InvalidateRect(h, null(), 0);
                if !more {
                    KillTimer(h, 3);
                }
            }
            WM_TIMER if m.hwnd == h && m.wParam == VIDEO_TIMER => {
                if let Some(mut attempt) = video.take() {
                    let running = matches!(
                        attempt.player.child.as_mut().map(|p| p.try_wait()),
                        Some(Ok(None))
                    );
                    let ready = running && attempt.player.output_ready();
                    if ready && attempt.player.band.valid(attempt.player.host, true) {
                        let plan = Plan::Video(attempt.exe);
                        quiet = !attempt.explicit;
                        accept_player(
                            h,
                            &mut c,
                            &mut player,
                            attempt.player,
                            attempt.target,
                            &plan,
                        );
                        stats(|s| s.video_status = "video output configured");
                    } else if !running || ready || Instant::now() >= attempt.until {
                        drop(attempt.player);
                        if let Some(fallback) = attempt.profile.fallback() {
                            match VideoAttempt::launch(
                                attempt.target,
                                attempt.cover,
                                attempt.exe,
                                fallback,
                                attempt.explicit,
                                attempt.low_gpu,
                            ) {
                                Ok(next) => video = Some(next),
                                Err(e) => video_failure(h, attempt.explicit, e),
                            }
                        } else {
                            video_failure(
                                h,
                                attempt.explicit,
                                if ready { BAD_BAND } else { VIDEO_FAIL },
                            );
                        }
                    } else {
                        video = Some(attempt);
                    }
                }
                if video.is_none() {
                    KillTimer(h, VIDEO_TIMER);
                }
            }
            WM_TIMER if m.hwnd == h && m.wParam == 4 => {
                KillTimer(h, 4);
                if let Some(p) = &player {
                    if p.child.is_none() {
                        let frame = GIF.with_borrow_mut(|slot| {
                            let (_, a, _) = slot
                                .as_mut()
                                .filter(|(owner, _, _)| *owner == p.host)
                                .ok_or("No animation")?;
                            if !p.paused {
                                a.advance()?;
                                stats(|s| s.wall_frames += 1);
                            }
                            Ok::<u32, &str>(a.delay)
                        });
                        match frame {
                            Ok(delay) => {
                                if !p.paused {
                                    InvalidateRect(p.host, null(), 0);
                                    UpdateWindow(p.host);
                                }
                                SetTimer(h, 4, if p.paused { 200 } else { delay }, None);
                            }
                            Err(e) => {
                                player = None;
                                stats(|s| s.status = e);
                                if !quiet {
                                    warn(h, e)
                                }
                            }
                        }
                    }
                }
            }
            WM_LBUTTONUP if m.hwnd == h && VIEW.with_borrow(|v| v.editing) => {
                let (x, y) = mouse_xy(m.lParam);
                let (press, g) = VIEW.with_borrow_mut(|v| (v.edit_press.take(), v.geometry()));
                if press.is_some() && GetCapture() == h {
                    ReleaseCapture();
                    match press {
                        Some(EditPress::Done) if g.dock_slot(x, y, false) == Some(g.icons) => {
                            action = EDIT_DOCK;
                        }
                        Some(EditPress::Shortcut { from, .. }) => {
                            if let Some(to) = g.shortcut_slot(x, y) {
                                save = presentation::move_shortcut(&mut c.items, from, to);
                            }
                        }
                        _ => {}
                    }
                }
                InvalidateRect(h, null(), 0);
            }
            WM_LBUTTONUP if m.hwnd == h => {
                let input = VIEW.with_borrow(|v| {
                    v.input(
                        m.lParam as i16 as i32,
                        if dragging {
                            v.control_y(drag_kind)
                        } else {
                            (m.lParam >> 16) as i16 as i32
                        },
                        dragging,
                    )
                    .map(|cmd| (v.panel.id.clone(), cmd))
                });
                let was_dragging = dragging;
                if dragging {
                    ReleaseCapture();
                    dragging = false;
                }
                if let Some(req) = input {
                    let _ = ask.try_send(req);
                    continue;
                }
                if was_dragging {
                    continue;
                }
                let i =
                    VIEW.with_borrow(|v| v.slot(m.lParam as i16 as i32, (m.lParam >> 16) as i32));
                if i != c.items.len() as i32
                    && VIEW.with_borrow(|v| {
                        !v.geometry()
                            .panel_contains(m.lParam as i16 as i32, (m.lParam >> 16) as i16 as i32)
                    })
                {
                    collapse_media(h, &mut click_hook);
                }
                if let Some(path) = c.items.get(i as usize) {
                    if ShellExecuteW(
                        h,
                        null(),
                        wide(path).as_ptr(),
                        null(),
                        null(),
                        SW_SHOWNORMAL,
                    ) <= 32
                    {
                        warn(h, "Shortcut unavailable. Right-click to replace it.")
                    } else if OVERLAY.with(|b| b.replace(false)) {
                        leave_overlay(h, 0);
                    }
                } else if i == c.items.len() as i32 {
                    action = 6
                }
            }
            WM_TIMER if m.hwnd == h => {
                if let Some(result) = optimization.as_mut().and_then(Optimization::poll) {
                    optimization = None;
                    match result {
                        Ok(optimized_path) => {
                            optimized = Some(optimized_path);
                            restart = true;
                            action = 33;
                        }
                        Err(e) => warn(h, e),
                    }
                }

                if !tray {
                    tray = add_tray(h);
                }
                collapsed_poll = collapsed_poll.wrapping_add(1);
                if IsWindowVisible(h) != 0
                    && (collapsed_poll % 3 == 0 || VIEW.with_borrow(|v| v.expanded))
                {
                    let _ = ask.try_send((String::new(), Input::Poll));
                }
                if retry > 0 && video.is_none() {
                    retry -= 1;
                    if retry == 0 {
                        restart = true
                    }
                }
                if let Some(p) = &mut player {
                    if IsWindow(p.host) == 0 || GetParent(p.host) == 0 {
                        stats(|s| s.status = "surface lost, retry scheduled");
                        player = None;
                        if video.is_none() {
                            retry = 3;
                        }
                    } else if p.failed
                        || !p.band.valid(p.host, !p.paused)
                        || TRACE.with_borrow(|s| s.wall_fail > 3)
                    {
                        ShowWindow(p.host, SW_HIDE);
                        player = None;
                        stats(|s| s.status = BAD_BAND);
                        warn(h, BAD_BAND);
                    } else if matches!(p.child.as_mut().map(|c| c.try_wait()), Some(Ok(Some(_)))) {
                        stats(|s| s.status = "video player exited");
                        player = None;
                        if !quiet {
                            warn(
                                h,
                                "mpv exited. Check the file and decoder, then choose Resume.",
                            )
                        }
                    }
                }
            }
            n if n == WM_APP + 1 => {
                clear_edit_press(h);
                arrange(h);
                restart = m.wParam as u32 == WM_DISPLAYCHANGE && player.is_some();
            }
            n if n == WM_APP + 2 => restart = true,
            _ => {
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        let mut pending = optimized;
        match action {
            1 => {
                if let Some(path) = choose(h, "Choose a local video or animated image") {
                    optimization = None;
                    pending = Some(path);
                    restart = true;
                }
            }
            2 => {
                optimization = None;
                player = None;
                video = None;
                retry = 0;
                c.wall.clear();
                stats(|s| s.status = "stopped");
                save = true
            }
            3 => restart = true,
            4 => {
                c.cover = !c.cover;
                restart = player.is_some();
                save = true
            }
            5 => {
                if let Some(path) = choose(h, "Add a trusted shortcut, program or file") {
                    c.items.push(path);
                    save = true
                }
            }
            6 => {
                if VIEW.with_borrow(|v| v.expanded) {
                    collapse_media(h, &mut click_hook);
                } else {
                    VIEW.with_borrow_mut(|v| {
                        v.expanded = true;
                        v.expanded_since = Some(std::time::Instant::now());
                    });
                    arrange(h);
                    click_hook = SetWindowsHookExW(
                        WH_MOUSE_LL,
                        Some(click_away),
                        GetModuleHandleW(null()),
                        0,
                    );
                    let _ = ask.try_send((String::new(), Input::Poll));
                }
            }
            7 => break,
            EDIT_DOCK => {
                clear_edit_press(h);
                if dragging {
                    dragging = false;
                    ReleaseCapture();
                }
                collapse_media(h, &mut click_hook);
                let editing = VIEW.with_borrow_mut(|v| {
                    v.editing = !v.editing;
                    v.hover = -1;
                    v.lifts.fill(0.0);
                    v.editing
                });
                if editing {
                    if IsWindowVisible(h) == 0 && !OVERLAY.with(|b| b.get()) {
                        edit_overlay = true;
                        last_focus = menu_focus;
                        OVERLAY.with(|b| b.set(true));
                        visibility(h, c.auto && player.is_some());
                    }
                    SetForegroundWindow(h);
                } else if std::mem::take(&mut edit_overlay) {
                    OVERLAY.with(|b| b.set(false));
                    leave_overlay(h, last_focus);
                    PostMessageW(h, WM_APP + 5, 0, 0);
                }
                InvalidateRect(h, null(), 0);
            }
            25 => {
                clear_edit_press(h);
                let showing = OVERLAY.with(|x| {
                    let showing = !x.get();
                    x.set(showing);
                    showing
                });
                if showing {
                    last_focus = GetForegroundWindow();
                    arrange(h);
                    visibility(h, c.auto && player.is_some());
                    SetForegroundWindow(h);
                    let _ = ask.try_send((String::new(), Input::Poll));
                } else {
                    edit_overlay = false;
                    VIEW.with_borrow_mut(|v| v.editing = false);
                    collapse_media(h, &mut click_hook);
                    leave_overlay(h, last_focus);
                }
                reflow = 3;
                PostMessageW(h, WM_APP + 5, 0, 0);
            }
            29 => {
                optimization = None;
                // Release the decoder and surface entirely. Do not touch the saved path.
                video = None;
                player = None;
                retry = 0;
                restart = false;
                KillTimer(h, 4);
                KillTimer(h, VIDEO_TIMER);
                stats(|s| s.status = "paused by user");
            }
            28 => {
                c.low_gpu = !c.low_gpu;
                if fs::write(
                    c.file.with_file_name("video-renderer.txt"),
                    if c.low_gpu { "low" } else { "quality" },
                )
                .is_err()
                {
                    warn(h, "Could not save video rendering preference.");
                }
                pending = video.as_ref().map(|v| v.target.clone());
                restart = pending.is_some() || player.as_ref().is_some_and(|p| p.child.is_some());
            }
            30 | 31 => {
                if let Some(input) =
                    choose(h, "Choose a video to optimize. The original will be kept.")
                {
                    let preset = if action == 30 {
                        optimize::Preset::Economy
                    } else {
                        optimize::Preset::Full4k
                    };
                    match Optimization::start(&c, Path::new(&input), preset) {
                        Ok(job) => optimization = Some(job),
                        Err(e) => warn(h, e),
                    }
                }
            }
            32 => {
                optimization = None;
            }
            26 => {
                if let Err(code) = toggle_startup() {
                    warn(
                        h,
                        &format!("Could not change launch at sign-in (Windows error {code})."),
                    );
                }
            }
            40..=44 => {
                c.theme = GlassTheme::ALL[(action - 40) as usize];
                // Theme changes are independent of wallpaper, player approval and shortcut settings.
                if let Err(e) = fs::write(c.file.with_file_name("theme.txt"), c.theme.name()) {
                    warn(h, &format!("Could not save glass theme: {e}"));
                }
                VIEW.with_borrow_mut(|v| v.theme = c.theme);
                InvalidateRect(h, null(), 0);
            }
            20 => {
                c.auto = !c.auto;
                save = true;
            }
            10..=19 => {
                c.items.remove(action as usize - 10);
                save = true
            }
            _ => {}
        }
        if save {
            if c.save().is_err() {
                warn(h, "Could not save settings. Changes are temporary.")
            }
            VIEW.with_borrow_mut(|v| v.reload(&c));
            arrange(h);
        }
        if restart {
            let target = pending.unwrap_or_else(|| c.wall.clone());
            let explicit = matches!(action, 1 | 3 | 28 | 33);
            let player_file = if target.is_empty() || is_gif(Path::new(&target)) {
                None
            } else {
                bundled_mpv()
            };
            let plan = resolve(&target, player_file);
            if plan == Plan::Hold {
                if !target.is_empty() {
                    const MISSING_MPV: &str = "The verified mpv player is missing or changed. Follow the one-time video setup in START-HERE.txt.";
                    video_failure(h, explicit, MISSING_MPV);
                } else if player.is_none() && video.is_none() {
                    stats(|s| s.status = "idle");
                }
                visibility(h, c.auto && player.is_some());
                continue;
            }
            drop(video.take());
            retry = 0;
            stats(|s| {
                s.attempt = None;
                s.attach_error = 0;
                s.status = "starting";
            });
            match plan {
                Plan::Video(exe) => {
                    let profile = video::initial_profile(c.low_gpu);
                    match VideoAttempt::launch(target, c.cover, exe, profile, explicit, c.low_gpu) {
                        Ok(next) => {
                            if SetTimer(h, VIDEO_TIMER, 125, None) != 0 {
                                video = Some(next);
                            } else {
                                video_failure(
                                    h,
                                    explicit,
                                    "Could not start the video readiness check.",
                                );
                            }
                        }
                        Err(e) => {
                            video_failure(h, explicit, e);
                            if !explicit && e == NO_BAND && sign_in_retries > 0 {
                                sign_in_retries -= 1;
                                retry = 2;
                            }
                        }
                    }
                }
                Plan::Gif => {
                    match Player::start(&target, c.cover, None, video::Profile::Normal, false) {
                        Ok(next) => {
                            quiet = !explicit;
                            stats(|s| {
                                s.wall_frames = 0;
                                s.wall_fail = 0;
                            });
                            accept_player(h, &mut c, &mut player, next, target, &plan);
                        }
                        Err(e) => {
                            stats(|s| s.status = e);
                            if explicit || e == NO_BAND || e == BAD_BAND || e == DRAW_FAIL {
                                warn(h, e);
                            }
                        }
                    }
                }
                Plan::Hold => unreachable!(),
            }
        }
    }
    clear_edit_press(h);
    collapse_media(h, &mut click_hook);
    notify(h, NIM_DELETE);
    drop(player);
    if hot != 0 {
        UnregisterHotKey(h, 1);
    }
    if overlay_hot != 0 {
        UnregisterHotKey(h, 2);
    }
    if hook != 0 {
        UnhookWinEvent(hook);
    }
    DestroyWindow(h);
    CloseHandle(lock);
}

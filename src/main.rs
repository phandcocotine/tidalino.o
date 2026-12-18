#![cfg_attr(windows, windows_subsystem = "windows")]
mod animation;
#[cfg(windows)]
mod desktop;
#[cfg(any(windows, test))]
mod optimize;
mod presentation;
#[cfg(any(windows, test))]
mod recovery;
#[cfg(any(windows, test))]
mod video;
const MAX: usize = 10;
fn layout(left: i32, right: i32, bottom: i32, n: usize, dpi: i32) -> (i32, i32, i32, i32) {
    let step = dpi
        .min((right - left) * 4 / 5 * 96 / (n as i32 * 96 + 244))
        .max(1);
    let geometry = presentation::DockDesign::new(step, n);
    let width = geometry.width;
    (
        left + (right - left - width) / 2,
        bottom - geometry.dock_h - geometry.px(12),
        width,
        step,
    )
}
fn options(cover: bool) -> Vec<&'static str> {
    vec![
        "--no-config",
        "--access-references=no",
        "--autoload-files=no",
        "--load-scripts=no",
        "--ytdl=no",
        #[cfg(any(windows, test))]
        "--media-controls=no",
        "--no-audio",
        "--no-sub",
        "--no-osc",
        "--osd-level=0",
        "--loop-file=inf",
        "--cache=no",
        "--demuxer-max-bytes=4MiB",
        "--image-display-duration=inf",
        "--no-input-default-bindings",
        "--no-input-media-keys",
        "--input-terminal=no",
        "--no-border",
        "--no-terminal",
        if cover { "--panscan=1" } else { "--panscan=0" },
    ]
}
fn check() -> bool {
    let (x, y, w, h) = layout(0, 1920, 1040, 4, 96);
    (x * 2 + w - 1920).abs() <= 1
        && y + presentation::DockDesign::new(h, 4).dock_h < 1040
        && options(true).contains(&"--no-audio")
        && MAX >= 4
}
fn sample_path() -> std::path::PathBuf {
    std::env::current_exe()
        .unwrap()
        .with_file_name("sample.gif")
}
fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--check-video")) {
        let mut args = std::env::args_os().skip(2);
        let result = args.next().zip(args.next()).and_then(|(player, file)| {
            let player = std::path::PathBuf::from(player);
            let file = std::path::PathBuf::from(file);
            if !player.is_absolute() || !file.is_absolute() || !player.is_file() || !file.is_file()
            {
                return None;
            }
            std::process::Command::new(player)
                .args(options(true))
                .args([
                    "--hwdec=no",
                    "--vo=null",
                    "--loop-file=no",
                    "--frames=3",
                    "--terminal=yes",
                    "--msg-level=all=error,term-msg=info",
                    "--term-playing-msg=TIDELINE_DECODE_STARTED",
                    "--",
                ])
                .arg(file)
                .output()
                .ok()
        });
        std::process::exit(
            if result.is_some_and(|o| {
                o.status.success()
                    && o.stdout.split(|b| *b == b'\n').any(|line| {
                        line.strip_suffix(b"\r").unwrap_or(line) == b"TIDELINE_DECODE_STARTED"
                    })
            }) {
                0
            } else {
                2
            },
        );
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--check-sample")) {
        std::process::exit(if verify_gif(&sample_path()) { 0 } else { 2 })
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--check-gif")) {
        std::process::exit(
            if std::env::args_os()
                .nth(2)
                .is_some_and(|f| verify_gif(std::path::Path::new(&f)))
            {
                0
            } else {
                2
            },
        )
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--self-test")) {
        std::process::exit(if check() { 0 } else { 1 })
    }
    #[cfg(windows)]
    unsafe {
        desktop::run()
    }
    #[cfg(not(windows))]
    eprintln!("Desktop requires Windows")
}
#[test]
fn centered() {
    for n in 0..=MAX {
        for dpi in [96, 144, 192] {
            let (x, y, w, h) = layout(40, 1064, 730, n, dpi);
            assert!(
                (x * 2 + w - 1104).abs() <= 1
                    && w < 1024
                    && y + presentation::DockDesign::new(h, n).height(false) < 730
            )
        }
    }
}
#[test]
fn playback() {
    assert!(check());
    assert_ne!(options(true), options(false));
    assert!(options(false).contains(&"--loop-file=inf"))
}
fn verify_gif(path: &std::path::Path) -> bool {
    let Ok(mut a) = animation::Animation::open(path) else {
        return false;
    };
    (0..80).all(|_| a.advance().is_ok())
}
#[derive(PartialEq, Debug)]
struct Policy {
    dock: bool,
    pause: bool,
}
fn policy(desktop: bool, covered: bool, enabled: bool) -> Policy {
    Policy {
        dock: desktop && !covered,
        pause: enabled && covered,
    }
}
fn covers(rect: [i32; 4], screen: [i32; 2], zoomed: bool, work: [i32; 4]) -> bool {
    let [l, t, r, b] = rect;
    (l <= 0 && t <= 0 && r >= screen[0] && b >= screen[1])
        || (zoomed && l <= work[0] + 2 && t <= work[1] + 2 && r >= work[2] - 2 && b >= work[3] - 2)
}
#[test]
fn transitions() {
    let states = [
        (true, false),
        (false, false),
        (false, true),
        (false, true),
        (true, false),
    ];
    let got = states.map(|(d, c)| policy(d, c, true));
    assert_eq!(
        got.each_ref().map(|s| s.dock),
        [true, false, false, false, true]
    );
    assert_eq!(got.map(|s| s.pause), [false, false, true, true, false]);
    assert!(!policy(false, true, false).pause);
}
#[test]
fn monitors() {
    let work = [0, 0, 1920, 1040];
    let s = [1920, 1080];
    assert!(covers(work, s, true, work));
    assert!(!covers(work, s, false, work));
    assert!(covers([0, 0, 1920, 1080], s, false, work));
    assert!(!covers([1920, 0, 3840, 1080], s, true, work));
}
#[test]
fn sample_loops() {
    let mut a = animation::Animation::open(std::path::Path::new("sample.gif")).unwrap();
    let first = a.pixels.clone();
    a.advance().unwrap();
    assert_ne!(a.pixels, first);
    for _ in 1..75 {
        a.advance().unwrap()
    }
    assert_eq!(a.pixels, first);
}
#[test]
fn rejects_invalid() {
    assert!(!verify_gif(std::path::Path::new("Cargo.toml")));
    assert!(!verify_gif(std::path::Path::new("missing.gif")))
}

fn overlaps(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1]
}
#[test]
fn desktop_with_window() {
    let dock = [400, 690, 664, 750];
    assert!(overlaps(dock, [0, 100, 401, 800]));
    assert!(!overlaps(dock, [0, 0, 1200, 690]));
    assert!(!policy(!overlaps(dock, [410, 500, 800, 750]), false, true).dock);
}

#[test]
fn old_sample_also_loops() {
    assert!(verify_gif(std::path::Path::new("fixtures/ten-frames.gif")));
}

#[test]
fn compatibility_profile_disables_hardware_and_retains_wallpaper_safety() {
    let normal = video::profile_options(video::Profile::Normal);
    let software = video::profile_options(video::Profile::Software);
    assert!(normal.contains(&"--hwdec=auto-safe"));
    assert!(software.contains(&"--hwdec=no"));
    assert!(!software.contains(&"--hwdec=auto-safe"));
    assert!(options(true).contains(&"--no-input-media-keys"));
    assert!(options(true).contains(&"--loop-file=inf"));
}

#[test]
fn video_readiness_requires_a_successful_boolean_result_for_our_request() {
    use video::output_ready;
    assert!(output_ready(
        br#"{"data":true,"request_id":431,"error":"success"}"#
    ));
    assert!(output_ready(
        br#" { "error": "success", "data": true, "request_id": 431 } "#
    ));
    assert!(!output_ready(
        br#"{"data":false,"request_id":431,"error":"success"}"#
    ));
    assert!(!output_ready(
        br#"{"data":true,"request_id":4310,"error":"success"}"#
    ));
    assert!(!output_ready(
        br#"{"data":true,"request_id":431,"error":"property unavailable"}"#
    ));
    assert!(!output_ready(br#"{"event":"file-loaded"}"#));
    assert!(!output_ready(
        br#"{"data":"true","request_id":431,"error":"success"}"#
    ));
}

#[test]
fn windows_embedding_uses_the_unsigned_low_handle_bits() {
    assert_eq!(video::wid_arg(-1), "--wid=4294967295");
    assert_eq!(video::wid_arg(0x1_c000_0001), "--wid=3221225473");
}

#[test]
fn optimizer_caps_source_and_never_needs_a_shell() {
    use std::path::Path;
    let args = optimize::encoder_args(
        optimize::Preset::Economy,
        Path::new("new copy.mp4"),
        Path::new("original 4K.mp4"),
    );
    assert!(args.iter().any(|a| a == "--ovc=libx264"));
    assert!(args.iter().any(|a| a == "--no-audio"));
    assert!(args
        .iter()
        .any(|a| a.to_string_lossy().contains("min(source_fps,30)")));
    assert!(args
        .iter()
        .any(|a| a.to_string_lossy().contains("min(iw,1920)")));
    assert!(args
        .iter()
        .any(|a| a.to_string_lossy().contains("min(ih,1080)")));
    assert_eq!(args[args.len() - 2], "--");
    assert_eq!(args[args.len() - 1], "original 4K.mp4");
    assert!(optimize::Preset::Full4k
        .filter()
        .contains("min(source_fps,24)"));
}

#[test]
fn production_tray_exposes_consumer_controls_but_no_dev_entries() {
    let menu = include_str!("desktop.rs")
        .split("unsafe fn menu(")
        .nth(1)
        .unwrap()
        .split("unsafe fn leave_overlay(")
        .next()
        .unwrap();
    for label in [
        "Show dock on &desktop",
        "Diagnostics",
        "Preview included GIF",
        "Video player setup",
        "Video compatibility mode",
    ] {
        assert!(!menu.contains(label), "development option leaked: {label}");
    }
    for label in [
        "Choose wallpaper",
        "Optimize and use video",
        "Low GPU video rendering",
        "Bring dock forward",
        "Launch at Windows sign-in",
        "Pause wallpaper",
        "Add shortcut",
        "Edit dock",
    ] {
        assert!(menu.contains(label), "missing user option: {label}");
    }
}

#[test]
fn wallpaper_mpv_does_not_register_for_windows_now_playing() {
    // Shared by each playback profile, including software fallback.
    assert!(options(true).contains(&"--media-controls=no"));
    assert!(options(false).contains(&"--media-controls=no"));
    let transcode = optimize::encoder_args(
        optimize::Preset::Economy,
        "copy.mp4".as_ref(),
        "source.mp4".as_ref(),
    );
    assert!(transcode.iter().any(|arg| arg == "--media-controls=no"));
}

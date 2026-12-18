//! Recovery policy shared by Windows and headless regression tests.
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub enum Plan {
    Hold,
    Gif,
    Video(PathBuf),
}

pub fn is_gif(p: &Path) -> bool {
    p.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
}

// The caller verifies the bundled player. No chooser or PATH search during playback.
pub fn resolve(path: &str, bundled: Option<PathBuf>) -> Plan {
    if path.is_empty() {
        Plan::Hold
    } else if is_gif(Path::new(path)) {
        Plan::Gif
    } else {
        bundled.map_or(Plan::Hold, Plan::Video)
    }
}

#[derive(Clone, Copy)]
pub enum Entry {
    Dock,
    Hotkey,
    Tray,
    Relaunch,
}
pub fn menu_allowed(entry: Entry, visible: bool) -> bool {
    visible || !matches!(entry, Entry::Dock)
}
pub fn desktop_active(dock: bool, shell: bool, class: &str) -> bool {
    dock || shell
        || matches!(
            class,
            "WorkerW" | "Progman" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        )
}
pub fn commit(wall: &mut String, pending: Option<String>, plan: &Plan) -> bool {
    if *plan == Plan::Hold {
        return false;
    }
    if let Some(p) = pending {
        *wall = p;
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_video_without_player_stays_idle() {
        for _ in 0..3 {
            assert_eq!(resolve(r"C:\media\saved.mp4", None), Plan::Hold)
        }
        assert_eq!(resolve("", None), Plan::Hold);
    }
    #[test]
    fn bundled_player_resumes_silently() {
        let exe = PathBuf::from(r"C:\mpv\mpv.exe");
        assert_eq!(resolve("clip.mkv", Some(exe.clone())), Plan::Video(exe))
    }
    #[test]
    fn missing_player_does_not_commit_an_initial_or_replacement_video() {
        for old in ["", "old.gif", "old.mp4"] {
            let mut wall = old.to_owned();
            let plan = resolve("new.mp4", None);
            assert!(!commit(&mut wall, Some("new.mp4".into()), &plan));
            assert_eq!(wall, old);
            assert_eq!(
                resolve(&wall, None),
                if old == "old.gif" {
                    Plan::Gif
                } else {
                    Plan::Hold
                }
            );
        }
    }
    #[test]
    fn sample_recovery_never_uses_mpv() {
        let mut wall = "stale.mp4".to_owned();
        let p = resolve("sample.GIF", None);
        assert_eq!(p, Plan::Gif);
        assert!(commit(&mut wall, Some("sample.GIF".into()), &p));
        assert_eq!(resolve(&wall, None), Plan::Gif);
    }
    #[test]
    fn hidden_dock_has_independent_recovery() {
        for v in [false, true] {
            for e in [Entry::Hotkey, Entry::Tray, Entry::Relaunch] {
                assert!(menu_allowed(e, v))
            }
        }
        assert!(!menu_allowed(Entry::Dock, false));
    }
    #[test]
    fn show_desktop_after_chooser() {
        let states = [
            "#32770",
            "CabinetWClass",
            "Shell_TrayWnd",
            "WorkerW",
            "Progman",
            "Chrome_WidgetWin_1",
        ];
        assert_eq!(
            states.map(|name| crate::policy(desktop_active(false, false, name), false, true).dock),
            [false, false, true, true, true, false]
        );
        assert!(desktop_active(true, false, "Tideline"));
        assert!(!crate::policy(desktop_active(false, true, ""), true, true).dock);
    }
}

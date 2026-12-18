#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Strategy {
    Raised,
    Classic,
}
pub fn choose_layout(
    layered_icons: bool,
    child_below: bool,
    classic_below: bool,
) -> Option<Strategy> {
    if layered_icons && child_below {
        Some(Strategy::Raised)
    } else if !layered_icons && classic_below {
        Some(Strategy::Classic)
    } else {
        None
    }
}
pub fn safe_class(s: &str) -> &str {
    match s {
        "WorkerW"
        | "Progman"
        | "SHELLDLL_DefView"
        | "Shell_TrayWnd"
        | "Shell_SecondaryTrayWnd"
        | "SysListView32"
        | "TidelineRecovery022"
        | "TidelineSurface"
        | "TidelinePreview"
        | "#32768"
        | "#32770"
        | "CabinetWClass"
        | "ApplicationFrameWindow"
        | "Windows.UI.Core.CoreWindow" => s,
        "" => "none",
        _ => "other",
    }
}
pub fn intersects_primary(r: [i32; 4], s: [i32; 2]) -> bool {
    s[0] > 0 && s[1] > 0 && r[0] <= 0 && r[1] <= 0 && r[2] >= s[0] && r[3] >= s[1]
}
pub fn valid_work(w: [i32; 4], s: [i32; 2]) -> [i32; 4] {
    if w[0] >= 0
        && w[1] >= 0
        && w[2] <= s[0]
        && w[3] <= s[1]
        && w[2] - w[0] >= 240
        && w[3] - w[1] >= 160
    {
        w
    } else {
        [0, 0, s[0], s[1]]
    }
}
pub fn reason(desktop: bool, full: bool, overlap: bool) -> &'static str {
    if full {
        "screen covered"
    } else if !desktop {
        "foreground application"
    } else if overlap {
        "application overlaps dock"
    } else {
        "desktop clear"
    }
}
pub fn is_obstacle(
    tool: bool,
    noactivate: bool,
    foreground: bool,
    transparent: bool,
    cloaked: bool,
) -> bool {
    !transparent && !cloaked && (foreground || !(tool && noactivate))
}
/// A window with visible styles can still sit below a raised Explorer desktop.
pub fn dock_obstacle(
    overlap: bool,
    full: bool,
    below_desktop: bool,
    foreground: bool,
) -> (bool, bool) {
    if below_desktop && !foreground {
        (false, false)
    } else {
        (overlap, full)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raised_requires_safe_band() {
        assert_eq!(choose_layout(true, true, false), Some(Strategy::Raised));
        assert_eq!(choose_layout(true, false, true), None);
        assert_eq!(choose_layout(false, false, true), Some(Strategy::Classic));
        assert_eq!(choose_layout(false, true, false), None)
    }
    #[test]
    fn negative_virtual_origin() {
        let s = [1920, 1080];
        assert!(intersects_primary([-2560, -100, 1920, 1300], s));
        assert!(!intersects_primary([-2560, 0, 0, 1080], s));
        assert!(!intersects_primary([1, 0, 1920, 1080], s))
    }
    #[test]
    fn broken_work_area() {
        let s = [1920, 1080];
        for r in [[0; 4], [-1200, 0, 0, 1080], [0, 0, 4000, 1080]] {
            assert_eq!(valid_work(r, s), [0, 0, 1920, 1080])
        }
        assert_eq!(valid_work([48, 0, 1920, 1080], s), [48, 0, 1920, 1080])
    }
    #[test]
    fn redact_dynamic_class() {
        for s in [
            r"C:\Users\example",
            "song · artist",
            "https://example.invalid",
            "WorkerW123",
        ] {
            assert_eq!(safe_class(s), "other")
        }
        assert_eq!(safe_class("WorkerW"), "WorkerW")
    }
    #[test]
    fn overlays_are_not_maximized_apps() {
        assert!(!is_obstacle(true, true, false, false, false));
        assert!(!is_obstacle(false, false, true, false, true));
        assert!(is_obstacle(false, false, false, false, false));
        assert!(is_obstacle(true, true, true, false, false));
        assert_eq!(reason(true, false, false), "desktop clear");
        assert_eq!(reason(true, false, true), "application overlaps dock")
    }
}

#[cfg(test)]
mod dock_regression_26300 {
    use super::*;
    #[test]
    fn raised_desktop_ignores_app_behind_it_for_dock_only() {
        // A maximized window still has WS_VISIBLE after Explorer raises Progman.
        let (dock, full) = dock_obstacle(true, true, true, false);
        assert!(!dock && !full);
        assert!(crate::policy(true, true, true).pause);
    }
    #[test]
    fn foreground_or_above_plane_obstacles_still_hide_dock() {
        assert_eq!(dock_obstacle(true, true, false, false), (true, true));
        assert_eq!(dock_obstacle(true, true, true, true), (true, true));
        assert_eq!(dock_obstacle(true, false, false, false), (true, false));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassTheme {
    #[default]
    White,
    Pink,
    Red,
    Black,
    Blue,
}
impl GlassTheme {
    pub const ALL: [Self; 5] = [Self::White, Self::Pink, Self::Red, Self::Black, Self::Blue];
    pub fn name(self) -> &'static str {
        match self {
            Self::White => "White",
            Self::Pink => "Pink",
            Self::Red => "Red",
            Self::Black => "Black",
            Self::Blue => "Blue",
        }
    }
    pub fn parse(s: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|x| x.name() == s.trim())
            .unwrap_or_default()
    }
    pub fn tint(self) -> [u8; 3] {
        match self {
            Self::White => [75, 71, 74],
            Self::Pink => [105, 51, 80],
            Self::Red => [105, 41, 44],
            Self::Black => [31, 31, 35],
            Self::Blue => [40, 66, 100],
        }
    }
}
#[derive(Clone, Copy)]
pub struct DockDesign {
    pub step: i32,
    pub icons: usize,
    pub width: i32,
    pub media_w: i32,
    pub dock_h: i32,
    pub panel_w: i32,
    pub panel_h: i32,
    pub stack: i32,
}
impl DockDesign {
    pub fn new(step: i32, icons: usize) -> Self {
        let sc = |px| (step * px + 48) / 96;
        let media_w = sc(243);
        let width = media_w + icons as i32 * step;
        let panel_h = sc(156);
        Self {
            step,
            icons,
            width,
            media_w,
            dock_h: sc(88),
            panel_w: sc(326).min(width),
            panel_h,
            stack: panel_h + sc(4),
        }
    }
    pub fn px(self, n: i32) -> i32 {
        (self.step * n + 48) / 96
    }
    pub fn height(self, expanded: bool) -> i32 {
        self.dock_h + if expanded { self.stack } else { 0 }
    }
    pub fn panel_contains(self, x: i32, y: i32) -> bool {
        (0..self.panel_w).contains(&x) && (0..self.panel_h).contains(&y)
    }
    pub fn dock_slot(self, x: i32, y: i32, expanded: bool) -> Option<usize> {
        let start = if expanded { self.stack } else { 0 };
        if x < 0 || x >= self.width || y < start || y >= start + self.dock_h {
            return None;
        }
        if x < self.media_w {
            Some(self.icons)
        } else {
            Some(((x - self.media_w) / self.step) as usize)
        }
    }
}
/// Pause at both ends, then retrace to the leading edge instead of jumping.
pub fn marquee_offset(text: i32, visible: i32, elapsed: u64, speed: i32) -> i32 {
    let over = (text - visible).max(0) as u64;
    if over == 0 || visible <= 0 || speed <= 0 {
        return 0;
    }
    let speed = speed as u64;
    let travel = (over * 1000).div_ceil(speed);
    let phase = elapsed % (travel * 2 + 1900);
    if phase < 1000 {
        0
    } else if phase < travel + 1000 {
        (((phase - 1000) * speed) / 1000).min(over) as i32
    } else if phase < travel + 1900 {
        over as i32
    } else {
        over.saturating_sub((phase - travel - 1900) * speed / 1000) as i32
    }
}
pub fn run_command(path: &str) -> Option<String> {
    if path.is_empty()
        || path.contains(['"', '\0', '\r', '\n'])
        || path.encode_utf16().count() + 2 >= 260
    {
        return None;
    }
    Some(format!("\"{path}\""))
}
#[cfg(test)]
mod mockup_regressions {
    use super::*;
    #[test]
    fn six_icons_align_to_the_supplied_design() {
        let g = DockDesign::new(96, 6);
        assert_eq!((g.media_w, g.dock_h, g.panel_h), (243, 88, 156));
        assert_eq!(g.width, 819);
        assert_eq!(g.dock_slot(0, 0, false), Some(6));
        assert_eq!(g.dock_slot(25, 0, true), None);
        assert_eq!(g.dock_slot(25, g.stack, true), Some(6));
        assert_eq!(g.dock_slot(818, g.stack, true), Some(5));
    }
    #[test]
    fn default_and_named_themes_are_stable() {
        assert_eq!(GlassTheme::parse("bogus"), GlassTheme::White);
        assert_eq!(GlassTheme::parse("Pink").name(), "Pink");
        assert_ne!(GlassTheme::Black.tint(), GlassTheme::Red.tint());
    }
    #[test]
    fn startup_command_quotes_spaces_and_rejects_invalid_paths() {
        assert_eq!(
            run_command(r"C:\Program Files\Tideline\tideline.exe").unwrap(),
            r#""C:\Program Files\Tideline\tideline.exe""#
        );
        assert!(run_command("bad\"path").is_none());
        assert!(run_command(&"a".repeat(260)).is_none());
    }
}

#[cfg(test)]
mod media_card_regressions {
    use super::*;

    #[test]
    fn roomier_card_under_same_rail_and_capped_to_window() {
        let g = DockDesign::new(96, 4);
        assert_eq!(
            (g.width, g.media_w, g.panel_w, g.panel_h),
            (627, 243, 326, 156)
        );
        assert_eq!(DockDesign::new(96, 0).panel_w, 243);
        assert!(g.panel_contains(300, 75));
        assert!(!g.panel_contains(326, 75));
        assert!(!g.panel_contains(0, 156));
        assert_eq!(g.dock_slot(10, g.stack + 5, true), Some(4));
    }

    #[test]
    fn marquee_reveals_tail_at_a_constant_speed_and_holds_at_either_end() {
        assert_eq!(marquee_offset(95, 100, 2000, 40), 0);
        assert_eq!(marquee_offset(180, 100, 950, 40), 0);
        assert_eq!(marquee_offset(180, 100, 2000, 40), 40);
        assert_eq!(marquee_offset(180, 100, 3500, 40), 80);
        assert_eq!(marquee_offset(180, 100, 4400, 40), 60);
        assert_eq!(marquee_offset(180, 100, 6000, 40), 0);
    }
}

#[test]
fn startup_can_repair_an_entry_pointing_to_an_old_portable_copy() {
    let current = r"D:\Tideline Update\bin\tideline.exe";
    let old = r#""C:\Old Folder\tideline.exe" --startup"#;
    assert_eq!(startup_state(current, None), StartupState::Off);
    assert_eq!(startup_state(current, Some(old)), StartupState::Stale);
    let command = startup_command(current).unwrap();
    assert_eq!(
        command,
        r#""D:\Tideline Update\bin\tideline.exe" --startup"#
    );
    assert_eq!(
        startup_state(current, Some(&command)),
        StartupState::Current
    );
    assert_eq!(
        startup_state(current, run_command(current).as_deref()),
        StartupState::Stale
    );
    assert!(startup_command(&"X".repeat(255)).is_none());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupState {
    Off,
    Current,
    Stale,
}

pub fn startup_command(path: &str) -> Option<String> {
    let command = format!("{} --startup", run_command(path)?);
    (command.encode_utf16().count() <= 260).then_some(command)
}

pub fn startup_state(path: &str, stored: Option<&str>) -> StartupState {
    match stored {
        None => StartupState::Off,
        Some(value) if startup_command(path).is_some_and(|cmd| cmd.eq_ignore_ascii_case(value)) => {
            StartupState::Current
        }
        Some(_) => StartupState::Stale,
    }
}

#[cfg(any(windows, test))]
impl DockDesign {
    pub fn shortcut_slot(self, x: i32, y: i32) -> Option<usize> {
        self.dock_slot(x, y, false).filter(|&i| i < self.icons)
    }
}

#[cfg(any(windows, test))]
pub fn shortcut_at(slot: usize, from: usize, to: usize) -> usize {
    if slot == to {
        from
    } else if (from..to).contains(&slot) {
        slot + 1
    } else if slot > to && slot <= from {
        slot - 1
    } else {
        slot
    }
}

#[cfg(any(windows, test))]
pub fn move_shortcut<T>(items: &mut [T], from: usize, to: usize) -> bool {
    if from >= items.len() || to >= items.len() || from == to {
        return false;
    }
    if from < to {
        items[from..=to].rotate_left(1);
    } else {
        items[to..=from].rotate_right(1);
    }
    true
}

#[cfg(test)]
mod dock_edit_tests {
    use super::*;

    #[test]
    fn drag_accepts_only_shortcut_slots_not_media_or_outside() {
        let g = DockDesign::new(96, 3);
        assert_eq!(g.shortcut_slot(g.media_w, 40), Some(0));
        assert_eq!(g.shortcut_slot(g.width - 1, 40), Some(2));
        assert_eq!(g.shortcut_slot(g.media_w - 1, 40), None);
        assert_eq!(g.shortcut_slot(g.media_w, -1), None);
        assert_eq!(g.shortcut_slot(g.width, 40), None);
        assert_eq!(g.shortcut_slot(g.media_w, g.dock_h), None);
        let empty = DockDesign::new(144, 0);
        assert_eq!(empty.shortcut_slot(empty.media_w, 30), None);
    }

    #[test]
    fn drag_preview_shifts_intervening_slots_both_ways() {
        let preview = |from, to| {
            (0..5)
                .map(|slot| shortcut_at(slot, from, to))
                .collect::<Vec<_>>()
        };
        assert_eq!(preview(0, 3), [1, 2, 3, 0, 4]);
        assert_eq!(preview(3, 1), [0, 3, 1, 2, 4]);
        assert_eq!(preview(2, 2), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn commit_matches_preview_for_every_valid_move_including_duplicate_paths() {
        for count in 1..=crate::MAX {
            for from in 0..count {
                for to in 0..count {
                    let mut items = (0..count).map(|i| (i / 2, i)).collect::<Vec<_>>();
                    let expected = (0..count)
                        .map(|slot| items[shortcut_at(slot, from, to)])
                        .collect::<Vec<_>>();
                    assert_eq!(move_shortcut(&mut items, from, to), from != to);
                    assert_eq!(items, expected);
                }
            }
        }
    }

    #[test]
    fn invalid_commit_keeps_existing_order() {
        let mut items = ["a", "b"];
        assert!(!move_shortcut(&mut items, 2, 0));
        assert!(!move_shortcut(&mut items, 0, 2));
        assert_eq!(items, ["a", "b"]);
    }
}

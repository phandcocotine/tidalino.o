use super::*;
use windows::{
    core::Interface,
    Media::{
        Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
        MediaPlaybackAutoRepeatMode as RepeatMode,
    },
    Win32::{Media::Audio::*, System::Com::*},
};
#[derive(Default, Clone)]
pub struct Panel {
    pub title: String,
    pub artist: String,
    pub id: String,
    pub elapsed: i64,
    pub duration: i64,
    pub playing: bool,
    pub buttons: [bool; 3],
    pub extra: [bool; 3],
    pub shuffle: bool,
    pub repeat: bool,
    pub seek: bool,
    pub volume: Option<f32>,
}
#[derive(Clone)]
pub enum Input {
    Poll,
    Key(usize),
    Extra(usize),
    Seek(f32),
    Volume(f32),
}
#[link(name = "kernel32")]
extern "system" {
    fn GetApplicationUserModelId(h: HANDLE, len: *mut u32, out: *mut u16) -> i32;
}
unsafe fn matches_pid(pid: u32, id: &str) -> bool {
    if pid == 0 || id.is_empty() {
        return false;
    }
    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if h == 0 {
        return false;
    }
    let mut text = [0u16; 1024];
    let mut n = text.len() as u32;
    let packaged = GetApplicationUserModelId(h, &mut n, text.as_mut_ptr()) == 0
        && n > 0
        && String::from_utf16_lossy(&text[..n as usize - 1]).eq_ignore_ascii_case(id);
    n = text.len() as u32;
    let file = QueryFullProcessImageNameW(h, 0, text.as_mut_ptr(), &mut n) != 0 && {
        let path = String::from_utf16_lossy(&text[..n as usize]);
        let p = Path::new(&path);
        let matched = [p.file_name(), p.file_stem()]
            .into_iter()
            .flatten()
            .any(|v| v.to_string_lossy().eq_ignore_ascii_case(id));
        matched
    };
    CloseHandle(h);
    packaged || file
}
unsafe fn audio(id: &str, set: Option<f32>) -> Option<f32> {
    let devices: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
    let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
    let mgr: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).ok()?;
    let list = mgr.GetSessionEnumerator().ok()?;
    let mut found: Option<ISimpleAudioVolume> = None;
    for i in 0..list.GetCount().ok()? {
        let s: IAudioSessionControl2 = list.GetSession(i).ok()?.cast().ok()?;
        if s.GetState().ok()? != AudioSessionStateExpired && matches_pid(s.GetProcessId().ok()?, id)
        {
            if found.is_some() {
                return None;
            }
            found = Some(s.cast().ok()?);
        }
    }
    let v = found?;
    if let Some(f) = set {
        v.SetMasterVolume(f.clamp(0., 1.), null()).ok()?
    }
    v.GetMasterVolume().ok()
}
pub fn update(target: &str, cmd: Input) -> windows::core::Result<Panel> {
    let s = Sessions::RequestAsync()?.get()?.GetCurrentSession()?;
    let id = s.SourceAppUserModelId()?.to_string();
    let p = s.GetPlaybackInfo()?;
    let c = p.Controls()?;
    let playing = p.PlaybackStatus()? == Status::Playing;
    let mut a = Panel {
        id,
        playing,
        buttons: [
            c.IsPreviousEnabled()?,
            c.IsPlayPauseToggleEnabled()?
                || if playing {
                    c.IsPauseEnabled()?
                } else {
                    c.IsPlayEnabled()?
                },
            c.IsNextEnabled()?,
        ],
        extra: [
            c.IsShuffleEnabled().unwrap_or(false),
            c.IsRepeatEnabled().unwrap_or(false),
            c.IsStopEnabled().unwrap_or(false),
        ],
        shuffle: p.IsShuffleActive().and_then(|v| v.Value()).unwrap_or(false),
        repeat: p
            .AutoRepeatMode()
            .and_then(|v| v.Value())
            .is_ok_and(|v| v != RepeatMode::None),
        ..Default::default()
    };
    let mut set = None;
    let mut start = 0;
    if let Ok(t) = s.GetTimelineProperties() {
        start = t.StartTime()?.Duration;
        let end = t.EndTime()?.Duration;
        a.duration = end.saturating_sub(start).max(0);
        let mut pos = t.Position()?.Duration;
        if playing {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as i64
                / 100
                + 116444736000000000;
            let delta = now.saturating_sub(t.LastUpdatedTime()?.UniversalTime);
            if (0..864000000000).contains(&delta) {
                let rate = p.PlaybackRate().and_then(|v| v.Value()).unwrap_or(1.0);
                pos = pos.saturating_add((delta as f64 * rate) as i64)
            }
        }
        a.elapsed = pos.saturating_sub(start).clamp(0, a.duration);
        a.seek = a.duration > 0 && c.IsPlaybackPositionEnabled()?;
    }
    if target == a.id && !target.is_empty() {
        match cmd {
            Input::Key(i) if i < 3 && a.buttons[i] => {
                let op = match i {
                    0 => s.TrySkipPreviousAsync()?,
                    2 => s.TrySkipNextAsync()?,
                    _ if c.IsPlayPauseToggleEnabled()? => s.TryTogglePlayPauseAsync()?,
                    _ if playing => s.TryPauseAsync()?,
                    _ => s.TryPlayAsync()?,
                };
                let _ = op.get();
            }
            Input::Extra(i) if i < 3 && a.extra[i] => {
                let op = match i {
                    0 => s.TryChangeShuffleActiveAsync(!a.shuffle)?,
                    1 => s.TryChangeAutoRepeatModeAsync(if a.repeat {
                        RepeatMode::None
                    } else {
                        RepeatMode::List
                    })?,
                    _ => s.TryStopAsync()?,
                };
                let _ = op.get();
            }
            Input::Seek(f) if a.seek => {
                let _ = s
                    .TryChangePlaybackPositionAsync(
                        start.saturating_add((f.clamp(0., 1.) as f64 * a.duration as f64) as i64),
                    )?
                    .get();
            }
            Input::Volume(f) => set = Some(f),
            _ => {}
        }
    }
    a.volume = unsafe { audio(&a.id, set) };
    if let Ok(props) = s.TryGetMediaPropertiesAsync()?.get() {
        a.title = props.Title()?.to_string();
        a.artist = props.Artist()?.to_string()
    }
    if a.title.is_empty() {
        a.title = "Untitled media".into()
    }
    Ok(a)
}

//! mpv launch profiles and the bounded video-start IPC handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    FastD3d11,
    Normal,
    Software,
}

pub fn initial_profile(low_gpu: bool) -> Profile {
    if low_gpu {
        Profile::FastD3d11
    } else {
        Profile::Normal
    }
}
impl Profile {
    pub fn fallback(self) -> Option<Self> {
        match self {
            Self::FastD3d11 => Some(Self::Normal),
            Self::Normal => Some(Self::Software),
            Self::Software => None,
        }
    }
    #[cfg(windows)]
    pub fn label(self) -> &'static str {
        match self {
            Self::FastD3d11 => "D3D11 fast",
            Self::Normal => "hardware auto",
            Self::Software => "software",
        }
    }
}
pub fn profile_options(profile: Profile) -> &'static [&'static str] {
    match profile {
        Profile::FastD3d11 => &[
            "--profile=fast",
            "--vo=gpu",
            "--gpu-api=d3d11",
            "--gpu-context=d3d11",
            "--hwdec=d3d11va",
            "--fbo-format=rgba8",
            "--d3d11-output-format=rgba8",
            "--hwdec-extra-frames=0",
            "--gpu-dumb-mode=yes",
            "--no-osd-bar",
        ],
        Profile::Normal => &["--hwdec=auto-safe", "--vo=gpu", "--gpu-context=d3d11"],
        Profile::Software => &["--hwdec=no", "--vo=gpu", "--gpu-context=auto"],
    }
}

/// Cheaper scaling without inserting a CPU filter or forcing GPU readback.
pub fn renderer_options(low_gpu: bool) -> &'static [&'static str] {
    if low_gpu {
        &[
            "--scale=bilinear",
            "--dscale=bilinear",
            "--cscale=bilinear",
            "--correct-downscaling=no",
            "--linear-downscaling=no",
            "--sigmoid-upscaling=no",
            "--dither-depth=no",
            "--hdr-compute-peak=no",
        ]
    } else {
        &[]
    }
}

pub fn wid_arg(handle: i64) -> String {
    format!("--wid={}", handle as u32)
}

#[cfg(windows)]
pub const READY_QUERY: &[u8] =
    b"{\"command\":[\"get_property\",\"vo-configured\"],\"request_id\":431}\n";

/// Only our expected flat boolean response can confirm a configured video output.
pub fn output_ready(line: &[u8]) -> bool {
    let Ok(line) = std::str::from_utf8(line) else {
        return false;
    };
    let Some(fields) = line
        .trim()
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
    else {
        return false;
    };
    let mut ready = false;
    let mut matching = false;
    let mut ok = false;
    for pair in fields.split(',') {
        let Some((key, value)) = pair.split_once(':') else {
            return false;
        };
        match (key.trim(), value.trim()) {
            ("\"data\"", "true") => ready = true,
            ("\"request_id\"", "431") => matching = true,
            ("\"error\"", "\"success\"") => ok = true,
            _ => return false,
        }
    }
    ready && matching && ok
}

#[test]
fn low_cost_rendering_preserves_the_decoder_choice() {
    let fast = renderer_options(true);
    assert!(fast.contains(&"--scale=bilinear"));
    assert!(fast.contains(&"--dither-depth=no"));
    assert!(!fast
        .iter()
        .any(|s| s.starts_with("--hwdec=") || s.starts_with("--vf=")));
    assert!(renderer_options(false).is_empty());
}

#[test]
fn fast_mode_is_pinned_and_retries_without_reusing_the_risky_flags() {
    use Profile::*;
    assert_eq!(initial_profile(false), Normal);
    assert_eq!(initial_profile(true), FastD3d11);
    for flag in [
        "--profile=fast",
        "--gpu-api=d3d11",
        "--gpu-context=d3d11",
        "--vo=gpu",
        "--hwdec=d3d11va",
        "--fbo-format=rgba8",
        "--d3d11-output-format=rgba8",
        "--hwdec-extra-frames=0",
        "--gpu-dumb-mode=yes",
        "--no-osd-bar",
    ] {
        assert!(profile_options(FastD3d11).contains(&flag), "missing {flag}");
        if flag != "--vo=gpu" {
            assert!(!profile_options(Software).contains(&flag));
        }
    }
    assert_eq!(FastD3d11.fallback(), Some(Normal));
    assert_eq!(Normal.fallback(), Some(Software));
    assert_eq!(Software.fallback(), None);
}

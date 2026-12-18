//! Create a separate H.264 playback copy with the bundled player's encoder.
use std::{ffi::OsString, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Economy,
    Full4k,
}
impl Preset {
    pub fn filter(self) -> &'static str {
        match self {
            Self::Economy => "--vf=lavfi=graph=[fps=fps='if(isnan(source_fps),30,min(source_fps,30))',scale=w='min(iw,1920)':h='min(ih,1080)':force_original_aspect_ratio=decrease:force_divisible_by=2,format=yuv420p]",
            Self::Full4k => "--vf=lavfi=graph=[fps=fps='if(isnan(source_fps),24,min(source_fps,24))',scale=w='min(iw,3840)':h='min(ih,2160)':force_original_aspect_ratio=decrease:force_divisible_by=2,format=yuv420p]",
        }
    }
}
pub fn encoder_args(preset: Preset, output: &Path, input: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "--no-config",
        "--access-references=no",
        "--autoload-files=no",
        "--load-scripts=no",
        "--ytdl=no",
        #[cfg(any(windows, test))]
        "--media-controls=no",
        "--no-audio",
        "--no-sub",
        "--input-terminal=no",
        "--no-terminal",
        "--hwdec=no",
        "--loop-file=no",
        "--of=mp4",
        "--ovc=libx264",
        "--ovcopts=preset=veryfast,crf=21,threads=4",
        "--ofopts=movflags=+faststart",
        preset.filter(),
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    let mut destination = OsString::from("--o=");
    destination.push(output.as_os_str());
    args.extend([destination, "--".into(), input.as_os_str().into()]);
    args
}

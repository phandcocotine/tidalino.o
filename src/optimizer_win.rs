/// Temporary file and process are owned exclusively by this request. A canceled
/// operation never changes the source or the saved wallpaper.
struct Optimization {
    child: Child,
    folder: PathBuf,
    partial: PathBuf,
    finished: PathBuf,
    published: bool,
}

impl Optimization {
    fn start(c: &Config, input: &Path, preset: optimize::Preset) -> Result<Self, &'static str> {
        if !input.is_absolute()
            || !input.is_file()
            || input.to_string_lossy().starts_with("\\\\")
            || is_gif(input)
        {
            return Err("Choose a local video file. GIFs use the built-in player.");
        }
        let exe = bundled_mpv()
            .ok_or("The verified mpv player is missing. Follow the one-time video setup in START-HERE.txt.")?;
        let parent = c.file.with_file_name("Optimized");
        fs::create_dir_all(&parent).map_err(|_| "Cannot create the Optimized folder.")?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let folder = parent.join(format!("{}-{stamp}", std::process::id()));
        fs::create_dir(&folder).map_err(|_| "Cannot reserve a folder for this copy.")?;
        let partial = folder.join("encoding.mp4");
        let finished = folder.join(match preset {
            optimize::Preset::Economy => "Wallpaper-1080p-max-30fps.mp4",
            optimize::Preset::Full4k => "Wallpaper-4K-max-24fps.mp4",
        });
        let child = Command::new(&exe)
            .args(optimize::encoder_args(preset, &partial, input))
            .creation_flags(0x08000000 | 0x00004000) // no window, below-normal priority
            .current_dir(exe.parent().unwrap())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|_| {
                let _ = fs::remove_dir(&folder);
                "Could not start the video optimizer."
            })?;
        Ok(Self {
            child,
            folder,
            partial,
            finished,
            published: false,
        })
    }

    fn poll(&mut self) -> Option<Result<String, &'static str>> {
        let status = match self.child.try_wait() {
            Ok(None) => return None,
            Ok(Some(status)) => status,
            Err(_) => return Some(Err("Could not check the video optimizer.")),
        };
        if !status.success() || !fs::metadata(&self.partial).is_ok_and(|m| m.len() > 0) {
            return Some(Err(
                "The optimized video could not be created. The original is unchanged.",
            ));
        }
        if fs::rename(&self.partial, &self.finished).is_err() {
            return Some(Err("Could not finish saving the optimized video."));
        }
        self.published = true;
        Some(Ok(self.finished.to_string_lossy().into_owned()))
    }
}
impl Drop for Optimization {
    fn drop(&mut self) {
        if !self.published {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = fs::remove_file(&self.partial);
            let _ = fs::remove_dir(&self.folder);
        }
    }
}

# Tidalino

A portable Windows app for live video and GIF wallpapers, with a glass shortcut dock and a Now Playing panel. The dock stays on the desktop by default. **Ctrl+Alt+Space** brings it forward temporarily.

## Get started

1. Download the Windows x64 ZIP from [Releases](https://github.com/phandcocotine/tidalino.o/releases), extract it, and run `bin\tidalino.exe`. The executable is unsigned.
2. Open Settings from the blue wave tray icon, or press **Ctrl+Alt+D**.
3. **Choose wallpaper** opens a local GIF right away. For video and optimization, follow the one-time [mpv setup](START-HERE.txt).
4. Right-click the dock and choose **Edit dock** to drag shortcuts into order. Click **Done editing** when finished.

For heavy video, **Optimize and use video → 1080p / up to 30 fps** makes a separate, lower-load copy without modifying the original. **Keep up to 4K / 24 fps** favors detail. Click the dock’s left tile for Windows Now Playing. Tidalino’s own wallpaper does not appear there.

**Upgrading?** Exit the previous copy first. Settings carry over from `%LOCALAPPDATA%\Tideline`. If you enabled sign-in startup, choose **Update launch at sign-in to this copy** before removing the old copy.

## Build

On Windows with stable Rust and Visual Studio C++ Build Tools:

```powershell
cargo test --locked
cargo build --locked --release
```

Tidalino targets Windows 10 1809+ and Windows 11 (x64). See [third-party notices](THIRD-PARTY.md).

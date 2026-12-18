# Third-party notices

The public Tidalino ZIP does not redistribute mpv. For video wallpaper support, users may obtain the separate mpv executable directly from the [upstream CI release asset](https://github.com/mpv-player/mpv/releases/download/git-release/mpv-v0.42.0-dev-gaf46702b0-49878820951-x86_64-w64-mingw32-full.zip). Tidalino starts it as a separate process; it does not link to mpv. The executable must match the pinned checksum below.

- Upstream ZIP SHA-256: `6eeae5a152a2a336de2abd0fe8da8e2d12774e02298b5c7e59a328f30b521a9f`.
- Extracted `mpv.exe` SHA-256: `369e85435e4ec614543ff084284cc533d936b570cf7961003aedd71e5ae0b738`.
- [Upstream build details](https://github.com/mpv-player/mpv/actions/runs/49878820951) and [mpv source commit](https://github.com/mpv-player/mpv/tree/af46702b0501c33c3affee36bd0b2ea871528b83).

`Cargo.lock` pins the Rust dependencies. See `notices/` for third-party license notices. The example GIF and H.264 clips are generated test fixtures.

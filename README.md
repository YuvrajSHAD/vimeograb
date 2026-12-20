# VimeoGrab

Saves embedded Vimeo videos for offline viewing (non-DRM only). Tauri (Rust) app + browser extension.

## For people you share it with
1. Run `VimeoGrab_x.y.z_x64-setup.exe`. Windows may show "Windows protected your PC": click More info, then Run anyway.
2. Open VimeoGrab. On first launch it downloads yt-dlp and ffmpeg (about 100 MB, once) and keeps yt-dlp updated.
3. Click "Get the browser extension" in the app, then in Chrome/Edge/Brave open chrome://extensions, turn on Developer mode, click Load unpacked and pick the folder that opened.
4. Keep the app open. On a page with a video, press play and click the VimeoGrab icon.

## Build the installer
1. `cargo install tauri-cli --version "^2" --locked`
2. `cargo tauri build`
3. Hand out only: `src-tauri/target/release/bundle/nsis/VimeoGrab_<version>_x64-setup.exe`

## App updates (optional)
1. Put the project on a public GitHub repo and set `REPO` in `src-tauri/src/main.rs` to "yourname/vimeograb".
2. For each new version: raise `version` in `src-tauri/Cargo.toml` and `tauri.conf.json`, build, then create a GitHub release tagged `v<version>` and upload the `-setup.exe` file to it.
3. Installed apps show an "Update now" banner. After an update, click the reload icon on the extension in chrome://extensions.

yt-dlp updates itself once a day without any of this.

Works for normal (non-DRM) streams only. Respect site terms and content owners' rights.

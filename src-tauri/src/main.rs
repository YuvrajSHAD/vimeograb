#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{io::Read, path::PathBuf, process::Stdio};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    sync::Notify,
};

struct Cancel(Notify);

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Req {
    url: String,
    referer: String,
    out_dir: String,
    quality: String,
    browser: String,
}

#[derive(serde::Serialize)]
struct Tools {
    ytdlp: Option<String>,
    ffmpeg: bool,
}

fn data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .or_else(|_| std::env::var("HOME").map(|h| format!("{h}/.local/share")))
        .unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("VimeoGrab")
}

fn tools_dir() -> PathBuf {
    data_dir().join("bin")
}

/// Looks in the app's own tools folder first, then <exe dir>/bin, <exe dir>, then PATH.
fn find_tool(name: &str) -> PathBuf {
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    let mut cands = vec![tools_dir().join(&exe)];
    if let Ok(p) = std::env::current_exe() {
        if let Some(dir) = p.parent() {
            cands.push(dir.join("bin").join(&exe));
            cands.push(dir.join(&exe));
        }
    }
    for c in cands {
        if c.exists() {
            return c;
        }
    }
    PathBuf::from(exe)
}

fn quiet(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // no console window
    c
}

async fn first_line(tool: &str, arg: &str) -> Option<String> {
    let mut c = Command::new(find_tool(tool));
    quiet(c.arg(arg)).stdin(Stdio::null());
    let out = c.output().await.ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).lines().next().map(str::to_string)
}

#[tauri::command]
async fn tools() -> Tools {
    Tools {
        ytdlp: first_line("yt-dlp", "--version").await,
        ffmpeg: first_line("ffmpeg", "-version").await.is_some(),
    }
}

#[tauri::command]
fn default_dir() -> String {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(|h| format!("{h}/Downloads"))
        .unwrap_or_default()
}

#[tauri::command]
fn cancel(c: State<'_, Cancel>) {
    c.0.notify_waiters();
}

#[tauri::command]
async fn download(app: AppHandle, cancel: State<'_, Cancel>, req: Req) -> Result<(), String> {
    let mut args: Vec<String> = [
        "--newline", "--no-colors", "--no-playlist", "--windows-filenames",
        "--merge-output-format", "mp4", "--retries", "10", "--fragment-retries", "10",
        "--concurrent-fragments", "4",
        "--progress-template",
        "download:PROG:%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s",
        "-o", "%(title)s [%(id)s].%(ext)s",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();

    args.extend(["-P".to_string(), req.out_dir.clone()]);
    let fmt = if req.quality == "best" {
        "bv*+ba/b".to_string()
    } else {
        let h = &req.quality;
        format!("bv*[height<={h}]+ba/b[height<={h}]")
    };
    args.extend(["-f".to_string(), fmt]);
    if !req.referer.is_empty() {
        args.extend(["--referer".to_string(), req.referer.clone()]);
    }
    if req.browser != "none" {
        args.extend(["--cookies-from-browser".to_string(), req.browser.clone()]);
    }
    let ff = find_tool("ffmpeg");
    if ff.is_absolute() && ff.exists() {
        if let Some(d) = ff.parent() {
            args.extend(["--ffmpeg-location".to_string(), d.to_string_lossy().into_owned()]);
        }
    }
    args.push(req.url.clone());

    let mut cmd = Command::new(find_tool("yt-dlp"));
    quiet(cmd.args(&args))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|e| {
        format!("Couldn't start yt-dlp ({e}). Put yt-dlp.exe in a \"bin\" folder next to this app.")
    })?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();

    let a2 = app.clone();
    let err_task = tauri::async_runtime::spawn(async move {
        let mut l = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = l.next_line().await {
            let _ = a2.emit("log", line);
        }
    });

    let mut lines = BufReader::new(stdout).lines();
    let cancelled = tokio::select! {
        _ = async {
            while let Ok(Some(line)) = lines.next_line().await {
                match line.strip_prefix("PROG:") {
                    Some(p) => { let _ = app.emit("progress", p.to_string()); }
                    None => { let _ = app.emit("log", line); }
                }
            }
        } => false,
        _ = cancel.0.notified() => true,
    };

    if cancelled {
        let _ = child.kill().await;
        err_task.abort();
        return Err("Cancelled".into());
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    let _ = err_task.await;
    if status.success() {
        Ok(())
    } else {
        Err("Download failed. Open the log below for details.".into())
    }
}

// ---------- first-run setup, updates ----------
/// Set to "yourname/vimeograb" (a public GitHub repo with releases) to turn on app self-updates.
const REPO: &str = "YuvrajSHAD/vimeograb";
const CURL: &str = if cfg!(windows) { "curl.exe" } else { "curl" };

async fn run_quiet(prog: &str, args: &[&str]) -> bool {
    let mut c = Command::new(prog);
    quiet(c.args(args)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    matches!(c.status().await, Ok(s) if s.success())
}

async fn fetch(url: &str, dest: &std::path::Path) -> bool {
    let d = dest.to_string_lossy().into_owned();
    run_quiet(CURL, &["-fsSL", "--retry", "3", "-o", d.as_str(), url]).await
}

#[tauri::command]
async fn setup_tools(app: AppHandle) -> Result<(), String> {
    let say = |m: &str| {
        let _ = app.emit("setup", m.to_string());
    };
    let dir = tools_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let exe = |n: &str| dir.join(if cfg!(windows) { format!("{n}.exe") } else { n.to_string() });

    if first_line("yt-dlp", "--version").await.is_none() {
        say("Setting up (one time only): downloading yt-dlp…");
        let ok = fetch("https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe", &exe("yt-dlp")).await;
        if !ok {
            return Err("Couldn’t download yt-dlp. Check your internet connection and reopen the app.".into());
        }
    }

    if first_line("ffmpeg", "-version").await.is_none() {
        say("Setting up (one time only): downloading ffmpeg, about 100 MB…");
        let tmp = dir.join("ffmpeg-tmp");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let zip = tmp.join("ffmpeg.zip");
        let ok = fetch("https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip", &zip).await
            || fetch("https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip", &zip).await;
        if !ok {
            return Err("Couldn’t download ffmpeg. Check your internet connection and reopen the app.".into());
        }
        say("Unpacking ffmpeg…");
        let (z, t) = (zip.to_string_lossy().into_owned(), tmp.to_string_lossy().into_owned());
        run_quiet(if cfg!(windows) { "tar.exe" } else { "tar" }, &["-xf", z.as_str(), "-C", t.as_str()]).await;
        let found = std::fs::read_dir(&tmp)
            .ok()
            .and_then(|rd| rd.flatten().map(|e| e.path().join("bin").join("ffmpeg.exe")).find(|p| p.exists()));
        match found {
            Some(p) => {
                std::fs::copy(&p, exe("ffmpeg")).map_err(|e| e.to_string())?;
            }
            None => return Err("Couldn’t unpack ffmpeg.".into()),
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    // Keep yt-dlp fresh: sites change often. Check at most once a day.
    let stamp = dir.join("updated.txt");
    let stale = std::fs::metadata(&stamp)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map_or(true, |d| d.as_secs() > 86400);
    let ytdlp = exe("yt-dlp");
    if stale && ytdlp.exists() {
        say("Checking for yt-dlp updates…");
        let p = ytdlp.to_string_lossy().into_owned();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(90), run_quiet(p.as_str(), &["-U"])).await;
        let _ = std::fs::write(&stamp, "ok");
    }
    say("");
    Ok(())
}

#[derive(serde::Serialize)]
struct Upd {
    version: String,
    url: String,
}

fn ver(s: &str) -> Vec<u32> {
    s.trim_start_matches('v').split('.').map(|x| x.parse().unwrap_or(0)).collect()
}

#[tauri::command]
async fn check_update() -> Option<Upd> {
    if REPO.is_empty() {
        return None;
    }
    let mut c = Command::new(CURL);
    quiet(c.args(["-fsSL", "-H", "User-Agent: vimeograb"]).arg(format!("https://api.github.com/repos/{REPO}/releases/latest")))
        .stdin(Stdio::null());
    let out = c.output().await.ok()?;
    if !out.status.success() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let tag = v["tag_name"].as_str()?;
    if ver(tag) <= ver(env!("CARGO_PKG_VERSION")) {
        return None;
    }
    let url = v["assets"]
        .as_array()?
        .iter()
        .filter_map(|a| a["browser_download_url"].as_str())
        .find(|u| u.ends_with("-setup.exe"))?;
    Some(Upd { version: tag.trim_start_matches('v').to_string(), url: url.to_string() })
}

#[tauri::command]
async fn apply_update(app: AppHandle, url: String) -> Result<(), String> {
    if REPO.is_empty() || !url.starts_with(&format!("https://github.com/{REPO}/")) {
        return Err("Unexpected update address.".into());
    }
    let dest = std::env::temp_dir().join("VimeoGrab-setup.exe");
    if !fetch(&url, &dest).await {
        return Err("Couldn’t download the update.".into());
    }
    std::process::Command::new(&dest).args(["/P", "/R"]).spawn().map_err(|e| e.to_string())?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn open_ext_folder(app: AppHandle) -> Result<String, String> {
    let p = app
        .path()
        .resolve("extension", tauri::path::BaseDirectory::Resource)
        .map_err(|e| e.to_string())?;
    std::process::Command::new("explorer.exe").arg(&p).spawn().map_err(|e| e.to_string())?;
    Ok(p.to_string_lossy().into_owned())
}

// ---------- local connector for the browser extension ----------
const ADDR: &str = "127.0.0.1:47653";

#[derive(serde::Deserialize)]
struct ProbeReq {
    url: String,
    #[serde(default)]
    referer: String,
}

async fn probe(p: ProbeReq) -> serde_json::Value {
    use serde_json::json;
    let mut c = Command::new(find_tool("yt-dlp"));
    quiet(c.args(["--dump-single-json", "--no-warnings", "--no-playlist"]));
    if !p.referer.is_empty() {
        c.args(["--referer", p.referer.as_str()]);
    }
    c.arg(&p.url).stdin(Stdio::null()).kill_on_drop(true);
    let out = match tokio::time::timeout(std::time::Duration::from_secs(45), c.output()).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return json!({"ok": false, "error": format!("yt-dlp not found: {e}")}),
        Err(_) => return json!({"ok": false, "error": "Timed out"}),
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let drm = err.to_lowercase().contains("drm");
        let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").replace("ERROR: ", "");
        return json!({"ok": false, "drm": drm, "error": last});
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let vids: Vec<&serde_json::Value> = v["formats"]
        .as_array()
        .map(|a| a.iter().filter(|f| f["vcodec"] != "none").collect())
        .unwrap_or_default();
    let drm = !vids.is_empty() && vids.iter().all(|f| f["has_drm"] == true);
    let height = vids.iter().filter_map(|f| f["height"].as_u64()).max();
    json!({"ok": true, "drm": drm, "title": v["title"], "height": height})
}

fn hdr(rq: &tiny_http::Request, name: &str) -> Option<String> {
    rq.headers().iter().find(|h| h.field.to_string().eq_ignore_ascii_case(name)).map(|h| h.value.as_str().to_string())
}

fn reply(rq: tiny_http::Request, code: u16, body: String, origin: Option<String>) {
    let mut r = tiny_http::Response::from_string(body)
        .with_status_code(code)
        .with_header(tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap());
    if let Some(o) = origin {
        for (k, v) in [
            ("Access-Control-Allow-Origin", o.as_str()),
            ("Access-Control-Allow-Headers", "Content-Type"),
            ("Access-Control-Allow-Methods", "GET, POST, OPTIONS"),
        ] {
            r = r.with_header(tiny_http::Header::from_bytes(k, v).unwrap());
        }
    }
    let _ = rq.respond(r);
}

fn handle(app: AppHandle, mut rq: tiny_http::Request) {
    let origin = hdr(&rq, "Origin");
    let host_ok = matches!(hdr(&rq, "Host").as_deref(), Some("127.0.0.1:47653") | Some("localhost:47653"));
    // Only browser extensions may talk to us: web pages always send an http(s) Origin.
    let from_ext = origin
        .as_deref()
        .map_or(false, |o| o.starts_with("chrome-extension://") || o.starts_with("moz-extension://"));
    // A plain GET /ping may arrive without an Origin header; it reveals nothing, so allow it.
    let is_ping = origin.is_none() && rq.url() == "/ping";
    if !host_ok || !(from_ext || is_ping) {
        return reply(rq, 403, r#"{"ok":false}"#.into(), None);
    }
    if *rq.method() == tiny_http::Method::Options {
        return reply(rq, 204, String::new(), origin);
    }
    let path = rq.url().to_string();
    let mut body = String::new();
    let _ = rq.as_reader().take(65536).read_to_string(&mut body);
    let res = match path.as_str() {
        "/ping" => r#"{"ok":true}"#.to_string(),
        "/probe" => match serde_json::from_str::<ProbeReq>(&body) {
            Ok(p) => tauri::async_runtime::block_on(probe(p)).to_string(),
            Err(_) => r#"{"ok":false,"error":"bad request"}"#.to_string(),
        },
        "/download" => {
            let _ = app.emit("ext-job", body);
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
            r#"{"ok":true}"#.to_string()
        }
        _ => r#"{"ok":false}"#.to_string(),
    };
    reply(rq, 200, res, origin);
}

fn serve(app: AppHandle) {
    let Ok(server) = tiny_http::Server::http(ADDR) else { return };
    for rq in server.incoming_requests() {
        let a = app.clone();
        std::thread::spawn(move || handle(a, rq));
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Cancel(Notify::new()))
        .setup(|app| {
            let h = app.handle().clone();
            std::thread::spawn(move || serve(h));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![download, cancel, tools, default_dir, setup_tools, check_update, apply_update, open_ext_folder])
        .run(tauri::generate_context!())
        .expect("error while running VimeoGrab");
}

//! Finding, downloading and starting the Chromium build that matches a webOS
//! TV version. Builds come from the public Chromium snapshot bucket.

use crate::profiles::WebosVersion;
use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use serde::Serialize;
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};

const BUCKET_API: &str = "https://www.googleapis.com/storage/v1/b/chromium-browser-snapshots/o";
const BUCKET_DL: &str = "https://storage.googleapis.com/chromium-browser-snapshots/";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub version_id: String,
    pub chromium: Option<u32>,
    /// Whether this host can run the engine at all.
    pub supported: bool,
    pub reason: Option<String>,
    /// Snapshot folder used on this host, e.g. "Linux_x64".
    pub platform: Option<String>,
    /// Executable ready to launch (downloaded or chosen by the user).
    pub executable: Option<String>,
    pub custom: bool,
    pub warnings: Vec<String>,
}

/// Picks the snapshot folder for this host and Chromium major.
pub fn platform_for(major: u32) -> std::result::Result<(String, Vec<String>), String> {
    let mut warnings = Vec::new();
    let folder = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", _) => {
            if major >= 52 {
                "Win_x64"
            } else {
                "Win"
            }
        }
        ("macos", arch) => {
            if major < 39 {
                return Err("Chromium 38 was only built as a 32-bit Mac app, which current macOS cannot run. Use Windows or Linux for webOS 3.x, or set your own browser path.".into());
            }
            if arch == "aarch64" && major >= 92 {
                "Mac_Arm"
            } else {
                if arch == "aarch64" {
                    warnings.push("Runs the Intel build through Rosetta 2; old builds may be unstable on Apple Silicon.".into());
                }
                "Mac"
            }
        }
        ("linux", "x86_64") => {
            if major < 60 {
                warnings.push("Old Linux builds may need extra system libraries (for example libgconf-2-4).".into());
            }
            "Linux_x64"
        }
        (os, arch) => return Err(format!("No Chromium snapshot builds exist for {os}/{arch}. Set your own browser path.")),
    };
    Ok((folder.to_string(), warnings))
}

pub fn cache_dir(data_dir: &Path, folder: &str, major: u32) -> PathBuf {
    data_dir.join("engines").join(format!("{folder}-chromium-{major}"))
}

/// Finds the browser executable inside an unpacked snapshot.
pub fn find_executable(dir: &Path) -> Option<PathBuf> {
    let candidates = [
        "chrome-linux/chrome",
        "chrome-linux64/chrome",
        "chrome-win/chrome.exe",
        "chrome-win32/chrome.exe",
        "chrome-mac/Chromium.app/Contents/MacOS/Chromium",
    ];
    // Join one component at a time: a path with a forward slash in it makes
    // Windows look for chrome.exe's side-by-side manifest in the wrong folder
    // (error 14001, "side-by-side configuration is incorrect").
    candidates
        .iter()
        .map(|c| c.split('/').fold(dir.to_path_buf(), |p, part| p.join(part)))
        .find(|p| p.exists())
}

pub fn status(data_dir: &Path, v: &WebosVersion, custom: Option<&String>) -> EngineStatus {
    let mut st = EngineStatus {
        version_id: v.id.to_string(),
        chromium: v.chromium,
        supported: false,
        reason: None,
        platform: None,
        executable: None,
        custom: false,
        warnings: vec![],
    };
    let Some(major) = v.chromium else {
        st.reason = Some(format!("{} uses {}, which has no desktop build. Use the compatibility scan for this version.", v.label, v.engine));
        return st;
    };
    if let Some(path) = custom.filter(|p| Path::new(p).exists()) {
        st.supported = true;
        st.custom = true;
        st.executable = Some(path.clone());
        return st;
    }
    match platform_for(major) {
        Ok((folder, warnings)) => {
            st.supported = true;
            st.warnings = warnings;
            st.executable = find_executable(&cache_dir(data_dir, &folder, major)).map(|p| p.display().to_string());
            st.platform = Some(folder);
        }
        Err(reason) => st.reason = Some(reason),
    }
    st
}

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent("webos-lab").build()?)
}

/// Main-branch position of a Chromium milestone. Asks chromiumdash first and
/// falls back to the table in `profiles`.
pub async fn branch_position(v: &WebosVersion) -> (u64, bool) {
    let major = v.chromium.unwrap_or(0);
    let url = "https://chromiumdash.appspot.com/fetch_milestones?only_branched=true";
    if let Ok(c) = client() {
        if let Ok(resp) = c.get(url).send().await {
            if let Ok(list) = resp.json::<Vec<Value>>().await {
                for m in list {
                    if m.get("milestone").and_then(|x| x.as_u64()) == Some(major as u64) {
                        if let Some(pos) = m.get("chromium_main_branch_position").and_then(|x| x.as_u64()) {
                            return (pos, true);
                        }
                    }
                }
            }
        }
    }
    (v.fallback_position, false)
}

/// Finds the first snapshot at or after `position` that contains a browser zip.
pub async fn find_snapshot(folder: &str, position: u64) -> Result<(u64, String, u64)> {
    let c = client()?;
    let mut offset = format!("{folder}/{position}");
    for _page in 0..10 {
        let url = format!("{BUCKET_API}?delimiter=/&prefix={folder}/&startOffset={offset}&maxResults=40&fields=prefixes,nextPageToken");
        let listing: Value = c.get(&url).send().await?.error_for_status()?.json().await?;
        let prefixes: Vec<String> = listing
            .get("prefixes")
            .and_then(|p| p.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        if prefixes.is_empty() {
            break;
        }
        // Lexicographic listing mixes different digit counts, so filter numerically.
        let mut numbers: Vec<u64> = prefixes
            .iter()
            .filter_map(|p| p.trim_end_matches('/').rsplit('/').next()?.parse().ok())
            .filter(|n| *n >= position && *n < position + 20_000)
            .collect();
        numbers.sort_unstable();
        for n in &numbers {
            let files_url = format!("{BUCKET_API}?prefix={folder}/{n}/&fields=items(name,size)");
            let files: Value = c.get(&files_url).send().await?.error_for_status()?.json().await?;
            if let Some(items) = files.get("items").and_then(|i| i.as_array()) {
                for it in items {
                    let name = it.get("name").and_then(|x| x.as_str()).unwrap_or("");
                    let file = name.rsplit('/').next().unwrap_or("");
                    if matches!(file, "chrome-linux.zip" | "chrome-win.zip" | "chrome-win32.zip" | "chrome-mac.zip") {
                        let size = it.get("size").and_then(|x| x.as_str()).and_then(|s| s.parse().ok()).unwrap_or(0);
                        return Ok((*n, name.to_string(), size));
                    }
                }
            }
        }
        match prefixes.last() {
            Some(last) => offset = format!("{}~", last.trim_end_matches('/')),
            None => break,
        }
    }
    bail!("no Chromium build found in {folder} near position {position}")
}

/// Downloads and unpacks a snapshot. `progress` gets (downloaded, total).
pub async fn download(
    data_dir: &Path,
    folder: &str,
    major: u32,
    object: &str,
    total: u64,
    mut progress: impl FnMut(u64, u64),
) -> Result<PathBuf> {
    let dest = cache_dir(data_dir, folder, major);
    let tmp_zip = data_dir.join("engines").join(format!("{folder}-chromium-{major}.zip.part"));
    std::fs::create_dir_all(tmp_zip.parent().unwrap())?;
    let url = format!("{BUCKET_DL}{object}");
    let resp = client()?.get(&url).send().await?.error_for_status()?;
    let total = resp.content_length().unwrap_or(total);
    let mut file = std::fs::File::create(&tmp_zip)?;
    let mut done = 0u64;
    let mut stream = resp.bytes_stream();
    let mut last_report = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        file.write_all(&chunk)?;
        done += chunk.len() as u64;
        if done - last_report > 1_000_000 || done == total {
            progress(done, total);
            last_report = done;
        }
    }
    file.flush()?;
    drop(file);

    let dest2 = dest.clone();
    let zip_path = tmp_zip.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        if dest2.exists() {
            std::fs::remove_dir_all(&dest2).ok();
        }
        std::fs::create_dir_all(&dest2)?;
        let f = std::fs::File::open(&zip_path)?;
        let mut archive = zip::ZipArchive::new(f).context("downloaded file is not a zip")?;
        archive.extract(&dest2).context("unpacking Chromium")?;
        Ok(())
    })
    .await??;
    std::fs::remove_file(&tmp_zip).ok();

    let exe = find_executable(&dest).ok_or_else(|| anyhow!("no browser executable found after unpacking"))?;
    #[cfg(unix)]
    make_executables(&dest)?;
    Ok(exe)
}

/// zip extraction may drop the executable bit; restore it on helper binaries.
#[cfg(unix)]
fn make_executables(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)?.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let in_macos = p.components().any(|c| c.as_os_str() == "MacOS");
            let looks_exec = in_macos
                || matches!(name.as_str(), "chrome" | "chrome_crashpad_handler" | "chrome-sandbox" | "nacl_helper" | "nacl_helper_bootstrap" | "xdg-mime" | "xdg-settings")
                || name.ends_with(".so")
                || name.contains(".so.")
                || name.ends_with(".dylib")
                || name.contains("Helper");
            if looks_exec {
                let mut perm = std::fs::metadata(&p)?.permissions();
                perm.set_mode(perm.mode() | 0o755);
                std::fs::set_permissions(&p, perm)?;
            }
        }
    }
    Ok(())
}

pub struct LaunchSpec<'a> {
    pub executable: &'a Path,
    pub user_data_dir: &'a Path,
    pub url: &'a str,
    pub user_agent: &'a str,
    pub debug_port: u16,
    pub scale: f64,
}

pub fn command(spec: &LaunchSpec) -> tokio::process::Command {
    // --window-size is in device-independent pixels, so the page always gets
    // the TV's 1920x1080 CSS viewport and the scale factor shrinks the window.
    let (w, h) = (1920u32, 1080u32);
    let mut cmd = tokio::process::Command::new(spec.executable);
    if let Some(dir) = spec.executable.parent() {
        cmd.current_dir(dir);
    }
    cmd.arg(format!("--user-data-dir={}", spec.user_data_dir.display()))
        .arg(format!("--remote-debugging-port={}", spec.debug_port))
        .arg(format!("--user-agent={}", spec.user_agent))
        .arg(format!("--window-size={w},{h}"))
        .arg(format!("--force-device-scale-factor={}", spec.scale))
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-background-networking")
        .arg("--disable-component-update")
        .arg("--no-default-browser-check")
        .arg("--disable-default-apps")
        .arg("--disable-extensions")
        .arg("--disable-sync")
        .arg("--disable-translate")
        .arg("--disable-background-networking")
        .arg("--disable-component-update")
        .arg("--autoplay-policy=no-user-gesture-required")
        .arg("--remote-allow-origins=*")
        .arg("--enable-logging=stderr")
        .arg("--v=0")
        .arg(format!("--app={}", spec.url));
    #[cfg(target_os = "linux")]
    cmd.arg("--no-sandbox");
    cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
    cmd
}

#[cfg(test)]
mod tests {
    /// Downloads the engines named in WEBOS_LAB_ENGINE_SMOKE (webOS version
    /// ids, comma separated) and checks that each one starts and renders a
    /// page. Run in CI on every OS: `cargo test -- --ignored engine_smoke`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn engine_smoke() {
        let ids = std::env::var("WEBOS_LAB_ENGINE_SMOKE").unwrap_or_else(|_| "5".into());
        let data_dir = std::env::temp_dir().join("webos-lab-engine-smoke");
        let mut failed = Vec::new();
        for id in ids.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            match smoke_one(&data_dir, id).await {
                Ok(msg) => eprintln!("PASS webOS {id}: {msg}"),
                Err(msg) => {
                    eprintln!("FAIL webOS {id}: {msg}");
                    failed.push(id.to_string());
                }
            }
        }
        assert!(failed.is_empty(), "engines that did not start: {}", failed.join(", "));
    }

    async fn smoke_one(data_dir: &std::path::Path, id: &str) -> Result<String, String> {
        let v = crate::profiles::version(id).ok_or("unknown version")?;
        let major = v.chromium.ok_or("no Chromium engine")?;
        let (folder, _) = match super::platform_for(major) {
            Ok(x) => x,
            Err(reason) => return Ok(format!("skipped on this OS: {reason}")),
        };
        let (position, _) = super::branch_position(v).await;
        let (_, object, size) = super::find_snapshot(&folder, position).await.map_err(|e| e.to_string())?;
        let exe = super::download(data_dir, &folder, major, &object, size, |_, _| {}).await.map_err(|e| e.to_string())?;
        if cfg!(windows) && exe.to_string_lossy().contains('/') {
            return Err(format!("path with a forward slash: {}", exe.display()));
        }
        let profile = data_dir.join(format!("profile-{id}"));
        if major < 60 {
            // No headless mode before Chromium 59: start a window and check
            // that it is still running a few seconds later.
            let mut child = tokio::process::Command::new(&exe)
                .current_dir(exe.parent().unwrap())
                .args(["--no-sandbox", "--no-first-run", "--disable-gpu"])
                .arg(format!("--user-data-dir={}", profile.display()))
                .arg("--app=data:text/html,ok")
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| format!("could not start {}: {e}", exe.display()))?;
            tokio::time::sleep(std::time::Duration::from_secs(8)).await;
            return match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => Err(format!("Chromium {major} exited right away: {status}")),
                None => {
                    let _ = child.kill().await;
                    Ok(format!("Chromium {major} started"))
                }
            };
        }
        let out = tokio::process::Command::new(&exe)
            .current_dir(exe.parent().unwrap())
            .args(["--headless", "--disable-gpu", "--no-sandbox", "--no-first-run"])
            .arg(format!("--user-data-dir={}", profile.display()))
            .args(["--dump-dom", "data:text/html,<p id=x>webos-lab-ok</p>"])
            .output()
            .await
            .map_err(|e| format!("could not start {}: {e}", exe.display()))?;
        if String::from_utf8_lossy(&out.stdout).contains("webos-lab-ok") {
            Ok(format!("Chromium {major} rendered a page"))
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            Err(format!("Chromium {major} did not render: {} {}", out.status, err.chars().take(300).collect::<String>()))
        }
    }

    #[test]
    fn executable_path_uses_native_separators() {
        let dir = std::env::temp_dir().join(format!("wl-exe-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("chrome-win")).unwrap();
        std::fs::write(dir.join("chrome-win").join("chrome.exe"), b"").unwrap();
        let found = super::find_executable(&dir).unwrap();
        assert_eq!(found, dir.join("chrome-win").join("chrome.exe"));
        if cfg!(windows) {
            assert!(!found.to_string_lossy().contains('/'));
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    use super::*;

    #[test]
    fn webkit_versions_are_not_launchable() {
        let st = status(Path::new("/nonexistent"), crate::profiles::version("1").unwrap(), None);
        assert!(!st.supported);
        assert!(st.reason.is_some());
    }

    #[test]
    fn windows_uses_32bit_for_old_majors() {
        if std::env::consts::OS == "windows" {
            assert_eq!(platform_for(38).unwrap().0, "Win");
            assert_eq!(platform_for(87).unwrap().0, "Win_x64");
        }
    }
}

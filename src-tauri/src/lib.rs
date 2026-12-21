//! webOS Lab: a desktop test bench for LG webOS TV apps.

mod chromium;
mod elf;
mod ipk;
mod luna;
mod profiles;
mod server;
mod services;
mod state;

use serde::Serialize;
use serde_json::{json, Value};
use state::{Lab, Session};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Emitter, Manager, State};
use tokio::io::{AsyncBufReadExt, BufReader};

type Res<T> = Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    format!("{err:#}")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    versions: &'static [profiles::WebosVersion],
    device_profiles: &'static [profiles::DeviceProfileInfo],
    os: &'static str,
    arch: &'static str,
    data_dir: String,
    server_port: u16,
    app_version: String,
}

#[tauri::command]
fn get_meta(lab: State<'_, Arc<Lab>>) -> Meta {
    Meta {
        versions: profiles::VERSIONS,
        device_profiles: profiles::DEVICE_PROFILES,
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        data_dir: lab.data_dir.display().to_string(),
        server_port: *lab.server_port.lock().unwrap(),
        app_version: lab.app.package_info().version.to_string(),
    }
}

/// Opens an .ipk file or an unpacked app folder.
#[tauri::command]
async fn open_package(lab: State<'_, Arc<Lab>>, path: String) -> Res<ipk::PackageInfo> {
    open_package_inner(lab.inner().clone(), path).await
}

#[tauri::command]
fn current_package(lab: State<'_, Arc<Lab>>) -> Option<ipk::PackageInfo> {
    lab.package.lock().unwrap().clone()
}

async fn open_package_inner(lab: Arc<Lab>, path: String) -> Res<ipk::PackageInfo> {
    let p = PathBuf::from(&path);
    let data_dir = lab.data_dir.clone();
    let info = tokio::task::spawn_blocking(move || -> anyhow::Result<ipk::PackageInfo> {
        if p.is_dir() {
            ipk::open_folder(&p)
        } else {
            let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "package".into());
            let safe: String = stem
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
                .collect();
            ipk::unpack_ipk(&p, &data_dir.join("packages").join(safe))
        }
    })
    .await
    .map_err(e)?
    .map_err(e)?;

    lab.log("info", "system", format!("opened {} ({} app(s), {} file(s))", info.source, info.apps.len(), info.file_count), None);
    for app in &info.apps {
        for item in &app.lint {
            let scope = item.from_version.as_ref().map(|v| format!(" [webOS {v}+]")).unwrap_or_default();
            lab.log(&item.level, "lint", format!("{}: {}{}", app.id, item.message, scope), None);
        }
    }
    *lab.package.lock().unwrap() = Some(info.clone());
    let _ = lab.app.emit("lab://package", &info);
    Ok(info)
}

#[tauri::command]
fn engine_status(lab: State<'_, Arc<Lab>>, version_id: String) -> Res<chromium::EngineStatus> {
    let v = profiles::version(&version_id).ok_or("unknown webOS version")?;
    let custom = v.chromium.and_then(|m| lab.settings.lock().unwrap().engine_paths.get(&m.to_string()).cloned());
    Ok(chromium::status(&lab.data_dir, v, custom.as_ref()))
}

#[tauri::command]
async fn download_engine(lab: State<'_, Arc<Lab>>, version_id: String) -> Res<String> {
    download_engine_inner(lab.inner().clone(), version_id).await
}

async fn download_engine_inner(lab: Arc<Lab>, version_id: String) -> Res<String> {
    let v = profiles::version(&version_id).ok_or("unknown webOS version")?;
    let major = v.chromium.ok_or("this version has no Chromium engine")?;
    let (folder, _) = chromium::platform_for(major)?;
    let emit = |stage: &str, done: u64, total: u64, detail: &str| {
        let _ = lab.app.emit("lab://engine-progress", json!({ "versionId": version_id, "stage": stage, "done": done, "total": total, "detail": detail }));
    };
    emit("resolve", 0, 0, "looking up the Chromium build");
    let (position, exact) = chromium::branch_position(v).await;
    let (found, object, size) = chromium::find_snapshot(&folder, position).await.map_err(e)?;
    lab.log(
        "info",
        "engine",
        format!(
            "Chromium {major}: branch position {position}{}, using snapshot {folder}/{found}",
            if exact { "" } else { " (approximate, chromiumdash unreachable)" }
        ),
        None,
    );
    emit("download", 0, size, &object);
    let lab2 = lab.clone();
    let vid = version_id.clone();
    let exe = chromium::download(&lab.data_dir, &folder, major, &object, size, move |done, total| {
        let _ = lab2.app.emit("lab://engine-progress", json!({ "versionId": vid, "stage": "download", "done": done, "total": total, "detail": "" }));
    })
    .await
    .map_err(e)?;
    emit("done", size, size, &exe.display().to_string());
    lab.log("info", "engine", format!("Chromium {major} ready at {}", exe.display()), None);
    Ok(exe.display().to_string())
}

#[tauri::command]
fn set_engine_path(lab: State<'_, Arc<Lab>>, major: u32, path: Option<String>) -> Res<()> {
    {
        let mut s = lab.settings.lock().unwrap();
        match path.filter(|p| !p.trim().is_empty()) {
            Some(p) => {
                if !std::path::Path::new(&p).exists() {
                    return Err(format!("{p} does not exist"));
                }
                s.engine_paths.insert(major.to_string(), p);
            }
            None => {
                s.engine_paths.remove(&major.to_string());
            }
        }
    }
    lab.save_settings();
    Ok(())
}

#[tauri::command]
fn get_settings(lab: State<'_, Arc<Lab>>) -> state::Settings {
    lab.settings.lock().unwrap().clone()
}

#[tauri::command]
fn set_scale(lab: State<'_, Arc<Lab>>, scale: f64) {
    lab.settings.lock().unwrap().scale = scale.clamp(0.25, 1.0);
    lab.save_settings();
}

fn free_port() -> Res<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0").map_err(e)?;
    Ok(l.local_addr().map_err(e)?.port())
}

async fn stop_child(lab: &Lab) {
    let mut guard = lab.child.lock().await;
    if let Some(mut child) = guard.take() {
        let _ = child.kill().await;
    }
}

#[tauri::command]
async fn launch(
    lab: State<'_, Arc<Lab>>,
    app_id: String,
    version_id: String,
    profile: String,
    launch_params: Option<Value>,
) -> Res<Value> {
    launch_inner(lab.inner().clone(), app_id, version_id, profile, launch_params).await
}

async fn launch_inner(lab: Arc<Lab>, app_id: String, version_id: String, profile: String, launch_params: Option<Value>) -> Res<Value> {
    let v = profiles::version(&version_id).ok_or("unknown webOS version")?;
    let profile = profiles::DeviceProfile::parse(&profile).ok_or("unknown device profile")?;
    let app = {
        let pkg = lab.package.lock().unwrap();
        let pkg = pkg.as_ref().ok_or("open an .ipk or app folder first")?;
        pkg.apps.iter().find(|a| a.id == app_id).cloned().ok_or("app not found in the package")?
    };
    if app.app_type != "web" {
        return Err(format!("\"{}\" is a {} app. Only web apps can run on a PC; see the binary report for native apps.", app.id, app.app_type));
    }
    if app.main.is_empty() {
        return Err("appinfo.json has no main entry".into());
    }
    let custom = v.chromium.and_then(|m| lab.settings.lock().unwrap().engine_paths.get(&m.to_string()).cloned());
    let status = chromium::status(&lab.data_dir, v, custom.as_ref());
    if !status.supported {
        return Err(status.reason.unwrap_or_else(|| "this engine cannot run here".into()));
    }
    let exe = PathBuf::from(status.executable.ok_or("the engine for this version is not downloaded yet")?);

    stop_child(&lab).await;
    lab.subscriptions.lock().unwrap().clear();
    lab.events.lock().unwrap().clear();
    *lab.tv.lock().unwrap() = luna::TvState::default();

    let debug_port = free_port()?;
    let user_data_dir = lab.data_dir.join("profiles").join(format!("webos-{}", v.id));
    std::fs::create_dir_all(&user_data_dir).map_err(e)?;
    let token = format!("{:x}{:x}", state::now_ms(), lab.next_seq());
    let session = Session {
        token,
        app_id: app.id.clone(),
        app_dir: PathBuf::from(&app.dir),
        main: app.main.clone(),
        appinfo: app.appinfo.clone(),
        version_id: v.id.to_string(),
        profile,
        launch_params: launch_params.unwrap_or(json!({})),
        debug_port,
        engine_path: exe.clone(),
        user_data_dir: user_data_dir.clone(),
    };
    let token_for_services = session.token.clone();
    *lab.session.lock().unwrap() = Some(session);
    let services = lab.package.lock().unwrap().as_ref().map(|p| p.services.clone()).unwrap_or_default();
    let lab_port = *lab.server_port.lock().unwrap();
    services::start(lab.clone(), services, token_for_services, lab_port).await;

    let port = *lab.server_port.lock().unwrap();
    let main = app.main.trim_start_matches("./").replace(' ', "%20");
    let url = format!("http://127.0.0.1:{port}{}/{main}", server::tv_app_dir(&app.id, profile).replace(' ', "%20"));
    let scale = lab.settings.lock().unwrap().scale;
    let ua = v.user_agent();
    let mut cmd = chromium::command(&chromium::LaunchSpec {
        executable: &exe,
        user_data_dir: &user_data_dir,
        url: &url,
        user_agent: &ua,
        debug_port,
        scale,
    });
    close_leftover_engine(&lab, &user_data_dir);
    let started = std::time::Instant::now();
    let mut child = cmd.spawn().map_err(|err| format!("could not start {}: {err}", exe.display()))?;

    for stream in [child.stderr.take().map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>), child.stdout.take().map(|s| Box::new(s) as _)]
        .into_iter()
        .flatten()
    {
        let lab2 = lab.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stream).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                // Console messages already arrive through the bridge.
                if line.contains(":CONSOLE(") || line.trim().is_empty() {
                    continue;
                }
                let missing_lib = line.contains("error while loading shared libraries");
                let level = if line.contains(":FATAL:") || missing_lib { "error" } else { "debug" };
                lab2.log(level, "engine", line, None);
                if missing_lib {
                    lab2.log(
                        "error",
                        "system",
                        "The engine needs a library this system does not have. Old engines (webOS 3 and 4) usually don't run on current Linux; use Windows, or point this version at another browser in the Engines tab.",
                        None,
                    );
                }
            }
        });
    }
    *lab.child.lock().await = Some(child);

    // Watch for the browser window being closed.
    let lab3 = lab.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
            let mut guard = lab3.child.lock().await;
            let Some(child) = guard.as_mut() else { break };
            if let Ok(Some(status)) = child.try_wait() {
                guard.take();
                drop(guard);
                if status.success() && started.elapsed() < std::time::Duration::from_secs(4) {
                    lab3.log(
                        "warn",
                        "system",
                        "The engine exited right away. Another window of this Chromium version may still be open from an earlier run; close it and launch again.",
                        None,
                    );
                } else if !status.success() && started.elapsed() < std::time::Duration::from_secs(15) {
                    lab3.log(
                        "error",
                        "system",
                        format!("The engine stopped right after starting ({status}). Old engines (webOS 3 and 4) often crash on current Linux; Windows runs them."),
                        None,
                    );
                } else {
                    lab3.log("info", "system", format!("TV window closed ({status})"), None);
                }
                let _ = lab3.app.emit("lab://stopped", json!({}));
                break;
            }
        }
    });

    lab.log(
        "info",
        "system",
        format!("launched {} on {} ({}) as {} profile", app.id, v.label, v.engine, profile.key()),
        Some(json!({ "url": url, "engine": exe.display().to_string(), "userAgent": ua, "debugPort": debug_port })),
    );
    let _ = lab.app.emit("lab://launched", json!({ "appId": app.id, "versionId": v.id, "profile": profile.key() }));
    Ok(json!({ "url": url, "debugPort": debug_port }))
}

/// Chromium hands a launch over to an already running browser that uses the
/// same profile folder. If webOS Lab was killed, that browser can be left
/// behind; on Linux and macOS it is found through Chromium's SingletonLock.
fn close_leftover_engine(lab: &Lab, user_data_dir: &std::path::Path) {
    #[cfg(unix)]
    {
        let Ok(target) = std::fs::read_link(user_data_dir.join("SingletonLock")) else { return };
        let target = target.to_string_lossy().to_string();
        let Some(pid) = target.rsplit('-').next().and_then(|p| p.parse::<i32>().ok()) else { return };
        let marker = user_data_dir.display().to_string();
        let ours = std::process::Command::new("ps")
            .args(["-o", "command=", "-p", &pid.to_string()])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains(&marker))
            .unwrap_or(false);
        if ours {
            let _ = std::process::Command::new("kill").arg(pid.to_string()).status();
            std::thread::sleep(std::time::Duration::from_millis(600));
            lab.log("info", "system", format!("closed an engine window left over from an earlier run (pid {pid})"), None);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (lab, user_data_dir);
    }
}

#[tauri::command]
async fn stop(lab: State<'_, Arc<Lab>>) -> Res<()> {
    stop_child(&lab).await;
    services::stop(&lab).await;
    lab.log("info", "system", "stopped", None);
    Ok(())
}

#[tauri::command]
fn reload(lab: State<'_, Arc<Lab>>) {
    lab.push_event(json!({ "type": "reload" }));
}

#[tauri::command]
fn send_key(lab: State<'_, Arc<Lab>>, key_code: u32) {
    lab.push_event(json!({ "type": "key", "keyCode": key_code }));
}

#[tauri::command]
fn relaunch(lab: State<'_, Arc<Lab>>, params: Option<Value>) {
    lab.push_event(json!({ "type": "relaunch", "params": params.unwrap_or(json!({})) }));
}

#[tauri::command]
async fn open_devtools(lab: State<'_, Arc<Lab>>) -> Res<()> {
    let s = lab.session.lock().unwrap().clone().ok_or("nothing is running")?;
    // Opening a URL with the same profile adds a window to the running browser,
    // so the inspector comes from the same (old) Chromium version.
    tokio::process::Command::new(&s.engine_path)
        .arg(format!("--user-data-dir={}", s.user_data_dir.display()))
        .arg(format!("http://127.0.0.1:{}/", s.debug_port))
        .spawn()
        .map_err(e)?;
    Ok(())
}

#[tauri::command]
fn get_rules(lab: State<'_, Arc<Lab>>) -> luna::Rules {
    lab.rules.lock().unwrap().clone()
}

#[tauri::command]
fn save_rules(lab: State<'_, Arc<Lab>>, rules: luna::Rules) -> Res<()> {
    luna::save_rules(&lab.data_dir, &rules).map_err(e)?;
    *lab.rules.lock().unwrap() = rules;
    lab.log("info", "system", "permission rules saved", None);
    Ok(())
}

#[tauri::command]
fn reset_rules(lab: State<'_, Arc<Lab>>) -> Res<luna::Rules> {
    let rules = luna::default_rules();
    luna::save_rules(&lab.data_dir, &rules).map_err(e)?;
    *lab.rules.lock().unwrap() = rules.clone();
    Ok(rules)
}

#[tauri::command]
fn get_mocks(lab: State<'_, Arc<Lab>>) -> luna::Mocks {
    lab.mocks.lock().unwrap().clone()
}

#[tauri::command]
fn save_mocks(lab: State<'_, Arc<Lab>>, mocks: luna::Mocks) -> Res<()> {
    luna::save_mocks(&lab.data_dir, &mocks).map_err(e)?;
    *lab.mocks.lock().unwrap() = mocks;
    lab.log("info", "system", "mock responses saved", None);
    Ok(())
}

#[derive(Serialize)]
struct Script {
    path: String,
    content: String,
}

#[tauri::command]
async fn get_scripts(lab: State<'_, Arc<Lab>>, app_id: String) -> Res<Vec<Script>> {
    let dir = {
        let pkg = lab.package.lock().unwrap();
        let pkg = pkg.as_ref().ok_or("open a package first")?;
        PathBuf::from(&pkg.apps.iter().find(|a| a.id == app_id).ok_or("app not found")?.dir)
    };
    let files = tokio::task::spawn_blocking(move || ipk::collect_scripts(&dir, 40 * 1024 * 1024)).await.map_err(e)?;
    Ok(files.into_iter().map(|(path, content)| Script { path, content }).collect())
}

#[tauri::command]
fn write_text_file(path: String, contents: String) -> Res<()> {
    std::fs::write(path, contents).map_err(e)
}

#[tauri::command]
fn clear_engine_cache(lab: State<'_, Arc<Lab>>) -> Res<()> {
    let dir = lab.data_dir.join("engines");
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(e)?;
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("webos-lab"));
            std::fs::create_dir_all(&data_dir).ok();
            let lab = Arc::new(Lab::new(app.handle().clone(), data_dir));
            let port = tauri::async_runtime::block_on(server::start(lab.clone()))?;
            *lab.server_port.lock().unwrap() = port;
            let cli = Cli::parse(std::env::args().skip(1));
            if let Some(path) = &cli.log_file {
                match std::fs::OpenOptions::new().create(true).append(true).open(path) {
                    Ok(f) => *lab.log_file.lock().unwrap() = Some(f),
                    Err(err) => eprintln!("webos-lab: cannot open log file {path}: {err}"),
                }
            }
            if cli.package.is_some() {
                tauri::async_runtime::spawn(autorun(lab.clone(), cli));
            }
            app.manage(lab);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                if let Some(lab) = window.try_state::<Arc<Lab>>() {
                    let lab = lab.inner().clone();
                    tauri::async_runtime::block_on(async {
                        stop_child(&lab).await;
                        services::stop(&lab).await;
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_meta,
            open_package,
            current_package,
            engine_status,
            download_engine,
            set_engine_path,
            get_settings,
            set_scale,
            launch,
            stop,
            reload,
            send_key,
            relaunch,
            open_devtools,
            get_rules,
            save_rules,
            reset_rules,
            get_mocks,
            save_mocks,
            get_scripts,
            write_text_file,
            clear_engine_cache
        ])
        .run(tauri::generate_context!())
        .expect("error while running webOS Lab");
}

/// Command line: `webos-lab [--version 24] [--profile root] [--params JSON] [--launch] [--log-file out.jsonl] [--report package.json] <app.ipk|folder>`
#[derive(Debug, Default)]
struct Cli {
    package: Option<String>,
    version: Option<String>,
    profile: Option<String>,
    params: Option<String>,
    launch: bool,
    log_file: Option<String>,
    report: Option<String>,
}

impl Cli {
    fn parse(args: impl Iterator<Item = String>) -> Cli {
        let mut cli = Cli::default();
        let mut it = args.peekable();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--version" => cli.version = it.next(),
                "--profile" => cli.profile = it.next(),
                "--params" => cli.params = it.next(),
                "--log-file" => cli.log_file = it.next(),
                "--report" => cli.report = it.next(),
                "--launch" => cli.launch = true,
                s if s.starts_with('-') => {}
                _ => cli.package = Some(a),
            }
        }
        cli
    }
}

async fn autorun(lab: Arc<Lab>, cli: Cli) {
    let Some(path) = cli.package.clone() else { return };
    // Give the window a moment to subscribe to events.
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
    let info = match open_package_inner(lab.clone(), path).await {
        Ok(info) => info,
        Err(err) => {
            lab.log("error", "system", format!("could not open package: {err}"), None);
            return;
        }
    };
    if let Some(out) = &cli.report {
        match serde_json::to_vec_pretty(&info).map_err(|e| e.to_string()).and_then(|b| std::fs::write(out, b).map_err(|e| e.to_string())) {
            Ok(()) => lab.log("info", "system", format!("package report written to {out}"), None),
            Err(err) => lab.log("error", "system", format!("could not write the report: {err}"), None),
        }
        if !cli.launch {
            lab.app.exit(0);
        }
    }
    if !cli.launch {
        return;
    }
    let Some(app) = info.apps.iter().find(|a| a.app_type == "web") else {
        lab.log("error", "system", "no web app in the package to launch", None);
        return;
    };
    let version_id = cli.version.clone().unwrap_or_else(|| "24".into());
    let profile = cli.profile.clone().unwrap_or_else(|| "devmode".into());
    let params = cli.params.as_deref().and_then(|p| serde_json::from_str(p).ok());
    if let Some(v) = profiles::version(&version_id) {
        let custom = v.chromium.and_then(|m| lab.settings.lock().unwrap().engine_paths.get(&m.to_string()).cloned());
        if chromium::status(&lab.data_dir, v, custom.as_ref()).executable.is_none() {
            if let Err(err) = download_engine_inner(lab.clone(), version_id.clone()).await {
                lab.log("error", "engine", format!("download failed: {err}"), None);
                return;
            }
        }
    }
    if let Err(err) = launch_inner(lab.clone(), app.id.clone(), version_id, profile, params).await {
        lab.log("error", "system", format!("launch failed: {err}"), None);
    }
}

#[cfg(test)]
mod cli_tests {
    use super::Cli;

    #[test]
    fn parses_arguments() {
        let cli = Cli::parse(["--version", "5", "--launch", "app.ipk", "--profile", "root"].into_iter().map(String::from));
        assert_eq!(cli.version.as_deref(), Some("5"));
        assert_eq!(cli.profile.as_deref(), Some("root"));
        assert_eq!(cli.package.as_deref(), Some("app.ipk"));
        assert!(cli.launch);
    }
}

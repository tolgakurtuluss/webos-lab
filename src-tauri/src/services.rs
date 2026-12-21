//! Runs the JavaScript services bundled with an app (usr/palm/services/*) in
//! Node.js, so calls from the app to its own service reach real code instead
//! of a mock. The host script provides a `webos-service` module whose outgoing
//! calls go through the simulated Luna bus.

use crate::ipk::ServiceEntry;
use crate::state::Lab;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};

pub const HOST_JS: &str = include_str!("../resources/service-host.cjs");

fn find_node() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("WEBOS_LAB_NODE") {
        return Some(PathBuf::from(p));
    }
    let names: &[&str] = if cfg!(windows) { &["node.exe"] } else { &["node"] };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    // GUI apps on macOS do not get the shell PATH.
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].iter().map(PathBuf::from));
    if cfg!(windows) {
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            dirs.push(PathBuf::from(pf).join("nodejs"));
        }
    }
    dirs.into_iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

pub async fn stop(lab: &Lab) {
    if let Some(mut child) = lab.service_host.lock().await.take() {
        let _ = child.kill().await;
    }
    *lab.service_port.lock().unwrap() = 0;
    lab.service_ids.lock().unwrap().clear();
}

/// Starts the service host for the JS services of the opened package.
pub async fn start(lab: Arc<Lab>, services: Vec<ServiceEntry>, token: String, lab_port: u16) {
    stop(&lab).await;
    let is_js = |s: &ServiceEntry| {
        let dir = std::path::Path::new(&s.dir);
        s.kind == "js-service" || dir.join("package.json").is_file() || dir.join("index.js").is_file()
    };
    let js: Vec<ServiceEntry> = services.into_iter().filter(|s| is_js(s)).collect();
    if js.is_empty() {
        return;
    }
    let names = js.iter().map(|s| s.id.clone()).collect::<Vec<_>>().join(", ");
    let Some(node) = find_node() else {
        lab.log(
            "warn",
            "service",
            format!("{names}: install Node.js to run the app's own service; until then its calls get \"no mock\""),
            None,
        );
        return;
    };
    let script = lab.data_dir.join("service-host.cjs");
    if let Err(err) = std::fs::write(&script, HOST_JS) {
        lab.log("error", "service", format!("could not write the service host: {err}"), None);
        return;
    }
    let list = Value::Array(js.iter().map(|s| json!({ "id": s.id, "dir": s.dir })).collect());
    let mut cmd = tokio::process::Command::new(&node);
    cmd.arg(&script)
        .env("WEBOS_LAB_URL", format!("http://127.0.0.1:{lab_port}"))
        .env("WEBOS_LAB_TOKEN", token)
        .env("WEBOS_LAB_SERVICES", list.to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if let Some(first) = js.first() {
        cmd.current_dir(&first.dir);
    }
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            lab.log("error", "service", format!("could not start Node.js ({}): {err}", node.display()), None);
            return;
        }
    };
    let (tx, rx) = tokio::sync::oneshot::channel::<u16>();
    let mut tx = Some(tx);
    if let Some(out) = child.stdout.take() {
        let lab2 = lab.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(port) = line.strip_prefix("WEBOS_LAB_HOST_PORT ").and_then(|p| p.trim().parse().ok()) {
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(port);
                    }
                    continue;
                }
                lab2.log("info", "service", line, None);
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        let lab2 = lab.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                lab2.log("error", "service", line, None);
            }
        });
    }
    *lab.service_host.lock().await = Some(child);
    match tokio::time::timeout(Duration::from_secs(8), rx).await {
        Ok(Ok(port)) => {
            *lab.service_port.lock().unwrap() = port;
            *lab.service_ids.lock().unwrap() = js.iter().map(|s| s.id.clone()).collect();
            lab.log("info", "service", format!("running {names} in Node.js ({})", node.display()), None);
        }
        _ => lab.log("error", "service", format!("{names}: the service host did not start"), None),
    }
}

fn post(port: u16, route: &str, body: &Value) -> Result<Value, String> {
    let data = body.to_string();
    let mut s = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(10))).ok();
    write!(s, "POST {route} HTTP/1.0\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{data}", data.len())
        .map_err(|e| e.to_string())?;
    let mut out = String::new();
    s.read_to_string(&mut out).map_err(|e| e.to_string())?;
    let body = out.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
    serde_json::from_str(body).map_err(|e| e.to_string())
}

/// True when the service is one of the app's own running services.
pub fn owns(lab: &Lab, service: &str) -> bool {
    lab.service_ids.lock().unwrap().iter().any(|s| s == service)
}

/// Hands a call to the app's own service. Its answers arrive later through
/// /__webos_lab/service-response.
pub fn forward(lab: &Lab, bridge: &str, service: &str, method: &str, payload: &Value) -> Result<(), String> {
    let port = *lab.service_port.lock().unwrap();
    if port == 0 {
        return Err("the service host is not running".into());
    }
    let reply = post(port, "/call", &json!({ "bridge": bridge, "service": service, "method": method, "payload": payload }))?;
    if reply.get("ok").and_then(|v| v.as_bool()) == Some(true) {
        Ok(())
    } else {
        Err(reply.get("error").and_then(|v| v.as_str()).unwrap_or("service error").to_string())
    }
}

pub fn cancel(lab: &Lab, bridge: &str) {
    let port = *lab.service_port.lock().unwrap();
    if port != 0 {
        let _ = post(port, "/cancel", &json!({ "bridge": bridge }));
    }
}

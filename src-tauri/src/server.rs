//! Local HTTP server that serves the app under test and the bridge endpoints.

use crate::profiles;
use crate::state::Lab;
use axum::body::Body;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub const BRIDGE_JS: &str = include_str!("../resources/bridge.js");

pub async fn start(lab: Arc<Lab>) -> anyhow::Result<u16> {
    let app = Router::new()
        .route("/__webos_lab/bridge.js", get(bridge_js))
        .route("/__webos_lab/service-response", post(service_response))
        .route("/__webos_lab/luna", post(luna))
        .route("/__webos_lab/cancel", post(cancel))
        .route("/__webos_lab/log", post(log))
        .route("/__webos_lab/poll", get(poll))
        .route("/app/{*path}", get(app_file))
        .route("/media/{*path}", get(tv_path_file))
        .with_state(lab);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok(port)
}

async fn bridge_js() -> Response {
    ([(header::CONTENT_TYPE, "application/javascript; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], BRIDGE_JS).into_response()
}

fn body_json(body: &str) -> Value {
    serde_json::from_str(body).unwrap_or(Value::Null)
}

fn token_ok(lab: &Lab, v: &Value) -> bool {
    let token = v.get("token").and_then(|t| t.as_str()).unwrap_or("");
    lab.session.lock().unwrap().as_ref().map(|s| s.token == token).unwrap_or(false)
}

async fn luna(State(lab): State<Arc<Lab>>, body: String) -> Response {
    let v = body_json(&body);
    if !token_ok(&lab, &v) {
        return axum::Json(json!({ "responses": [{ "returnValue": false, "errorCode": -1, "errorText": "stale session" }] })).into_response();
    }
    let bridge = v.get("bridge").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let uri = v.get("uri").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let params = v.get("params").cloned().unwrap_or(json!({}));
    let lab2 = lab.clone();
    let responses = tokio::task::spawn_blocking(move || crate::luna::call(&lab2, &bridge, &uri, params, false))
        .await
        .unwrap_or_default();
    axum::Json(json!({ "responses": responses })).into_response()
}

/// An answer from one of the app's own services, for a bridge in the page.
async fn service_response(State(lab): State<Arc<Lab>>, body: String) -> Response {
    let v = body_json(&body);
    if !token_ok(&lab, &v) {
        return StatusCode::NO_CONTENT.into_response();
    }
    let bridge = v.get("bridge").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let response = v.get("response").cloned().unwrap_or(json!({ "returnValue": true }));
    let service = v.get("service").and_then(|x| x.as_str()).unwrap_or("");
    let method = v.get("method").and_then(|x| x.as_str()).unwrap_or("");
    let ok = response.get("returnValue").and_then(|r| r.as_bool()) != Some(false);
    let mut text = response.to_string();
    if text.len() > 300 {
        let cut = (0..=300).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
        text.truncate(cut);
        text.push('…');
    }
    lab.log(
        if ok { "info" } else { "warn" },
        "luna",
        format!("{service}/{method}  ←  {text}"),
        Some(json!({ "uri": format!("luna://{service}/{method}"), "fromAppService": true, "responses": [response.clone()] })),
    );
    if !bridge.starts_with("service-") {
        lab.push_event(json!({ "type": "luna", "bridge": bridge, "response": response }));
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn cancel(State(lab): State<Arc<Lab>>, body: String) -> Response {
    let v = body_json(&body);
    if let Some(b) = v.get("bridge").and_then(|x| x.as_str()) {
        lab.subscriptions.lock().unwrap().retain(|s| s.bridge != b);
        let (lab2, b) = (lab.clone(), b.to_string());
        let _ = tokio::task::spawn_blocking(move || crate::services::cancel(&lab2, &b)).await;
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn log(State(lab): State<Arc<Lab>>, body: String) -> Response {
    let v = body_json(&body);
    if !token_ok(&lab, &v) {
        return StatusCode::NO_CONTENT.into_response();
    }
    for e in v.get("entries").and_then(|e| e.as_array()).cloned().unwrap_or_default() {
        let level = e.get("level").and_then(|x| x.as_str()).unwrap_or("info");
        let level = if ["debug", "info", "warn", "error"].contains(&level) { level } else { "info" };
        let source = e.get("source").and_then(|x| x.as_str()).unwrap_or("console");
        let source = if ["console", "network", "system"].contains(&source) { source } else { "console" };
        let message = e.get("message").and_then(|x| x.as_str()).unwrap_or("");
        let data = e.get("data").cloned().filter(|d| !d.is_null());
        lab.log(level, source, message.chars().take(20_000).collect::<String>(), data);
    }
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Deserialize)]
struct PollQuery {
    since: Option<u64>,
    token: Option<String>,
}

async fn poll(State(lab): State<Arc<Lab>>, Query(q): Query<PollQuery>) -> Response {
    let current = lab.session.lock().unwrap().as_ref().map(|s| s.token.clone());
    if current.as_deref() != q.token.as_deref() {
        return axum::Json(json!({ "stale": true })).into_response();
    }
    let since = q.since.unwrap_or(0);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let notified = lab.events_notify.notified();
        let events = lab.events_after(since);
        if !events.is_empty() {
            let last = events.last().map(|e| e.seq).unwrap_or(since);
            return axum::Json(json!({ "events": events, "last": last })).into_response();
        }
        if tokio::time::timeout_at(deadline, notified).await.is_err() {
            return axum::Json(json!({ "events": [], "last": since })).into_response();
        }
    }
}

/// Joins a request path to the app folder without allowing `..` escapes.
fn safe_join(base: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = base.to_path_buf();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

/// The app's install folder on a TV, so that apps which work out their own
/// folder from location.pathname get the same answer as on the TV.
pub fn tv_app_dir(app_id: &str, profile: crate::profiles::DeviceProfile) -> String {
    let root = if profile == crate::profiles::DeviceProfile::Retail { "/media/cryptofs/apps" } else { "/media/developer/apps" };
    format!("{root}/usr/palm/applications/{app_id}")
}

async fn tv_path_file(State(lab): State<Arc<Lab>>, AxPath(path): AxPath<String>) -> Response {
    let prefix = {
        let s = lab.session.lock().unwrap();
        s.as_ref().map(|s| tv_app_dir(&s.app_id, s.profile))
    };
    let full = format!("/media/{path}");
    match prefix.and_then(|p| full.strip_prefix(&format!("{p}/")).map(|r| r.to_string())) {
        Some(rest) => app_file(State(lab), AxPath(rest)).await,
        None => {
            lab.log("warn", "network", format!("404 {full} (outside the app folder)"), None);
            StatusCode::NOT_FOUND.into_response()
        }
    }
}

async fn app_file(State(lab): State<Arc<Lab>>, AxPath(path): AxPath<String>) -> Response {
    let Some(session) = lab.session.lock().unwrap().clone() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no app is running").into_response();
    };
    // axum has already percent-decoded the path.
    let decoded = path;
    let Some(file) = safe_join(&session.app_dir, &decoded) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let bytes = match tokio::fs::read(&file).await {
        Ok(b) => b,
        Err(_) => {
            lab.log("warn", "network", format!("404 {decoded} (not in the package)"), None);
            return (StatusCode::NOT_FOUND, format!("webOS Lab: {decoded} is not in the package")).into_response();
        }
    };
    let mime = mime_guess::from_path(&file).first_or_octet_stream();
    let is_html = mime.essence_str() == "text/html";
    let mut resp = if is_html {
        let html = String::from_utf8_lossy(&bytes).to_string();
        Response::new(Body::from(inject(&lab, &session, &html)))
    } else {
        Response::new(Body::from(bytes))
    };
    if let Ok(v) = HeaderValue::from_str(mime.as_ref()) {
        resp.headers_mut().insert(header::CONTENT_TYPE, v);
    }
    resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

pub fn device_info(v: &profiles::WebosVersion) -> Value {
    let mut parts = v.platform_version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (ma, mi, dot) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    json!({
        "modelName": format!("WEBOSLAB-{}", v.id),
        "modelNameAscii": format!("WEBOSLAB-{}", v.id),
        "platformVersion": v.platform_version,
        "platformVersionMajor": ma,
        "platformVersionMinor": mi,
        "platformVersionDot": dot,
        "sdkVersion": v.platform_version,
        "screenWidth": 1920,
        "screenHeight": 1080,
        "uhd": true,
        "uhd8K": false,
        "oled": false,
        "brandName": "LG"
    })
}

fn inject(lab: &Lab, s: &crate::state::Session, html: &str) -> String {
    let v = profiles::version(&s.version_id).unwrap_or(&profiles::VERSIONS[4]);
    let since = lab.next_seq();
    let cfg = json!({
        "token": s.token,
        "appId": s.app_id,
        "version": v.id,
        "profile": s.profile.key(),
        "launchParams": s.launch_params,
        "appinfo": s.appinfo,
        "deviceInfo": device_info(v),
        "hasWebOSSystem": v.is_at_least("22"),
        "since": since,
    });
    // Escape "</" so the JSON cannot close the script tag.
    let cfg_text = cfg.to_string().replace("</", "<\\/");
    let tag = format!("<script>window.__WEBOS_LAB__={cfg_text};</script><script src=\"/__webos_lab/bridge.js\"></script>");
    let lower = html.to_ascii_lowercase();
    if let Some(start) = lower.find("<head") {
        if let Some(end) = lower[start..].find('>') {
            let at = start + end + 1;
            return format!("{}{}{}", &html[..at], tag, &html[at..]);
        }
    }
    if let Some(start) = lower.find("<html") {
        if let Some(end) = lower[start..].find('>') {
            let at = start + end + 1;
            return format!("{}{}{}", &html[..at], tag, &html[at..]);
        }
    }
    format!("{tag}{html}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_join_blocks_escape() {
        let base = Path::new("/apps/x");
        assert!(safe_join(base, "../etc/passwd").is_none());
        assert_eq!(safe_join(base, "js/app.js").unwrap(), Path::new("/apps/x/js/app.js"));
    }
}

//! Simulated Luna bus: permission rules per device profile, ACG checks for
//! webOS TV 26, built-in mocks for common services and user mock overrides.

use crate::profiles::{self, AcgMode, DeviceProfile};
use crate::state::{now_ms, Lab, Session};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    Allow,
    Deny,
    /// The service is not installed on this kind of TV.
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    /// "service/method/path", "*" suffix matches a prefix. No scheme.
    pub pattern: String,
    pub retail: Decision,
    pub devmode: Decision,
    pub root: Decision,
    #[serde(default)]
    pub note: String,
}

impl Rule {
    fn for_profile(&self, p: DeviceProfile) -> Decision {
        match p {
            DeviceProfile::Retail => self.retail,
            DeviceProfile::Devmode => self.devmode,
            DeviceProfile::Root => self.root,
        }
    }
    fn matches(&self, key: &str) -> bool {
        let pat = self.pattern.trim().trim_start_matches("luna://").trim_start_matches("palm://");
        match pat.strip_suffix('*') {
            Some(prefix) => key.starts_with(prefix),
            None => key == pat,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rules {
    pub rules: Vec<Rule>,
}

pub type Mocks = BTreeMap<String, Value>;

fn r(pattern: &str, retail: Decision, devmode: Decision, root: Decision, note: &str) -> Rule {
    Rule { pattern: pattern.into(), retail, devmode, root, note: note.into() }
}

/// Default permission matrix. It is a starting point based on public
/// documentation and community reports; edit it in the Permissions tab.
pub fn default_rules() -> Rules {
    use Decision::*;
    Rules {
        rules: vec![
            r("org.webosbrew.hbchannel.service/*", Missing, Missing, Allow, "Homebrew Channel service exists only on rooted TVs. exec can run luna-send with root rights."),
            r("com.webos.applicationManager/listApps", Deny, Deny, Deny, "Private API. On a rooted TV call it through hbchannel exec + luna-send."),
            r("com.webos.applicationManager/getForegroundAppInfo", Deny, Deny, Deny, "Private API."),
            r("com.webos.applicationManager/closeByAppId", Deny, Deny, Deny, "Private API."),
            r("com.webos.service.applicationmanager/listApps", Deny, Deny, Deny, "Private API (newer service name)."),
            r("com.webos.settingsservice/setSystemSettings", Deny, Deny, Deny, "Changing system settings is private."),
            r("com.webos.service.capture/*", Deny, Deny, Deny, "Screen capture is private."),
            r("com.webos.service.tvpower/power/turnOffScreen", Deny, Deny, Deny, "Private API."),
            r("com.webos.service.secondscreen.gateway/*", Deny, Deny, Deny, "Private API."),
            r("com.palm.systemservice/time/setSystemTime", Deny, Deny, Deny, "Private API."),
            r("*", Allow, Allow, Allow, "Everything else follows the public API list."),
        ],
    }
}

pub fn load_rules(dir: &Path) -> Rules {
    std::fs::read(dir.join("rules.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(default_rules)
}

pub fn save_rules(dir: &Path, rules: &Rules) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("rules.json"), serde_json::to_vec_pretty(rules)?)?;
    Ok(())
}

pub fn load_mocks(dir: &Path) -> Mocks {
    std::fs::read(dir.join("mocks.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_mocks(dir: &Path, mocks: &Mocks) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("mocks.json"), serde_json::to_vec_pretty(mocks)?)?;
    Ok(())
}

/// ACG group of a method, from LG's ACG guide (examples published there).
pub fn acg_group(key: &str) -> Option<&'static str> {
    let k = key;
    if k.ends_with("connectionmanager/getStatus") {
        Some("network.query")
    } else if (k.starts_with("com.webos.service.db/") || k.starts_with("com.palm.db/"))
        && ["put", "get", "find", "del", "merge"].iter().any(|m| k.ends_with(&format!("/{m}")))
    {
        Some("database.operation")
    } else if k == "com.webos.applicationManager/launch" || k == "com.webos.service.applicationmanager/launch" {
        Some("application.launcher")
    } else if k == "com.webos.service.sm/deviceid/getIDs" {
        Some("deviceinfo.query")
    } else if (k.starts_with("com.webos.audio/") || k.starts_with("com.webos.service.audio/"))
        && ["setMuted", "volumeUp", "volumeDown", "setVolume"].iter().any(|m| k.ends_with(m))
    {
        Some("audio.operation")
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub struct Subscription {
    pub bridge: String,
    pub key: String,
    pub params: Value,
}

#[derive(Debug, Clone)]
pub struct TvState {
    pub volume: i64,
    pub muted: bool,
    pub db: Vec<Value>,
    pub next_id: u64,
    pub launched: Vec<String>,
}

impl Default for TvState {
    fn default() -> Self {
        TvState { volume: 12, muted: false, db: Vec::new(), next_id: 1, launched: Vec::new() }
    }
}

pub struct Parsed {
    pub key: String,
    pub service: String,
    pub category: String,
    pub method: String,
}

pub fn parse_uri(uri: &str) -> Parsed {
    let rest = uri.trim().trim_start_matches("luna://").trim_start_matches("palm://").trim_end_matches('/');
    let (service, path) = rest.split_once('/').unwrap_or((rest, ""));
    let path = format!("/{path}");
    let (category, method) = match path.rfind('/') {
        Some(0) => ("/".to_string(), path[1..].to_string()),
        Some(i) => (path[..i].to_string(), path[i + 1..].to_string()),
        None => ("/".to_string(), path.clone()),
    };
    Parsed { key: format!("{service}{path}"), service: service.to_string(), category, method }
}

pub fn decide(rules: &Rules, key: &str, profile: DeviceProfile) -> (Decision, String) {
    for rule in &rules.rules {
        if rule.matches(key) {
            return (rule.for_profile(profile), rule.pattern.clone());
        }
    }
    (Decision::Allow, "(no rule)".into())
}

fn err(text: String) -> Value {
    json!({ "returnValue": false, "errorCode": -1, "errorText": text })
}

/// Handles one Luna call from the app. Returns the responses to deliver now.
pub fn call(lab: &Lab, bridge: &str, uri: &str, params: Value, privileged: bool) -> Vec<Value> {
    let Some(session) = lab.session.lock().unwrap().clone() else {
        return vec![err("no session".into())];
    };
    let p = parse_uri(uri);
    let started = now_ms();

    // 1. Device profile permission matrix.
    let (decision, rule) = if privileged {
        (Decision::Allow, "(root via hbchannel exec)".to_string())
    } else {
        decide(&lab.rules.lock().unwrap(), &p.key, session.profile)
    };
    let denied = match decision {
        Decision::Allow => None,
        Decision::Deny => Some(err(format!("Denied method call \"{}\" for category \"{}\"", p.method, p.category))),
        Decision::Missing => Some(err(format!("Service does not exist: {}.", p.service))),
    };

    // 2. ACG (webOS TV 26 when requiredACG is declared).
    let version = profiles::version(&session.version_id);
    let mut acg_note = None;
    let denied = denied.or_else(|| {
        let v = version?;
        if v.acg != AcgMode::Optional || privileged {
            return None;
        }
        let group = acg_group(&p.key)?;
        match session.appinfo.get("requiredACG").and_then(|a| a.as_array()) {
            Some(list) if !list.iter().any(|g| g.as_str() == Some(group)) => {
                acg_note = Some(format!("ACG group \"{group}\" is not in requiredACG"));
                Some(err(format!("Denied method call \"{}\" for category \"{}\"", p.method, p.category)))
            }
            None => {
                acg_note = Some(format!("needs ACG group \"{group}\"; requiredACG will be mandatory on webOS TV 27"));
                None
            }
            _ => None,
        }
    });

    let subscribe = params.get("subscribe").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut to_service = None;
    let (responses, mocked) = match &denied {
        Some(e) => (vec![e.clone()], true),
        None if crate::services::owns(lab, &p.service) => {
            let method = p.key[p.service.len()..].trim_start_matches('/').to_string();
            match crate::services::forward(lab, bridge, &p.service, &method, &params) {
                Ok(()) => {
                    to_service = Some(String::new());
                    (Vec::new(), true)
                }
                Err(e) => {
                    to_service = Some(e.clone());
                    (vec![err(e)], true)
                }
            }
        }
        None => respond(lab, &session, &p, &params),
    };

    if to_service.is_none() && denied.is_none() && subscribe && responses.first().and_then(|r| r.get("returnValue")).and_then(|v| v.as_bool()) == Some(true) {
        lab.subscriptions.lock().unwrap().push(Subscription { bridge: bridge.to_string(), key: p.key.clone(), params: params.clone() });
    }

    let level = if denied.is_some() {
        "warn"
    } else if !mocked {
        "warn"
    } else {
        "info"
    };
    let mut msg = format!("{} {}", p.key, compact(&params));
    match (&denied, mocked) {
        (Some(_), _) => msg.push_str(&format!("  →  denied ({decision:?}, rule {rule})")),
        (None, false) => msg.push_str("  →  no mock (add one in the Mocks tab)"),
        _ => {}
    }
    match to_service.as_deref() {
        Some("") => msg.push_str("  →  app service"),
        Some(e) => msg.push_str(&format!("  →  app service error: {e}")),
        None => {}
    }
    if let Some(note) = &acg_note {
        msg.push_str(&format!("  [{note}]"));
    }
    lab.log(
        level,
        "luna",
        msg,
        Some(json!({
            "uri": format!("luna://{}", p.key),
            "params": params,
            "decision": decision,
            "rule": rule,
            "acg": acg_note,
            "privileged": privileged,
            "responses": responses,
            "ms": now_ms().saturating_sub(started),
        })),
    );
    responses
}

fn compact(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 160 {
        format!("{}…", &s[..s.char_indices().take_while(|(i, _)| *i < 160).last().map(|(i, _)| i).unwrap_or(0)])
    } else {
        s
    }
}

/// Returns (responses, handled). `handled` is false when nothing mocks it.
fn respond(lab: &Lab, s: &Session, p: &Parsed, params: &Value) -> (Vec<Value>, bool) {
    // User overrides first.
    {
        let mocks = lab.mocks.lock().unwrap();
        let hit = mocks.get(&p.key).or_else(|| mocks.get(&format!("luna://{}", p.key)));
        if let Some(v) = hit {
            return match v {
                Value::Array(items) => (items.clone(), true),
                other => (vec![other.clone()], true),
            };
        }
    }
    let subscribe = params.get("subscribe").and_then(|v| v.as_bool()).unwrap_or(false);
    let v = profiles::version(&s.version_id).unwrap_or(&profiles::VERSIONS[4]);
    let ok = |mut m: Value| {
        if let Some(o) = m.as_object_mut() {
            o.insert("returnValue".into(), Value::Bool(true));
            if subscribe {
                o.insert("subscribed".into(), Value::Bool(true));
            }
        }
        (vec![m], true)
    };
    let svc = p.service.as_str();
    let path = &p.key[svc.len()..];
    match (svc, path) {
        ("com.palm.connectionmanager" | "com.webos.service.connectionmanager", "/getStatus") => ok(json!({
            "isInternetConnectionAvailable": true,
            "wired": { "state": "connected", "interfaceName": "eth0", "ipAddress": "192.168.1.50", "netmask": "255.255.255.0", "gateway": "192.168.1.1", "dns1": "192.168.1.1", "method": "dhcp", "onInternet": "yes" },
            "wifi": { "state": "disconnected" },
            "wifiDirect": { "state": "disconnected" }
        })),
        ("com.webos.service.tv.systemproperty", "/getSystemInfo") => {
            let all = json!({
                "modelName": format!("WEBOSLAB-{}", v.id),
                "firmwareVersion": format!("{}.00.00", v.major_number().max(1)),
                "sdkVersion": v.platform_version,
                "UHD": "true",
                "_3d": "false",
                "boardType": "WEBOS-LAB",
                "country": "TR",
                "countryGroup": "EU",
            });
            let mut out = Map::new();
            match params.get("keys").and_then(|k| k.as_array()) {
                Some(keys) => {
                    for k in keys.iter().filter_map(|k| k.as_str()) {
                        if let Some(val) = all.get(k) {
                            out.insert(k.to_string(), val.clone());
                        }
                    }
                }
                None => out = all.as_object().cloned().unwrap_or_default(),
            }
            ok(Value::Object(out))
        }
        ("com.webos.service.sm", "/deviceid/getIDs") => ok(json!({
            "idList": [{ "idValue": format!("webos-lab-{}-{}", v.id, s.app_id.len()), "idType": "LGUDID" }]
        })),
        ("com.webos.applicationManager" | "com.webos.service.applicationmanager", "/launch") => {
            let id = params.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
            lab.tv.lock().unwrap().launched.push(id.clone());
            if id == s.app_id {
                lab.push_event(json!({ "type": "relaunch", "params": params.get("params").cloned().unwrap_or(json!({})) }));
            }
            ok(json!({ "processId": format!("{}", 1000 + lab.next_seq()) }))
        }
        ("com.webos.applicationManager" | "com.webos.service.applicationmanager", "/listApps" | "/listLaunchPoints") => {
            let apps = json!([
                { "id": s.app_id, "title": s.appinfo.get("title"), "version": s.appinfo.get("version"), "type": s.appinfo.get("type").cloned().unwrap_or(json!("web")) },
                { "id": "com.webos.app.browser", "title": "Web Browser", "type": "web" },
                { "id": "youtube.leanback.v4", "title": "YouTube", "type": "web" },
                { "id": "com.webos.app.hdmi1", "title": "HDMI 1", "type": "native" }
            ]);
            if path == "/listApps" {
                ok(json!({ "apps": apps }))
            } else {
                ok(json!({ "launchPoints": apps }))
            }
        }
        ("com.webos.applicationManager" | "com.webos.service.applicationmanager", "/getForegroundAppInfo") => {
            ok(json!({ "appId": s.app_id, "windowId": "", "processId": "1001" }))
        }
        ("com.webos.audio", "/getVolume") | ("com.webos.service.audio", "/master/getVolume") => {
            let tv = lab.tv.lock().unwrap();
            ok(volume_payload(svc, tv.volume, tv.muted))
        }
        ("com.webos.audio" | "com.webos.service.audio", m)
            if ["/volumeUp", "/volumeDown", "/setMuted", "/setVolume", "/master/volumeUp", "/master/volumeDown", "/master/mute", "/master/setVolume"].contains(&m) =>
        {
            let (vol, muted) = {
                let mut tv = lab.tv.lock().unwrap();
                match m.rsplit('/').next().unwrap_or("") {
                    "volumeUp" => tv.volume = (tv.volume + 1).min(100),
                    "volumeDown" => tv.volume = (tv.volume - 1).max(0),
                    "setVolume" => tv.volume = params.get("volume").and_then(|x| x.as_i64()).unwrap_or(tv.volume).clamp(0, 100),
                    _ => tv.muted = params.get("muted").or_else(|| params.get("mute")).and_then(|x| x.as_bool()).unwrap_or(!tv.muted),
                }
                (tv.volume, tv.muted)
            };
            notify_subscribers(lab, |k| k.ends_with("getVolume"), |k| {
                let service = k.split('/').next().unwrap_or("");
                let mut p = volume_payload(service, vol, muted);
                p["returnValue"] = json!(true);
                p["subscribed"] = json!(true);
                p
            });
            ok(json!({ "volume": vol, "muted": muted }))
        }
        ("com.webos.settingsservice", "/getSystemSettings") => {
            let category = params.get("category").and_then(|x| x.as_str()).unwrap_or("");
            let settings = json!({
                "localeInfo": { "locales": { "UI": "en-US", "TV": "en-US", "FMT": "en-US", "NLP": "en-US", "STT": "en-US" }, "clock": "locale", "keyboards": ["en"], "timezone": "" },
                "pictureMode": "standard",
                "soundOutput": "tv_speaker",
                "eulaStatus": { "acrAllowed": false }
            });
            let mut out = Map::new();
            match params.get("keys").and_then(|k| k.as_array()) {
                Some(keys) => {
                    for k in keys.iter().filter_map(|k| k.as_str()) {
                        if let Some(val) = settings.get(k) {
                            out.insert(k.into(), val.clone());
                        }
                    }
                }
                None => out = settings.as_object().cloned().unwrap_or_default(),
            }
            ok(json!({ "category": category, "settings": out }))
        }
        ("com.webos.notification", "/createToast") => {
            let message = params.get("message").and_then(|x| x.as_str()).unwrap_or("").to_string();
            lab.push_event(json!({ "type": "toast", "message": message }));
            ok(json!({ "toastId": format!("{}-{}", s.app_id, lab.next_seq()) }))
        }
        ("com.palm.systemservice", "/time/getSystemTime") => {
            let secs = now_ms() / 1000;
            ok(json!({ "utc": secs, "timezone": "Etc/UTC", "offset": 0, "TZ": "UTC", "timeZoneFile": "/var/luna/preferences/localtime", "NITZValidTime": true }))
        }
        ("com.palm.systemservice", "/getPreferences") => ok(json!({ "locale": { "languageCode": "en", "countryCode": "us" } })),
        ("com.webos.service.tvpower", "/power/getPowerState") => ok(json!({ "state": "Active" })),
        ("com.webos.service.tvpower", "/power/registerScreenSaverRequest" | "/power/responseScreenSaverRequest") => ok(json!({})),
        ("com.webos.service.eim", "/getAllInputStatus") => ok(json!({
            "totalCount": 2,
            "devices": [
                { "id": "HDMI_1", "label": "HDMI1", "port": 1, "appId": "com.webos.app.hdmi1", "connected": true, "activate": true },
                { "id": "HDMI_2", "label": "HDMI2", "port": 2, "appId": "com.webos.app.hdmi2", "connected": false, "activate": false }
            ]
        })),
        ("com.webos.service.db" | "com.palm.db", m) => db_call(lab, m, params),
        ("org.webosbrew.hbchannel.service", "/getConfiguration") => ok(json!({
            "root": true,
            "homebrewBaseDir": "/media/developer/apps/usr/palm/applications/org.webosbrew.hbchannel",
            "telnetDisabled": true,
            "failsafe": false,
            "sshdEnabled": true,
            "blockUpdates": true
        })),
        ("org.webosbrew.hbchannel.service", "/exec") => {
            let command = params.get("command").and_then(|x| x.as_str()).unwrap_or("").to_string();
            match parse_luna_send(&command) {
                Some((uri, p2)) => {
                    let inner = call(lab, "__hbchannel", &uri, p2, true);
                    let stdout = inner.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
                    ok(json!({ "stdoutString": format!("{stdout}\n"), "stderrString": "" }))
                }
                None => ok(json!({
                    "stdoutString": "",
                    "stderrString": format!("[webos-lab] simulated: command was not run: {command}\n")
                })),
            }
        }
        _ => (vec![err(format!("Unknown method \"{}\" for category \"{}\"", p.method, p.category))], false),
    }
}

fn volume_payload(service: &str, volume: i64, muted: bool) -> Value {
    if service == "com.webos.service.audio" {
        json!({ "volumeStatus": { "volume": volume, "muteStatus": muted, "maxVolume": 100, "soundOutput": "tv_speaker" } })
    } else {
        json!({ "volume": volume, "muted": muted, "scenario": "mastervolume_tv_speaker" })
    }
}

fn notify_subscribers(lab: &Lab, filter: impl Fn(&str) -> bool, make: impl Fn(&str) -> Value) {
    let subs: Vec<Subscription> = lab.subscriptions.lock().unwrap().iter().filter(|s| filter(&s.key)).cloned().collect();
    for sub in subs {
        lab.push_event(json!({ "type": "luna", "bridge": sub.bridge, "response": make(&sub.key) }));
    }
}

fn db_call(lab: &Lab, method: &str, params: &Value) -> (Vec<Value>, bool) {
    let mut tv = lab.tv.lock().unwrap();
    let ok = |v: Value| {
        let mut v = v;
        v["returnValue"] = json!(true);
        (vec![v], true)
    };
    match method {
        "/putKind" | "/putPermissions" | "/delKind" => ok(json!({})),
        "/put" => {
            let mut results = Vec::new();
            for obj in params.get("objects").and_then(|o| o.as_array()).cloned().unwrap_or_default() {
                let mut obj = obj;
                let id = obj.get("_id").and_then(|x| x.as_str()).map(String::from).unwrap_or_else(|| {
                    tv.next_id += 1;
                    format!("++{:x}", tv.next_id)
                });
                tv.next_id += 1;
                let rev = tv.next_id;
                obj["_id"] = json!(id);
                obj["_rev"] = json!(rev);
                tv.db.retain(|o| o.get("_id").and_then(|x| x.as_str()) != Some(id.as_str()));
                tv.db.push(obj);
                results.push(json!({ "id": id, "rev": rev }));
            }
            ok(json!({ "results": results }))
        }
        "/get" => {
            let ids: Vec<String> = params.get("ids").and_then(|o| o.as_array()).cloned().unwrap_or_default().into_iter().filter_map(|v| v.as_str().map(String::from)).collect();
            let results: Vec<Value> = tv.db.iter().filter(|o| o.get("_id").and_then(|x| x.as_str()).map(|i| ids.iter().any(|x| x == i)).unwrap_or(false)).cloned().collect();
            ok(json!({ "results": results }))
        }
        "/find" | "/search" => {
            let q = params.get("query").cloned().unwrap_or(json!({}));
            let results: Vec<Value> = tv.db.iter().filter(|o| matches_query(o, &q)).cloned().collect();
            ok(json!({ "results": results }))
        }
        "/del" => {
            let before = tv.db.len();
            if let Some(ids) = params.get("ids").and_then(|o| o.as_array()) {
                let ids: Vec<&str> = ids.iter().filter_map(|v| v.as_str()).collect();
                tv.db.retain(|o| !o.get("_id").and_then(|x| x.as_str()).map(|i| ids.contains(&i)).unwrap_or(false));
            } else if let Some(q) = params.get("query") {
                let q = q.clone();
                tv.db.retain(|o| !matches_query(o, &q));
            }
            ok(json!({ "count": before - tv.db.len() }))
        }
        _ => (vec![err(format!("Unknown method \"{}\" for category \"/\"", method.trim_start_matches('/')))], false),
    }
}

fn matches_query(obj: &Value, q: &Value) -> bool {
    if let Some(kind) = q.get("from").and_then(|x| x.as_str()) {
        if obj.get("_kind").and_then(|x| x.as_str()) != Some(kind) {
            return false;
        }
    }
    for clause in q.get("where").and_then(|w| w.as_array()).cloned().unwrap_or_default() {
        let prop = clause.get("prop").and_then(|x| x.as_str()).unwrap_or("");
        let op = clause.get("op").and_then(|x| x.as_str()).unwrap_or("=");
        let val = clause.get("val").cloned().unwrap_or(Value::Null);
        let field = obj.get(prop).cloned().unwrap_or(Value::Null);
        let pass = match op {
            "=" => field == val,
            "!=" => field != val,
            "%" => field.as_str().zip(val.as_str()).map(|(f, v)| f.starts_with(v)).unwrap_or(false),
            "<" | "<=" | ">" | ">=" => match (field.as_f64(), val.as_f64()) {
                (Some(f), Some(v)) => match op {
                    "<" => f < v,
                    "<=" => f <= v,
                    ">" => f > v,
                    _ => f >= v,
                },
                _ => false,
            },
            _ => true,
        };
        if !pass {
            return false;
        }
    }
    true
}

/// Splits a shell command line, honouring single and double quotes.
fn shell_split(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut has = false;
    for c in cmd.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                has = true
            }
            (None, c) if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if has || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Recognises `luna-send -n 1 [-f] luna://svc/method '{...}'`.
pub fn parse_luna_send(cmd: &str) -> Option<(String, Value)> {
    let parts = shell_split(cmd);
    let bin = parts.first()?;
    if !bin.ends_with("luna-send") && !bin.ends_with("luna-send-pub") {
        return None;
    }
    let uri_idx = parts.iter().position(|p| p.starts_with("luna://") || p.starts_with("palm://"))?;
    let params = parts.get(uri_idx + 1).and_then(|p| serde_json::from_str(p).ok()).unwrap_or(json!({}));
    Some((parts[uri_idx].clone(), params))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uris() {
        let p = parse_uri("luna://com.webos.service.sm/deviceid/getIDs");
        assert_eq!(p.service, "com.webos.service.sm");
        assert_eq!(p.category, "/deviceid");
        assert_eq!(p.method, "getIDs");
        let p = parse_uri("luna://com.webos.applicationManager/listApps/");
        assert_eq!(p.category, "/");
        assert_eq!(p.key, "com.webos.applicationManager/listApps");
    }

    #[test]
    fn default_rules_differ_by_profile() {
        let rules = default_rules();
        assert_eq!(decide(&rules, "org.webosbrew.hbchannel.service/exec", DeviceProfile::Retail).0, Decision::Missing);
        assert_eq!(decide(&rules, "org.webosbrew.hbchannel.service/exec", DeviceProfile::Root).0, Decision::Allow);
        assert_eq!(decide(&rules, "com.webos.applicationManager/listApps", DeviceProfile::Devmode).0, Decision::Deny);
        assert_eq!(decide(&rules, "com.palm.connectionmanager/getStatus", DeviceProfile::Retail).0, Decision::Allow);
    }

    #[test]
    fn acg_groups() {
        assert_eq!(acg_group("com.palm.connectionmanager/getStatus"), Some("network.query"));
        assert_eq!(acg_group("com.webos.service.db/find"), Some("database.operation"));
        assert_eq!(acg_group("com.webos.audio/volumeUp"), Some("audio.operation"));
        assert_eq!(acg_group("com.webos.notification/createToast"), None);
    }

    #[test]
    fn luna_send_parsing() {
        let (uri, params) = parse_luna_send("luna-send -n 1 -f luna://com.webos.applicationManager/listApps '{\"a\": 1}'").unwrap();
        assert_eq!(uri, "luna://com.webos.applicationManager/listApps");
        assert_eq!(params["a"], 1);
        assert!(parse_luna_send("ls -la /").is_none());
    }

    #[test]
    fn db_queries() {
        let o = json!({"_kind":"a:1","n":5,"name":"hello"});
        assert!(matches_query(&o, &json!({"from":"a:1"})));
        assert!(matches_query(&o, &json!({"from":"a:1","where":[{"prop":"n","op":">","val":3}]})));
        assert!(!matches_query(&o, &json!({"from":"b:1"})));
        assert!(matches_query(&o, &json!({"where":[{"prop":"name","op":"%","val":"he"}]})));
    }
}

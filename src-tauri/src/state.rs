//! Shared state: the loaded app, the running session, logs and the queues
//! that feed the injected bridge in the TV window.

use crate::ipk::PackageInfo;
use crate::luna::{Mocks, Rules};
use crate::profiles::DeviceProfile;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: u64,
    pub ts: u64,
    /// debug | info | warn | error
    pub level: String,
    /// console | luna | network | system | engine | lint
    pub source: String,
    pub message: String,
    pub version: String,
    pub profile: String,
    pub app_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Chromium executable chosen by the user, keyed by Chromium major.
    #[serde(default)]
    pub engine_paths: HashMap<String, String>,
    /// Scale of the TV window (0.5 = 1920x1080 page in a 960x540 window).
    #[serde(default = "default_scale")]
    pub scale: f64,
}

fn default_scale() -> f64 {
    0.5
}

/// One run of an app in a given version/profile.
#[derive(Debug, Clone)]
pub struct Session {
    pub token: String,
    pub app_id: String,
    pub app_dir: PathBuf,
    pub main: String,
    pub appinfo: Value,
    pub version_id: String,
    pub profile: DeviceProfile,
    pub launch_params: Value,
    pub debug_port: u16,
    pub engine_path: PathBuf,
    pub user_data_dir: PathBuf,
}

/// A message waiting for the bridge (subscription update, key press, reload).
#[derive(Debug, Clone, Serialize)]
pub struct BridgeEvent {
    pub seq: u64,
    #[serde(flatten)]
    pub body: Value,
}

pub struct Lab {
    pub app: AppHandle,
    pub data_dir: PathBuf,
    pub server_port: Mutex<u16>,
    pub package: Mutex<Option<PackageInfo>>,
    pub session: Mutex<Option<Session>>,
    pub child: tokio::sync::Mutex<Option<tokio::process::Child>>,
    pub rules: Mutex<Rules>,
    pub mocks: Mutex<Mocks>,
    pub settings: Mutex<Settings>,
    /// Simulated TV state that Luna calls read and change (volume, db8...).
    pub tv: Mutex<crate::luna::TvState>,
    pub events: Mutex<VecDeque<BridgeEvent>>,
    pub events_notify: Notify,
    /// Active subscriptions: (bridge instance, uri) for re-sending updates.
    pub subscriptions: Mutex<Vec<crate::luna::Subscription>>,
    /// Node.js process running the app's own JS services.
    pub service_host: tokio::sync::Mutex<Option<tokio::process::Child>>,
    pub service_port: Mutex<u16>,
    pub service_ids: Mutex<Vec<String>>,
    /// Optional JSON-lines copy of every log entry (--log-file).
    pub log_file: Mutex<Option<std::fs::File>>,
    seq: AtomicU64,
    log_seq: AtomicU64,
}

impl Lab {
    pub fn new(app: AppHandle, data_dir: PathBuf) -> Self {
        let rules = crate::luna::load_rules(&data_dir);
        let mocks = crate::luna::load_mocks(&data_dir);
        let settings = load_settings(&data_dir);
        Lab {
            app,
            data_dir,
            server_port: Mutex::new(0),
            package: Mutex::new(None),
            session: Mutex::new(None),
            child: tokio::sync::Mutex::new(None),
            rules: Mutex::new(rules),
            mocks: Mutex::new(mocks),
            settings: Mutex::new(settings),
            tv: Mutex::new(crate::luna::TvState::default()),
            events: Mutex::new(VecDeque::new()),
            events_notify: Notify::new(),
            subscriptions: Mutex::new(Vec::new()),
            log_file: Mutex::new(None),
            service_host: tokio::sync::Mutex::new(None),
            service_port: Mutex::new(0),
            service_ids: Mutex::new(Vec::new()),
            seq: AtomicU64::new(1),
            log_seq: AtomicU64::new(1),
        }
    }

    pub fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::SeqCst)
    }

    /// Queues an event for the bridge running in the TV window.
    pub fn push_event(&self, body: Value) {
        let seq = self.next_seq();
        let mut q = self.events.lock().unwrap();
        q.push_back(BridgeEvent { seq, body });
        while q.len() > 500 {
            q.pop_front();
        }
        drop(q);
        self.events_notify.notify_waiters();
    }

    pub fn events_after(&self, since: u64) -> Vec<BridgeEvent> {
        self.events.lock().unwrap().iter().filter(|e| e.seq > since).cloned().collect()
    }

    /// Records a log entry and forwards it to the UI.
    pub fn log(&self, level: &str, source: &str, message: impl Into<String>, data: Option<Value>) {
        let (version, profile, app_id) = match &*self.session.lock().unwrap() {
            Some(s) => (s.version_id.clone(), s.profile.key().to_string(), s.app_id.clone()),
            None => (String::new(), String::new(), String::new()),
        };
        let entry = LogEntry {
            id: self.log_seq.fetch_add(1, Ordering::SeqCst),
            ts: now_ms(),
            level: level.to_string(),
            source: source.to_string(),
            message: message.into(),
            version,
            profile,
            app_id,
            data,
        };
        if let Some(f) = self.log_file.lock().unwrap().as_mut() {
            use std::io::Write;
            if let Ok(line) = serde_json::to_string(&entry) {
                let _ = writeln!(f, "{line}");
            }
        }
        let _ = self.app.emit("lab://log", &entry);
    }

    pub fn save_settings(&self) {
        let s = self.settings.lock().unwrap().clone();
        let _ = std::fs::create_dir_all(&self.data_dir);
        let _ = std::fs::write(self.data_dir.join("settings.json"), serde_json::to_vec_pretty(&s).unwrap_or_default());
    }
}

fn load_settings(dir: &std::path::Path) -> Settings {
    std::fs::read(dir.join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Settings { engine_paths: HashMap::new(), scale: default_scale() })
}

//! webOS TV version profiles and device (permission) profiles.
//!
//! Engine data comes from LG's "Web API and Web Engine" specification page
//! (webostv.developer.lge.com/develop/specifications/web-api-and-web-engine).
//! Chromium branch positions are only a fallback: at runtime the app asks
//! chromiumdash for the exact position of each milestone.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebosVersion {
    /// Stable id used by the UI and in logs, e.g. "5", "22", "26".
    pub id: &'static str,
    pub label: &'static str,
    pub model_years: &'static str,
    /// Human readable engine, e.g. "Chromium 68".
    pub engine: &'static str,
    /// Chromium major version, `None` for the WebKit based 1.x/2.x.
    pub chromium: Option<u32>,
    /// Approximate Chromium equivalent used by the compatibility scanner.
    pub compat_chrome: u32,
    /// Highest ECMAScript syntax level that parses on this engine.
    pub es_level: &'static str,
    /// Value reported as platformVersion by PalmSystem.deviceInfo.
    pub platform_version: &'static str,
    /// Chromium build number (third part of the version string).
    pub chromium_build: u32,
    /// Fallback main-branch position of the milestone (approximate).
    pub fallback_position: u64,
    /// Whether ACG (requiredACG) is enforced when declared.
    pub acg: AcgMode,
    pub notes: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AcgMode {
    /// webOS TV 25 and lower: ACG does not exist.
    None,
    /// webOS TV 26: enforced only if the app declares requiredACG.
    Optional,
}

pub const VERSIONS: &[WebosVersion] = &[
    WebosVersion { id: "1", label: "webOS TV 1.x", model_years: "2014", engine: "WebKit 537.41", chromium: None, compat_chrome: 30, es_level: "ES5", platform_version: "1.4.0", chromium_build: 0, fallback_position: 0, acg: AcgMode::None, notes: "WebKit engine: cannot be launched here, only scanned for compatibility." },
    WebosVersion { id: "2", label: "webOS TV 2.x", model_years: "2015", engine: "WebKit 538.2", chromium: None, compat_chrome: 30, es_level: "ES5", platform_version: "2.2.3", chromium_build: 0, fallback_position: 0, acg: AcgMode::None, notes: "WebKit engine: cannot be launched here, only scanned for compatibility." },
    WebosVersion { id: "3", label: "webOS TV 3.x", model_years: "2016-2017", engine: "Chromium 38", chromium: Some(38), compat_chrome: 38, es_level: "ES5", platform_version: "3.9.0", chromium_build: 2125, fallback_position: 290000, acg: AcgMode::None, notes: "Only ES5 parses; newer syntax leaves a blank screen." },
    WebosVersion { id: "4", label: "webOS TV 4.x", model_years: "2018-2019", engine: "Chromium 53", chromium: Some(53), compat_chrome: 53, es_level: "ES2016", platform_version: "4.4.2", chromium_build: 2785, fallback_position: 403382, acg: AcgMode::None, notes: "" },
    WebosVersion { id: "5", label: "webOS TV 5.x", model_years: "2020", engine: "Chromium 68", chromium: Some(68), compat_chrome: 68, es_level: "ES2018", platform_version: "5.5.0", chromium_build: 3440, fallback_position: 550428, acg: AcgMode::None, notes: "" },
    WebosVersion { id: "6", label: "webOS TV 6.x", model_years: "2021", engine: "Chromium 79", chromium: Some(79), compat_chrome: 79, es_level: "ES2019", platform_version: "6.3.0", chromium_build: 3945, fallback_position: 706915, acg: AcgMode::None, notes: "" },
    WebosVersion { id: "22", label: "webOS TV 22", model_years: "2022", engine: "Chromium 87", chromium: Some(87), compat_chrome: 87, es_level: "ES2020", platform_version: "7.3.0", chromium_build: 4280, fallback_position: 812852, acg: AcgMode::None, notes: "webOSSystem replaces PalmSystem (both exist)." },
    WebosVersion { id: "23", label: "webOS TV 23", model_years: "2023", engine: "Chromium 94", chromium: Some(94), compat_chrome: 94, es_level: "ES2021", platform_version: "8.3.0", chromium_build: 4606, fallback_position: 911515, acg: AcgMode::None, notes: "" },
    WebosVersion { id: "24", label: "webOS TV 24", model_years: "2024", engine: "Chromium 108", chromium: Some(108), compat_chrome: 108, es_level: "ES2022", platform_version: "9.2.0", chromium_build: 5359, fallback_position: 1058933, acg: AcgMode::None, notes: "" },
    WebosVersion { id: "25", label: "webOS TV 25", model_years: "2025", engine: "Chromium 120", chromium: Some(120), compat_chrome: 120, es_level: "ES2023", platform_version: "10.1.0", chromium_build: 6099, fallback_position: 1217362, acg: AcgMode::None, notes: "" },
    WebosVersion { id: "26", label: "webOS TV 26", model_years: "2026", engine: "Chromium 132", chromium: Some(132), compat_chrome: 132, es_level: "ES2024", platform_version: "11.0.0", chromium_build: 6834, fallback_position: 1381561, acg: AcgMode::Optional, notes: "ACG is enforced when requiredACG is declared; it becomes mandatory on webOS TV 27." },
];

pub fn version(id: &str) -> Option<&'static WebosVersion> {
    VERSIONS.iter().find(|v| v.id == id)
}

impl WebosVersion {
    pub fn user_agent(&self) -> String {
        match self.chromium {
            Some(major) => format!(
                "Mozilla/5.0 (Web0S; Linux/SmartTV) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.{}.0 Safari/537.36 WebAppManager",
                self.chromium_build
            ),
            None => "Mozilla/5.0 (Web0S; Linux/SmartTV) AppleWebKit/537.41 (KHTML, like Gecko) Large Screen WebAppManager Safari/537.41".to_string(),
        }
    }

    pub fn major_number(&self) -> u32 {
        self.platform_version
            .split('.')
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    }

    pub fn is_at_least(&self, id: &str) -> bool {
        let rank = |x: &str| VERSIONS.iter().position(|v| v.id == x).unwrap_or(0);
        rank(self.id) >= rank(id)
    }
}

/// How the simulated TV is set up. This drives the permission matrix.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum DeviceProfile {
    /// Store (Content Store) install on a normal TV.
    Retail,
    /// LG Developer Mode app installed, apps sideloaded with ares-install.
    Devmode,
    /// Rooted TV with Homebrew Channel (elevated services, hbchannel service).
    Root,
}

impl DeviceProfile {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "retail" => Some(Self::Retail),
            "devmode" => Some(Self::Devmode),
            "root" => Some(Self::Root),
            _ => None,
        }
    }

    pub fn key(&self) -> &'static str {
        match self {
            Self::Retail => "retail",
            Self::Devmode => "devmode",
            Self::Root => "root",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProfileInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

pub const DEVICE_PROFILES: &[DeviceProfileInfo] = &[
    DeviceProfileInfo { id: "retail", label: "Retail (store install)", description: "A normal TV. Private Luna APIs are denied and the Homebrew Channel service does not exist." },
    DeviceProfileInfo { id: "devmode", label: "Developer Mode", description: "Developer Mode app with sideloaded apps. Same API rules as retail; apps run jailed." },
    DeviceProfileInfo { id: "root", label: "Rooted (Homebrew Channel)", description: "Rooted TV with Homebrew Channel. Elevated services and org.webosbrew.hbchannel.service are available." },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_agent_contains_chrome_major() {
        let v = version("5").unwrap();
        assert!(v.user_agent().contains("Chrome/68.0.3440.0"));
        assert!(version("1").unwrap().user_agent().contains("537.41"));
    }

    #[test]
    fn ordering() {
        assert!(version("26").unwrap().is_at_least("22"));
        assert!(!version("4").unwrap().is_at_least("22"));
        assert_eq!(version("22").unwrap().major_number(), 7);
    }
}

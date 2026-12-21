//! Reading webOS .ipk packages (ar archive with control.tar.gz and
//! data.tar.gz) and unpacked app folders.

use anyhow::{anyhow, bail, Context, Result};
use flate2::read::GzDecoder;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageInfo {
    /// Where the package was read from.
    pub source: String,
    /// Fields of the opkg control file (Package, Version, Architecture...).
    pub control: BTreeMap<String, String>,
    /// Folder the package was unpacked to.
    pub root: String,
    pub apps: Vec<AppEntry>,
    pub services: Vec<ServiceEntry>,
    pub binaries: Vec<crate::elf::ElfReport>,
    pub file_count: usize,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppEntry {
    pub id: String,
    pub title: String,
    pub version: String,
    pub app_type: String,
    pub main: String,
    /// Absolute folder of the app (where appinfo.json lives).
    pub dir: String,
    pub appinfo: Value,
    pub lint: Vec<LintItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceEntry {
    pub id: String,
    pub dir: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LintItem {
    pub level: String,
    pub message: String,
    /// Version id from which this item applies, if version dependent.
    pub from_version: Option<String>,
}

/// Minimal reader for the Unix `ar` format used by .ipk/.deb files.
pub fn read_ar(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    if !bytes.starts_with(b"!<arch>\n") {
        bail!("not an ipk: missing ar header");
    }
    let mut out = Vec::new();
    let mut pos = 8;
    while pos + 60 <= bytes.len() {
        let header = &bytes[pos..pos + 60];
        let name = String::from_utf8_lossy(&header[0..16]).trim().trim_end_matches('/').to_string();
        let size: usize = String::from_utf8_lossy(&header[48..58])
            .trim()
            .parse()
            .context("bad ar member size")?;
        let start = pos + 60;
        let end = start.checked_add(size).filter(|e| *e <= bytes.len()).ok_or_else(|| anyhow!("truncated ar member {name}"))?;
        out.push((name, bytes[start..end].to_vec()));
        pos = end + (size % 2);
    }
    Ok(out)
}

fn open_tar(name: &str, data: Vec<u8>) -> Result<Box<dyn Read>> {
    if name.ends_with(".gz") {
        Ok(Box::new(GzDecoder::new(Cursor::new(data))))
    } else if name.ends_with(".tar") {
        Ok(Box::new(Cursor::new(data)))
    } else {
        bail!("unsupported compression in {name} (only .tar.gz and .tar are supported)")
    }
}

/// Unpacks an .ipk into `dest` (which is wiped first) and analyses it.
pub fn unpack_ipk(ipk: &Path, dest: &Path) -> Result<PackageInfo> {
    let bytes = fs::read(ipk).with_context(|| format!("reading {}", ipk.display()))?;
    let members = read_ar(&bytes)?;
    if dest.exists() {
        fs::remove_dir_all(dest).ok();
    }
    fs::create_dir_all(dest)?;

    let mut control = BTreeMap::new();
    let mut have_data = false;
    for (name, data) in members {
        if name.starts_with("control.tar") {
            let mut archive = tar::Archive::new(open_tar(&name, data)?);
            for entry in archive.entries()? {
                let mut entry = entry?;
                let path = entry.path()?.to_string_lossy().to_string();
                if path.trim_start_matches("./") == "control" {
                    let mut text = String::new();
                    entry.read_to_string(&mut text)?;
                    control = parse_control(&text);
                }
            }
        } else if name.starts_with("data.tar") {
            let mut archive = tar::Archive::new(open_tar(&name, data)?);
            archive.set_preserve_permissions(false);
            for entry in archive.entries()? {
                let mut entry = entry?;
                // unpack_in refuses paths that escape `dest`.
                entry.unpack_in(dest)?;
            }
            have_data = true;
        }
    }
    if !have_data {
        bail!("ipk has no data.tar member");
    }
    analyse(ipk.display().to_string(), control, dest)
}

pub fn parse_control(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut last: Option<String> = None;
    for line in text.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(k) = &last {
                if let Some(v) = map.get_mut(k) {
                    let v: &mut String = v;
                    v.push('\n');
                    v.push_str(line.trim());
                }
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            map.insert(k.trim().to_string(), v.trim().to_string());
            last = Some(k.trim().to_string());
        }
    }
    map
}

/// Analyses an unpacked package or a plain app folder.
pub fn analyse(source: String, control: BTreeMap<String, String>, root: &Path) -> Result<PackageInfo> {
    let mut apps = Vec::new();
    let mut services = Vec::new();
    let mut binaries = Vec::new();
    let mut file_count = 0usize;
    let mut total_bytes = 0u64;

    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = fs::read_dir(&dir) else { continue };
        for entry in read.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            file_count += 1;
            total_bytes += meta.len();
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if name == "appinfo.json" {
                if let Ok(app) = read_app(&path) {
                    apps.push(app);
                }
            } else if name == "services.json" || (name == "package.json" && path.components().any(|c| c.as_os_str() == "services")) {
                let dir = path.parent().unwrap_or(root);
                services.push(ServiceEntry {
                    id: read_service_id(&path).unwrap_or_else(|| dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
                    dir: dir.display().to_string(),
                    kind: if name == "package.json" { "js-service".into() } else { "service".into() },
                });
            }
            if meta.len() >= 52 && binaries.len() < 200 {
                if let Some(report) = crate::elf::inspect(&path, root) {
                    binaries.push(report);
                }
            }
        }
    }
    apps.sort_by(|a, b| a.id.cmp(&b.id));
    services.sort_by(|a, b| a.id.cmp(&b.id));
    services.dedup_by(|a, b| {
        if a.dir == b.dir {
            if a.kind == "js-service" {
                b.kind = a.kind.clone();
            }
            true
        } else {
            false
        }
    });

    Ok(PackageInfo {
        source,
        control,
        root: root.display().to_string(),
        apps,
        services,
        binaries,
        file_count,
        total_bytes,
    })
}

fn read_service_id(path: &Path) -> Option<String> {
    let v: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    v.get("id").or_else(|| v.get("name")).and_then(|x| x.as_str()).map(String::from)
}

fn read_app(path: &Path) -> Result<AppEntry> {
    let text = fs::read_to_string(path)?;
    // Some appinfo files carry comments or trailing commas; try strictly first.
    let appinfo: Value = serde_json::from_str(&text).or_else(|_| serde_json::from_str(&strip_json_comments(&text)))?;
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let s = |k: &str| appinfo.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let lint = lint_appinfo(&appinfo, &dir);
    Ok(AppEntry {
        id: s("id"),
        title: s("title"),
        version: s("version"),
        app_type: if s("type").is_empty() { "web".into() } else { s("type") },
        main: s("main"),
        dir: dir.display().to_string(),
        appinfo,
        lint,
    })
}

fn strip_json_comments(text: &str) -> String {
    text.lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn lint_appinfo(appinfo: &Value, dir: &Path) -> Vec<LintItem> {
    let mut out = Vec::new();
    let mut push = |level: &str, msg: String, from: Option<&str>| {
        out.push(LintItem { level: level.into(), message: msg, from_version: from.map(String::from) })
    };
    let s = |k: &str| appinfo.get(k).and_then(|v| v.as_str());

    for key in ["id", "version", "vendor", "type", "main", "title", "icon"] {
        if s(key).map(|v| v.is_empty()).unwrap_or(true) {
            push("error", format!("appinfo.json is missing required field \"{key}\""), None);
        }
    }
    if let Some(id) = s("id") {
        let ok = !id.is_empty()
            && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-' || c == '+')
            && !id.starts_with("com.palm.") && !id.starts_with("com.webos.") && !id.starts_with("com.lge.");
        if !ok {
            push("warn", format!("app id \"{id}\" should be lowercase reverse-domain and must not start with com.palm/com.webos/com.lge"), None);
        }
    }
    if let Some(v) = s("version") {
        let parts: Vec<_> = v.split('.').collect();
        if parts.len() != 3 || parts.iter().any(|p| p.parse::<u32>().is_err()) {
            push("warn", format!("version \"{v}\" should be MAJOR.MINOR.PATCH with numbers only"), None);
        }
    }
    let app_type = s("type").unwrap_or("web");
    if app_type == "web" {
        if let Some(main) = s("main") {
            if !main.starts_with("http") && !dir.join(main).exists() {
                push("error", format!("main entry \"{main}\" does not exist in the package"), None);
            }
        }
    }
    for icon_key in ["icon", "largeIcon"] {
        if let Some(icon) = s(icon_key) {
            if !dir.join(icon).exists() {
                push("warn", format!("{icon_key} \"{icon}\" does not exist in the package"), None);
            }
        } else if icon_key == "largeIcon" {
            push("info", "largeIcon is not set (recommended for the launcher)".into(), None);
        }
    }
    match appinfo.get("requiredACG") {
        None => push(
            "warn",
            "requiredACG is not declared. It is enforced on webOS TV 26 when present and required from webOS TV 27.".into(),
            Some("26"),
        ),
        Some(Value::Array(_)) => {}
        Some(_) => push("error", "requiredACG must be an array of group names".into(), Some("26")),
    }
    if appinfo.get("disableBackHistoryAPI").and_then(|v| v.as_bool()) == Some(true) {
        push("info", "disableBackHistoryAPI is true: the app must handle the Back key (461) itself".into(), None);
    }
    if app_type == "native" {
        push("info", "native app: it cannot run on a PC. The binary report shows its architecture and libraries.".into(), None);
    }
    out
}

/// Opens a folder that contains appinfo.json (or packages in subfolders).
pub fn open_folder(dir: &Path) -> Result<PackageInfo> {
    if !dir.is_dir() {
        bail!("{} is not a folder", dir.display());
    }
    let info = analyse(dir.display().to_string(), BTreeMap::new(), dir)?;
    if info.apps.is_empty() {
        bail!("no appinfo.json found in {}", dir.display());
    }
    Ok(info)
}

/// Collects the script sources of an app for the compatibility scanner.
pub fn collect_scripts(app_dir: &Path, limit_bytes: u64) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = vec![app_dir.to_path_buf()];
    let mut budget = limit_bytes;
    while let Some(dir) = stack.pop() {
        let Ok(read) = fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = read.flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !matches!(ext.as_str(), "js" | "mjs" | "html" | "htm") {
                continue;
            }
            let Ok(meta) = fs::metadata(&path) else { continue };
            if meta.len() > budget {
                continue;
            }
            if let Ok(text) = fs::read_to_string(&path) {
                budget -= meta.len();
                let rel = path.strip_prefix(app_dir).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                out.push((rel, text));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use std::io::Write;

    fn tar_gz(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        for (name, data) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, name, *data).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    fn ar(members: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut out = b"!<arch>\n".to_vec();
        for (name, data) in members {
            write!(out, "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", format!("{name}/"), 0, 0, 0, 100644, data.len()).unwrap();
            out.extend_from_slice(data);
            if data.len() % 2 == 1 {
                out.push(b'\n');
            }
        }
        out
    }

    #[test]
    fn unpacks_a_minimal_ipk() {
        let appinfo = br#"{"id":"com.example.hello","version":"1.0.0","vendor":"me","type":"web","main":"index.html","title":"Hello","icon":"icon.png"}"#;
        let control = tar_gz(&[("./control", b"Package: com.example.hello\nVersion: 1.0.0\nArchitecture: all\n")]);
        let data = tar_gz(&[
            ("./usr/palm/applications/com.example.hello/appinfo.json", appinfo),
            ("./usr/palm/applications/com.example.hello/index.html", b"<html><body>hi</body></html>"),
            ("./usr/palm/applications/com.example.hello/icon.png", b"png"),
        ]);
        let ipk = ar(&[("debian-binary", b"2.0\n".to_vec()), ("control.tar.gz", control), ("data.tar.gz", data)]);

        let tmp = tempfile::tempdir().unwrap();
        let ipk_path = tmp.path().join("hello.ipk");
        fs::write(&ipk_path, ipk).unwrap();
        let info = unpack_ipk(&ipk_path, &tmp.path().join("out")).unwrap();
        assert_eq!(info.control.get("Package").unwrap(), "com.example.hello");
        assert_eq!(info.apps.len(), 1);
        let app = &info.apps[0];
        assert_eq!(app.id, "com.example.hello");
        assert!(app.lint.iter().all(|l| l.level != "error"), "{:?}", app.lint);
        assert!(app.lint.iter().any(|l| l.message.contains("requiredACG")));
    }

    #[test]
    fn rejects_non_ar() {
        assert!(read_ar(b"PK\x03\x04").is_err());
    }
}

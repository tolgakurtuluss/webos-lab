//! Static inspection of native binaries shipped in an .ipk.
//!
//! Native webOS apps are ARM binaries that cannot run on a PC. What we can do
//! is tell the developer which architecture each binary targets and which
//! shared libraries it expects the TV to provide.

use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElfReport {
    pub path: String,
    pub arch: String,
    pub bits: u8,
    pub kind: String,
    pub interpreter: Option<String>,
    pub needed: Vec<String>,
    /// Libraries that are not part of the usual webOS system image and so
    /// most likely have to be bundled with the app.
    pub likely_bundled: Vec<String>,
    pub warnings: Vec<String>,
}

/// Libraries that a webOS TV system image normally provides. This list is a
/// heuristic, not a per-firmware manifest.
const SYSTEM_LIBS: &[&str] = &[
    "libc.so", "libm.so", "libdl.so", "libpthread.so", "librt.so", "libgcc_s.so", "libstdc++.so",
    "ld-linux", "libz.so", "libEGL.so", "libGLESv2.so", "libwayland-client.so", "libwayland-egl.so",
    "libwayland-cursor.so", "libxkbcommon.so", "libpulse.so", "libpulse-simple.so", "libasound.so",
    "libglib-2.0.so", "libgobject-2.0.so", "libgio-2.0.so", "libgthread-2.0.so", "libpbnjson_c.so",
    "libpbnjson_cpp.so", "libluna-service2.so", "libPmLogLib.so", "libSDL2-2.0.so", "libcurl.so",
    "libssl.so", "libcrypto.so", "libexpat.so", "libfreetype.so", "libpng16.so", "libjpeg.so",
    "libfontconfig.so", "libgstreamer-1.0.so", "libgstapp-1.0.so", "libgstbase-1.0.so", "libdbus-1.so",
    "libudev.so", "libuuid.so", "libatomic.so",
];

pub fn inspect(path: &Path, root: &Path) -> Option<ElfReport> {
    let mut magic = [0u8; 4];
    fs::File::open(path).ok()?.read_exact(&mut magic).ok()?;
    if &magic != b"\x7fELF" {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let elf = match goblin::elf::Elf::parse(&bytes) {
        Ok(e) => e,
        Err(e) => {
            return Some(ElfReport {
                path: rel,
                arch: "unknown".into(),
                bits: 0,
                kind: "unparsable".into(),
                interpreter: None,
                needed: vec![],
                likely_bundled: vec![],
                warnings: vec![format!("could not parse ELF: {e}")],
            })
        }
    };
    use goblin::elf::header::*;
    let arch = match elf.header.e_machine {
        EM_ARM => "arm (32-bit)",
        EM_AARCH64 => "aarch64",
        EM_386 => "x86",
        EM_X86_64 => "x86_64",
        EM_MIPS => "mips",
        _ => "other",
    }
    .to_string();
    let kind = match elf.header.e_type {
        ET_EXEC => "executable",
        ET_DYN => {
            if elf.interpreter.is_some() {
                "executable (PIE)"
            } else {
                "shared library"
            }
        }
        ET_REL => "object file",
        _ => "other",
    }
    .to_string();
    let needed: Vec<String> = elf.libraries.iter().map(|s| s.to_string()).collect();

    // Libraries shipped inside the package itself.
    let bundled_here: Vec<String> = walk_names(root);
    let likely_bundled: Vec<String> = needed
        .iter()
        .filter(|lib| !SYSTEM_LIBS.iter().any(|s| lib.starts_with(s)))
        .filter(|lib| !bundled_here.iter().any(|b| b == *lib))
        .cloned()
        .collect();

    let mut warnings = Vec::new();
    if matches!(elf.header.e_machine, EM_386 | EM_X86_64) {
        warnings.push("this is a PC (x86) binary; webOS TVs run ARM".into());
    }
    if elf.header.e_machine == EM_AARCH64 {
        warnings.push("64-bit ARM: many webOS TVs run a 32-bit (armv7) userland even on 64-bit chips; check your target".into());
    }
    if !likely_bundled.is_empty() {
        warnings.push(format!(
            "{} needed librar{} not in the usual webOS image and not found in the package",
            likely_bundled.len(),
            if likely_bundled.len() == 1 { "y is" } else { "ies are" }
        ));
    }

    Some(ElfReport {
        path: rel,
        bits: if elf.is_64 { 64 } else { 32 },
        arch,
        kind,
        interpreter: elf.interpreter.map(String::from),
        needed,
        likely_bundled,
        warnings,
    })
}

fn walk_names(root: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = fs::read_dir(&dir) else { continue };
        for e in read.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Some(n) = p.file_name() {
                names.push(n.to_string_lossy().to_string());
            }
        }
    }
    names
}

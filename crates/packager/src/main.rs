//! Builds the Termkyn AppImage: a squashfs file system with the executable, its `.desktop` and
//! its icon, appended to the official AppImage runtime (type2-runtime).
//!
//! Usage: `packager <executable> <runtime> <output.AppImage>` (called by `scripts/package.sh`,
//! which downloads the runtime). Both have to be for the same processor, and the runtime has to
//! be one of those below.

use backhand::compression::Compressor;
use backhand::{FilesystemCompressor, FilesystemWriter, NodeHeader};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use std::path::Path;
use std::process::ExitCode;
use termkyn_core::desktop::{self, ID};

/// type2-runtime, version 20251108: x86_64 and aarch64.
const RUNTIMES: [&str; 2] = [
    "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d",
    "00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444",
];

/// The licenses of what goes inside.
const DOCS: [(&str, &str); 2] = [
    ("LICENSE", include_str!("../../../LICENSE")),
    ("THIRD-PARTY-LICENSES.md", include_str!("../../../THIRD-PARTY-LICENSES.md")),
];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Builds the squashfs in memory.
fn squashfs(bin: &[u8], mtime: u32) -> Result<Vec<u8>, String> {
    let e = |err: backhand::BackhandError| err.to_string();
    let node = |mode: u16| NodeHeader { permissions: mode, uid: 0, gid: 0, mtime };
    let (dir, file, exe) = (node(0o755), node(0o644), node(0o755));
    let menu = desktop::entry("termkyn");
    let (menu_file, icon_file) = (format!("{ID}.desktop"), format!("{ID}.svg"));
    let icon = termkyn_core::glyphs::LOGO.as_bytes();
    let mut fs = FilesystemWriter::default();
    fs.set_compressor(FilesystemCompressor::new(Compressor::Gzip, None).map_err(e)?);
    fs.set_time(mtime);
    fs.set_root_mode(0o755);
    fs.set_root_uid(0);
    fs.set_root_gid(0);
    for d in ["usr/bin", "usr/share/applications", "usr/share/icons/hicolor/scalable/apps", "usr/share/doc/termkyn"] {
        fs.push_dir_all(d, dir).map_err(e)?;
    }
    fs.push_file(Cursor::new(bin), "usr/bin/termkyn", exe).map_err(e)?;
    fs.push_symlink("usr/bin/termkyn", "AppRun", exe).map_err(e)?;
    for d in ["", "usr/share/applications/"] {
        fs.push_file(Cursor::new(menu.as_bytes()), format!("{d}{menu_file}"), file).map_err(e)?;
    }
    for d in ["", "usr/share/icons/hicolor/scalable/apps/"] {
        fs.push_file(Cursor::new(icon), format!("{d}{icon_file}"), file).map_err(e)?;
    }
    fs.push_symlink(&icon_file, ".DirIcon", file).map_err(e)?;
    for (name, text) in DOCS {
        fs.push_file(Cursor::new(text.as_bytes()), format!("usr/share/doc/termkyn/{name}"), file).map_err(e)?;
    }
    let mut out = Cursor::new(Vec::new());
    fs.write(&mut out).map_err(e)?;
    Ok(out.into_inner())
}

/// Which processor an executable is for.
fn machine(elf: &[u8]) -> Option<u16> {
    (elf.starts_with(b"\x7fELF") && elf.len() > 20).then(|| u16::from_le_bytes([elf[18], elf[19]]))
}

fn build(bin_path: &Path, runtime_path: &Path, out_path: &Path) -> Result<(), String> {
    let read = |p: &Path| std::fs::read(p).map_err(|e| format!("could not read {}: {e}", p.display()));
    let (runtime, bin) = (read(runtime_path)?, read(bin_path)?);
    let sum = hex(&Sha256::digest(&runtime));
    if !RUNTIMES.contains(&sum.as_str()) {
        return Err(format!("the runtime is none of the expected ones: SHA-256 {sum}"));
    }
    if machine(&bin).is_none() || machine(&bin) != machine(&runtime) {
        return Err(format!("{} is not an executable for the same architecture as the runtime", bin_path.display()));
    }
    // Fixed date (or SOURCE_DATE_EPOCH) so that two identical builds give the same file.
    let mtime = std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|v| v.parse().ok()).unwrap_or(1_767_225_600);
    let mut image = runtime;
    image.extend_from_slice(&squashfs(&bin, mtime)?);
    std::fs::write(out_path, &image).map_err(|e| format!("could not write {}: {e}", out_path.display()))?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(out_path, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    println!("{} ({:.1} MB)\nSHA-256: {}", out_path.display(), image.len() as f64 / 1e6, hex(&Sha256::digest(&image)));
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [bin, runtime, out] = args.as_slice() else {
        eprintln!("usage: packager <executable> <runtime> <output.AppImage>");
        return ExitCode::from(2);
    };
    match build(Path::new(bin), Path::new(runtime), Path::new(out)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("packager: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use backhand::{FilesystemReader, InnerNode};

    #[test]
    fn everything_is_inside() {
        let data = squashfs(b"\x7fELF test", 0).unwrap();
        let fs = FilesystemReader::from_reader(Cursor::new(data)).unwrap();
        let mut paths = Vec::new();
        for node in fs.files() {
            let p = node.fullpath.to_string_lossy().into_owned();
            if p == "/AppRun" {
                assert!(matches!(&node.inner, InnerNode::Symlink(s) if s.link == Path::new("usr/bin/termkyn")));
            }
            if p == "/usr/bin/termkyn" {
                assert_eq!(node.header.permissions, 0o755);
            }
            paths.push(p);
        }
        let want = [
            "/AppRun",
            "/com.axiokyn.Termkyn.desktop",
            "/com.axiokyn.Termkyn.svg",
            "/.DirIcon",
            "/usr/bin/termkyn",
            "/usr/share/doc/termkyn/THIRD-PARTY-LICENSES.md",
        ];
        for w in want {
            assert!(paths.iter().any(|p| p == w), "missing {w}: {paths:?}");
        }
    }

    #[test]
    fn architecture() {
        let mut elf = b"\x7fELF".to_vec();
        elf.resize(64, 0);
        elf[18] = 0x3e;
        assert_eq!(machine(&elf), Some(0x3e));
        assert_eq!(machine(b"hello"), None);
    }
}

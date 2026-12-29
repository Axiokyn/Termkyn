//! Builds the Termkyn AppImage: a squashfs file system with the executable, its `.desktop` and
//! its icon, appended to the official AppImage runtime (type2-runtime).
//!
//! Usage: `packager <executable> <runtime> <output.AppImage>` (called by `scripts/package.sh`,
//! which downloads the runtime). Both have to be for the same processor, and the runtime has to
//! be one of those below.
//!
//! `packager <executable> <folder>` leaves the same files in a folder: `scripts/flatpak.sh` makes
//! the Flatpak with them.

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

/// How the stores present it.
const METAINFO: &str = include_str!("../data/metainfo.xml");

/// What the packages carry, from where they are installed, and whether it is run.
fn files(bin: &[u8]) -> Vec<(String, Vec<u8>, bool)> {
    let mut v = vec![
        ("bin/termkyn".into(), bin.to_vec(), true),
        (format!("share/applications/{ID}.desktop"), desktop::entry("termkyn").into_bytes(), false),
        (format!("share/icons/hicolor/scalable/apps/{ID}.svg"), termkyn_core::glyphs::LOGO.into(), false),
        (format!("share/metainfo/{ID}.metainfo.xml"), METAINFO.into(), false),
    ];
    v.extend(DOCS.map(|(name, text)| (format!("share/doc/termkyn/{name}"), text.into(), false)));
    v
}

/// Builds the squashfs in memory.
fn squashfs(bin: &[u8], mtime: u32) -> Result<Vec<u8>, String> {
    let e = |err: backhand::BackhandError| err.to_string();
    let node = |mode: u16| NodeHeader { permissions: mode, uid: 0, gid: 0, mtime };
    let (dir, file, exe) = (node(0o755), node(0o644), node(0o755));
    let mut fs = FilesystemWriter::default();
    fs.set_compressor(FilesystemCompressor::new(Compressor::Gzip, None).map_err(e)?);
    fs.set_time(mtime);
    fs.set_root_mode(0o755);
    fs.set_root_uid(0);
    fs.set_root_gid(0);
    for (path, data, run) in files(bin) {
        let path = Path::new("usr").join(path);
        fs.push_dir_all(path.parent().unwrap_or(&path), dir).map_err(e)?;
        fs.push_file(Cursor::new(data), path, if run { exe } else { file }).map_err(e)?;
    }
    // What the format looks for at the root.
    let (menu, icon) = (format!("{ID}.desktop"), format!("{ID}.svg"));
    fs.push_symlink("usr/bin/termkyn", "AppRun", exe).map_err(e)?;
    fs.push_file(Cursor::new(desktop::entry("termkyn")), menu, file).map_err(e)?;
    fs.push_file(Cursor::new(termkyn_core::glyphs::LOGO), &icon, file).map_err(e)?;
    fs.push_symlink(&icon, ".DirIcon", file).map_err(e)?;
    let mut out = Cursor::new(Vec::new());
    fs.write(&mut out).map_err(e)?;
    Ok(out.into_inner())
}

/// Leaves the files in a folder, for `scripts/flatpak.sh`.
fn folder(bin_path: &Path, out: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let bin = std::fs::read(bin_path).map_err(|e| format!("could not read {}: {e}", bin_path.display()))?;
    for (path, data, run) in files(&bin) {
        let path = out.join(path);
        let write = || {
            std::fs::create_dir_all(path.parent().unwrap_or(out))?;
            std::fs::write(&path, data)?;
            std::fs::set_permissions(&path, PermissionsExt::from_mode(if run { 0o755 } else { 0o644 }))
        };
        write().map_err(|e| format!("could not write {}: {e}", path.display()))?;
    }
    Ok(())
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
    let done = match args.as_slice() {
        [bin, runtime, out] => build(Path::new(bin), Path::new(runtime), Path::new(out)),
        [bin, out] => folder(Path::new(bin), Path::new(out)),
        _ => {
            eprintln!(
                "usage: packager <executable> <runtime> <output.AppImage>\n       packager <executable> <folder>"
            );
            return ExitCode::from(2);
        }
    };
    match done {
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
            "/usr/share/applications/com.axiokyn.Termkyn.desktop",
            "/usr/share/metainfo/com.axiokyn.Termkyn.metainfo.xml",
            "/usr/share/doc/termkyn/THIRD-PARTY-LICENSES.md",
        ];
        for w in want {
            assert!(paths.iter().any(|p| p == w), "missing {w}: {paths:?}");
        }
    }

    #[test]
    fn stores_get_this_version() {
        let last = METAINFO.split("<release version=\"").nth(1).unwrap();
        assert!(last.starts_with(concat!(env!("CARGO_PKG_VERSION"), "\"")), "{last}");
        assert!(METAINFO.contains(&format!("<id>{ID}</id>")));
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

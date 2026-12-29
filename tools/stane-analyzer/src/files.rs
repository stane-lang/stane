//! Only local, absolute file URIs under the root selected at initialization.
use std::fmt::Write;
use std::path::{Component, Path, PathBuf};

pub fn local(uri: &str) -> Option<PathBuf> {
    let raw = uri.strip_prefix("file://")?;
    if !raw.starts_with('/') || raw.contains(['?', '#']) || raw.len() > 8192 {
        return None;
    }
    let mut bytes = raw.bytes();
    let mut decoded = Vec::new();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let high = (bytes.next()? as char).to_digit(16)?;
            let low = (bytes.next()? as char).to_digit(16)?;
            decoded.push((high * 16 + low) as u8);
        } else {
            decoded.push(b);
        }
    }
    let name = String::from_utf8(decoded).ok()?;
    if name.starts_with("//") || name.contains('\\') || name.chars().any(char::is_control) {
        return None;
    }
    #[cfg(windows)]
    let name = name.strip_prefix('/')?;
    #[cfg(windows)]
    if name.get(2..)?.contains(':') {
        return None;
    }
    let path = PathBuf::from(name);
    (path.is_absolute() && !path.components().any(|c| c == Component::ParentDir)).then_some(path)
}

pub fn document(root: &Path, uri: &str) -> Option<PathBuf> {
    let path = local(uri)?;
    if path.extension()? != "stane" || !path.starts_with(root) {
        return None;
    }
    let mut current = root.to_owned();
    for part in path.strip_prefix(root).ok()?.components() {
        current.push(part);
        match current.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => return None,
            #[cfg(windows)]
            Ok(meta) if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 => {
                return None
            }
            Ok(meta) if current == path && meta.is_file() => (),
            Ok(meta) if current != path && meta.is_dir() => (),
            Err(e) if current == path && e.kind() == std::io::ErrorKind::NotFound => (),
            _ => return None,
        }
    }
    Some(path)
}

pub fn uri(path: &Path) -> Option<String> {
    let mut out = String::from("file://");
    let name = path.to_str()?;
    // canonicalize() on Windows uses the extended-length drive prefix.
    #[cfg(windows)]
    let name = name.strip_prefix(r"\\?\").unwrap_or(name);
    #[cfg(windows)]
    out.push('/');
    for b in name.replace(std::path::MAIN_SEPARATOR, "/").bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/:".contains(&b) {
            out.push(b as char);
        } else {
            write!(out, "%{b:02X}").ok()?;
        }
    }
    Some(out)
}

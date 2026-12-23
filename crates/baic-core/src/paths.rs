//! Path helpers that behave like the `pathlib` calls the Python CLI makes.

use std::path::{Component, Path, PathBuf};

/// `Path(text).expanduser()` for `~` and `~/...` (other users' homes are left as typed).
pub fn expanduser(text: &str) -> PathBuf {
    let home = || std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    if text == "~" {
        if let Some(home) = home() {
            return PathBuf::from(home);
        }
    }
    let rest = text
        .strip_prefix("~/")
        .or_else(|| cfg!(windows).then(|| text.strip_prefix("~\\")).flatten());
    if let (Some(rest), Some(home)) = (rest, home()) {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(text)
}

/// `Path.resolve()` (non-strict): symlinks resolved as far as the path exists, `..` applied after.
pub fn resolve(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut resolved = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => resolved.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(part) => {
                resolved.push(part);
                if let Ok(real) = std::fs::canonicalize(&resolved) {
                    resolved = strip_verbatim(real);
                }
            }
        }
    }
    resolved
}

/// `os.path.normpath` of an absolute path: `.` and `..` removed without touching the disk.
pub fn normalize_absolute(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `posixpath.normpath`.
pub fn normpath_posix(text: &str) -> String {
    let lead = if text.starts_with("//") && !text.starts_with("///") {
        "//"
    } else if text.starts_with('/') {
        "/"
    } else {
        ""
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            ".." if !lead.is_empty() => {}
            _ => parts.push(part),
        }
    }
    let joined = format!("{lead}{}", parts.join("/"));
    if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

/// Drop Windows' `\\?\` prefix that `canonicalize` adds, as Python never shows it.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    if cfg!(windows) {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

/// `PurePath.as_posix()`.
pub fn as_posix(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

/// `path.relative_to(root).as_posix()`, `"."` for the root itself, `None` outside it.
pub fn relative_posix(path: &Path, root: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let text = as_posix(rel);
    Some(if text.is_empty() {
        ".".to_string()
    } else {
        text
    })
}

/// `PurePath.name` of a string path.
pub fn name(text: &str) -> &str {
    let trimmed = text.trim_end_matches('/');
    let trimmed = if cfg!(windows) {
        trimmed.trim_end_matches('\\')
    } else {
        trimmed
    };
    let start = trimmed
        .rfind(|c| c == '/' || (cfg!(windows) && c == '\\'))
        .map_or(0, |i| i + 1);
    let last = &trimmed[start..];
    if last == "." {
        ""
    } else {
        last
    }
}

/// `PurePath.suffix` of a file name.
pub fn suffix(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => &name[i..],
        _ => "",
    }
}

/// `PurePath.stem` of a file name.
pub fn stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => &name[..i],
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffix_and_stem_follow_pathlib() {
        assert_eq!(suffix("a.tar.gz"), ".gz");
        assert_eq!(suffix(".bashrc"), "");
        assert_eq!(suffix("a."), "");
        assert_eq!(stem("a.tar.gz"), "a.tar");
        assert_eq!(stem(".bashrc"), ".bashrc");
        assert_eq!(name("src/app/"), "app");
        assert_eq!(name("."), "");
    }

    #[test]
    fn normpath_follows_posixpath() {
        for (text, expected) in [
            ("a/", "a"),
            ("./a//b/.", "a/b"),
            ("a/../b", "b"),
            ("a/..", "."),
            ("../a", "../a"),
            ("a/../../b", "../b"),
            ("/../a", "/a"),
            ("//a", "//a"),
            ("///a", "/a"),
        ] {
            assert_eq!(normpath_posix(text), expected, "{text}");
        }
    }

    #[test]
    fn resolve_handles_missing_parts_and_parents() {
        let dir = tempfile::tempdir().unwrap();
        let root = resolve(dir.path());
        std::fs::create_dir(root.join("a")).unwrap();
        assert_eq!(
            resolve(&root.join("a/../missing/x")),
            root.join("missing/x")
        );
        assert_eq!(relative_posix(&root.join("a"), &root).as_deref(), Some("a"));
        assert_eq!(relative_posix(&root, &root).as_deref(), Some("."));
    }
}

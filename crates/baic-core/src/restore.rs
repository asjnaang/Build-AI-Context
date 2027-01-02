//! `--restore`: rebuild the files of a tar-gz export from its manifest and payloads, checking every
//! size and SHA-256 on the way, as `restore.py` does. Nothing is written unless all checks pass.

use crate::targz::{read_archive, sha256_hex};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

fn safe(name: &str) -> Result<String, String> {
    let bad = name.is_empty()
        || name.contains('\\')
        || name.starts_with('/')
        || name
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..");
    if bad {
        Err(format!("Unsafe archive path: {name:?}"))
    } else {
        Ok(name.to_string())
    }
}

fn manifest_for(source: &Path) -> Result<PathBuf, String> {
    let source = crate::paths::resolve(source);
    if source.is_file() {
        if crate::paths::suffix(crate::paths::name(&source.to_string_lossy())).to_lowercase()
            != ".json"
        {
            return Err(format!(
                "Restore source must be a manifest JSON file or export directory: {}",
                source.display()
            ));
        }
        return Ok(source);
    }
    if !source.is_dir() {
        return Err(format!(
            "Restore source does not exist: {}",
            source.display()
        ));
    }
    let mut names: Vec<PathBuf> = std::fs::read_dir(&source)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy();
            n.contains("_manifest_") && n.ends_with(".json")
        })
        .collect();
    if names.is_empty() {
        names = std::fs::read_dir(&source)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let n = p.file_name().unwrap_or_default().to_string_lossy();
                n.contains("manifest") && n.ends_with(".json")
            })
            .collect();
    }
    names.sort();
    if names.len() != 1 {
        return Err(format!(
            "Expected exactly one manifest in {}; found {}. Pass the exact manifest path when a directory contains multiple manifests.",
            source.display(),
            names.len()
        ));
    }
    Ok(names.remove(0))
}

fn int(value: &Value) -> i64 {
    value.as_i64().unwrap_or(-1)
}

/// `restore_export`: the destination and how many files were written.
pub fn restore_export(
    source: &Path,
    output: Option<&Path>,
    force: bool,
) -> Result<(PathBuf, usize), String> {
    let manifest_path = manifest_for(source)?;
    let manifest: Value = std::fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or_else(|| format!("Invalid manifest JSON: {}", manifest_path.display()))?;
    let transport = &manifest["transport"];
    if transport["format"] != "tar+gzip+base64" {
        return Err("Only tar+gzip+base64 exports can be restored byte-for-byte".into());
    }
    let entries = manifest["archive_entries"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut expected: HashMap<String, &Value> = HashMap::new();
    for entry in &entries {
        expected.insert(
            entry["path"].as_str().unwrap_or_default().to_string(),
            entry,
        );
    }
    if expected.is_empty() || expected.len() != entries.len() {
        return Err("Manifest has no archive entries or contains duplicate paths".into());
    }
    for name in expected.keys() {
        safe(name)?;
    }
    let mut records: Vec<Value> = match transport["payloads"].as_array() {
        Some(list) if !list.is_empty() => list.clone(),
        _ => vec![transport.clone()],
    };
    let part = |r: &Value| r.get("part").and_then(Value::as_i64).unwrap_or(1);
    records.sort_by_key(part);
    if records
        .iter()
        .enumerate()
        .any(|(i, r)| part(r) != i as i64 + 1)
    {
        return Err("Manifest has missing, duplicate, or reordered payload parts".into());
    }
    let count = records.len() as i64;
    if records
        .iter()
        .any(|r| r.get("part_count").and_then(Value::as_i64).unwrap_or(count) != count)
    {
        return Err("Manifest payload part-count mismatch".into());
    }
    let dir = manifest_path.parent().unwrap_or(Path::new("."));
    let mut physical: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for record in &records {
        let name = record["payload"].as_str().unwrap_or_default();
        let payload = std::fs::read(dir.join(name))
            .map_err(|_| format!("Missing payload: {}", dir.join(name).display()))?;
        if payload.len() as i64 != int(&record["payload_size_bytes"])
            || sha256_hex(&payload) != record["payload_sha256"].as_str().unwrap_or_default()
        {
            return Err(format!("Payload size or SHA-256 mismatch: {name}"));
        }
        let split_at = payload.windows(2).position(|w| w == b"\n\n");
        let Some(split_at) = split_at.filter(|_| payload.starts_with(b"BAIC-ENCODED-CONTEXT-V1\n"))
        else {
            return Err(format!("Invalid payload header: {name}"));
        };
        let encoded: Vec<u8> = payload[split_at + 2..]
            .iter()
            .copied()
            .filter(|b| !b.is_ascii_whitespace() && *b != 0x0b)
            .collect();
        if encoded.len() as i64 != int(&record["base64_body_size_bytes"])
            || sha256_hex(&encoded) != record["base64_body_sha256"].as_str().unwrap_or_default()
        {
            return Err(format!("Base64 body size or SHA-256 mismatch: {name}"));
        }
        let archive =
            base64_decode(&encoded).ok_or_else(|| format!("Invalid Base64 body: {name}"))?;
        if archive.len() as i64 != int(&record["archive_size_bytes"])
            || sha256_hex(&archive) != record["archive_sha256"].as_str().unwrap_or_default()
        {
            return Err(format!("Decoded archive size or SHA-256 mismatch: {name}"));
        }
        let members =
            read_archive(&archive).map_err(|_| format!("Invalid tar+gzip archive: {name}"))?;
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for (member, data) in members {
            let member = safe(&member)?;
            if files.contains_key(&member) || !expected.contains_key(&member) {
                return Err(format!("Unexpected or unsafe archive member: {member}"));
            }
            let entry = expected[&member];
            if data.len() as i64 != int(&entry["size_bytes"])
                || sha256_hex(&data) != entry["sha256"].as_str().unwrap_or_default()
            {
                return Err(format!("Archive entry size or SHA-256 mismatch: {member}"));
            }
            files.insert(member, data);
        }
        // Manifests before schema 6 also list each payload's paths.
        if let Some(entries) = record.get("entries").and_then(Value::as_array) {
            let listed: HashSet<&str> = entries.iter().filter_map(Value::as_str).collect();
            if files.keys().map(String::as_str).collect::<HashSet<_>>() != listed {
                return Err(format!("Payload path-set mismatch: {name}"));
            }
        }
        let overlap: Vec<&String> = files.keys().filter(|k| physical.contains_key(*k)).collect();
        if !overlap.is_empty() {
            return Err(format!(
                "Archive members appear in multiple payloads: {overlap:?}"
            ));
        }
        physical.extend(files);
    }
    if physical.len() != expected.len() {
        let mut missing: Vec<&String> = expected
            .keys()
            .filter(|k| !physical.contains_key(*k))
            .collect();
        missing.sort();
        return Err(format!("Archive path-set mismatch; missing: {missing:?}"));
    }
    let mut modes: HashMap<String, u32> = expected
        .iter()
        .map(|(k, e)| {
            (
                k.clone(),
                e.get("mode").and_then(Value::as_u64).unwrap_or(420) as u32,
            )
        })
        .collect();
    let mut consumed: HashSet<String> = HashSet::new();
    let mut restored: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for record in transport["reassembly"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let name = safe(record["path"].as_str().unwrap_or_default())?;
        let members: Vec<String> = record["members"]
            .as_array()
            .map(|l| {
                l.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        for m in &members {
            safe(m)?;
        }
        if members.is_empty()
            || restored.contains_key(&name)
            || members
                .iter()
                .any(|m| consumed.contains(m) || !physical.contains_key(m))
        {
            return Err(format!("Invalid reassembly record: {name}"));
        }
        let data: Vec<u8> = members.iter().flat_map(|m| physical[m].clone()).collect();
        if data.len() as i64 != int(&record["size_bytes"])
            || sha256_hex(&data) != record["sha256"].as_str().unwrap_or_default()
        {
            return Err(format!("Reassembled file size or SHA-256 mismatch: {name}"));
        }
        modes.insert(
            name.clone(),
            record.get("mode").and_then(Value::as_u64).unwrap_or(420) as u32,
        );
        restored.insert(name, data);
        consumed.extend(members);
    }
    for (name, data) in physical {
        if !consumed.contains(&name) {
            restored.insert(name, data);
        }
    }
    let requested = match output {
        Some(path) => {
            let path = crate::paths::expanduser(&path.to_string_lossy());
            if path.is_absolute() {
                path
            } else {
                std::env::current_dir().unwrap_or_default().join(path)
            }
        }
        None => {
            let root = manifest["project_root"]
                .as_str()
                .unwrap_or_default()
                .replace('\\', "/");
            let name = crate::paths::name(&root).to_string();
            if name.is_empty() || name == "." || name == ".." {
                return Err(
                    "Manifest project_root has no usable project name; pass --restore-output"
                        .into(),
                );
            }
            std::env::current_dir().unwrap_or_default().join(name)
        }
    };
    let is_link = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    if is_link(&requested) {
        return Err("Restore destination cannot be a symbolic link".into());
    }
    let destination = crate::paths::resolve(&requested);
    let source_dir = crate::paths::resolve(dir);
    if destination == source_dir || source_dir.starts_with(&destination) {
        return Err("Restore destination overlaps the export source".into());
    }
    let parent = destination.parent().unwrap_or(Path::new(".")).to_path_buf();
    std::fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
    let work = parent.join(format!(
        ".{}.restore-{}",
        destination
            .file_name()
            .unwrap_or_default()
            .to_string_lossy(),
        std::process::id()
    ));
    let stage = work.join("files");
    let backup = work.join("previous");
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
        for (name, data) in &restored {
            let target = stage.join(name);
            if let Some(p) = target.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            std::fs::write(&target, data).map_err(|e| e.to_string())?;
            if std::fs::read(&target).map_err(|e| e.to_string())? != *data {
                return Err(format!("Restored file verification failed: {name}"));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = modes.get(name).copied().unwrap_or(420) & 0o777;
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode))
                    .map_err(|e| e.to_string())?;
            }
        }
        if is_link(&destination) {
            return Err("Restore destination cannot be a symbolic link".into());
        }
        if destination.exists() {
            let occupied = !destination.is_dir()
                || std::fs::read_dir(&destination)
                    .map_err(|e| e.to_string())?
                    .next()
                    .is_some();
            if !force && occupied {
                return Err(format!(
                    "Output is not empty; use --restore-force: {}",
                    destination.display()
                ));
            }
            std::fs::rename(&destination, &backup).map_err(|e| e.to_string())?;
        }
        if let Err(error) = std::fs::rename(&stage, &destination) {
            if backup.exists() {
                std::fs::rename(&backup, &destination)
                    .map_err(|_| format!("Previous files are at {}", backup.display()))?;
            }
            return Err(error.to_string());
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&work);
    result.map(|_| (destination, restored.len()))
}

fn base64_decode(data: &[u8]) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    if !data.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() / 4 * 3);
    for (i, chunk) in data.chunks(4).enumerate() {
        let last = i == data.len() / 4 - 1;
        let pads = chunk.iter().rev().take_while(|&&c| c == b'=').count();
        if pads > 2 || (pads > 0 && !last) {
            return None;
        }
        let mut n = 0u32;
        for &c in &chunk[..4 - pads] {
            n = (n << 6) | value(c)?;
        }
        n <<= 6 * pads as u32;
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..3 - pads]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_round_trip() {
        for data in [&b""[..], b"f", b"fo", b"foo", b"foobar\x00\xff"] {
            let encoded = crate::select::base64_encode(data);
            assert_eq!(super::base64_decode(encoded.as_bytes()).unwrap(), data);
        }
        assert!(super::base64_decode(b"Zg=a").is_none());
    }
}

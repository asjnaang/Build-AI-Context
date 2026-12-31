//! Deterministic tar+gzip+Base64 payloads, byte for byte as Python's `tarfile` (PAX format) and
//! `gzip.GzipFile(mtime=0)` write them with zlib, and the reader `--restore` uses.

use flate2::write::DeflateEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

pub const BLOCK: usize = 512;
const RECORD: usize = BLOCK * 20;

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `stn`: a string field, cut or padded with NULs.
fn stn(text: &[u8], length: usize, out: &mut Vec<u8>) {
    let cut = &text[..text.len().min(length)];
    out.extend_from_slice(cut);
    out.extend(std::iter::repeat(0u8).take(length - cut.len()));
}

/// `itn` for values that fit: zero-padded octal and a NUL.
fn itn(value: u64, digits: usize, out: &mut Vec<u8>) {
    out.extend_from_slice(format!("{value:0width$o}", width = digits - 1).as_bytes());
    out.push(0);
}

/// `_create_header` in USTAR layout.
fn header_block(name: &[u8], mode: u32, size: u64, typeflag: u8) -> Vec<u8> {
    let mut buf = Vec::with_capacity(BLOCK);
    stn(name, 100, &mut buf);
    itn(u64::from(mode & 0o7777), 8, &mut buf);
    itn(0, 8, &mut buf); // uid
    itn(0, 8, &mut buf); // gid
    itn(size, 12, &mut buf);
    itn(0, 12, &mut buf); // mtime
    buf.extend_from_slice(b"        ");
    buf.push(typeflag);
    stn(b"", 100, &mut buf); // linkname
    buf.extend_from_slice(b"ustar\x0000");
    stn(b"", 32, &mut buf); // uname
    stn(b"", 32, &mut buf); // gname
    stn(b"", 8, &mut buf); // devmajor
    stn(b"", 8, &mut buf); // devminor
    stn(b"", 155, &mut buf); // prefix
    buf.resize(BLOCK, 0);
    let checksum: u32 = buf.iter().map(|&b| u32::from(b)).sum();
    buf[148..155].copy_from_slice(format!("{checksum:06o}\0").as_bytes());
    buf
}

fn pad(data: &mut Vec<u8>) {
    let remainder = data.len() % BLOCK;
    if remainder > 0 {
        data.extend(std::iter::repeat(0u8).take(BLOCK - remainder));
    }
}

/// `TarInfo.tobuf(PAX_FORMAT)` for a regular file with mtime, uid and gid 0 and empty owner names.
pub fn member_header(path: &str, mode: u32, size: u64) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pax: Vec<(&str, String)> = Vec::new();
    if !path.is_ascii() || path.chars().count() > 100 {
        pax.push(("path", path.to_string()));
    }
    let size_field = if size < 8u64.pow(11) {
        size
    } else {
        pax.push(("size", size.to_string()));
        0
    };
    if !pax.is_empty() {
        let mut records = Vec::new();
        for (keyword, value) in &pax {
            let l = keyword.len() + value.len() + 3;
            let mut p = 0usize;
            loop {
                let n = l + p.to_string().len();
                if n == p {
                    break;
                }
                p = n;
            }
            records.extend_from_slice(format!("{p} {keyword}={value}\n").as_bytes());
        }
        out.extend(header_block(
            b"././@PaxHeader",
            0,
            records.len() as u64,
            b'x',
        ));
        pad(&mut records);
        out.extend(records);
    }
    // The ustar name is the path encoded as ASCII with "replace".
    let ascii: Vec<u8> = path
        .chars()
        .map(|c| if c.is_ascii() { c as u8 } else { b'?' })
        .collect();
    out.extend(header_block(&ascii, mode, size_field, b'0'));
    out
}

/// One tar member: header, data and padding to the block size.
pub fn member_bytes(path: &str, mode: u32, data: &[u8]) -> Vec<u8> {
    let mut out = member_header(path, mode, data.len() as u64);
    out.extend_from_slice(data);
    pad(&mut out);
    out
}

/// A whole archive as `tarfile.open(mode="w")` closes it: members, two zero blocks, record padding.
pub fn archive_tar(members: &[(String, u32, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (path, mode, data) in members {
        out.extend(member_bytes(path, *mode, data));
    }
    out.extend(std::iter::repeat(0u8).take(BLOCK * 2));
    let remainder = out.len() % RECORD;
    if remainder > 0 {
        out.extend(std::iter::repeat(0u8).take(RECORD - remainder));
    }
    out
}

/// `gzip.GzipFile(filename="", mtime=0, compresslevel=level)` around `data`.
pub fn gzip(data: &[u8], level: u32) -> Vec<u8> {
    let xfl = match level {
        9 => 2,
        1 => 4,
        _ => 0,
    };
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, xfl, 0xff];
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::new(level));
    encoder.write_all(data).expect("in-memory deflate");
    out.extend(encoder.finish().expect("in-memory deflate"));
    let mut crc = flate2::Crc::new();
    crc.update(data);
    out.extend_from_slice(&crc.sum().to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// The payload text file for an archive, and its Base64 body.
pub fn payload_bytes(archive_name: &str, archive: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let body = crate::select::base64_encode(archive).into_bytes();
    let header = format!(
        "BAIC-ENCODED-CONTEXT-V1\narchive-name: {archive_name}\ncontent-format: tar+gzip\ntransport-encoding: base64\narchive-size-bytes: {}\narchive-sha256: {}\nbase64-body-size-bytes: {}\nbase64-body-sha256: {}\n\n",
        archive.len(),
        sha256_hex(archive),
        body.len(),
        sha256_hex(&body)
    );
    let mut out = header.into_bytes();
    for (i, line) in body.chunks(76).enumerate() {
        if i > 0 {
            out.push(b'\n');
        }
        out.extend_from_slice(line);
    }
    out.push(b'\n');
    (out, body)
}

/// Members of a tar+gzip archive (several gzip members are read as one stream): path and bytes.
/// `Err` names the first entry that is not a regular file or cannot be read.
pub fn read_archive(archive: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut tar = Vec::new();
    flate2::read::MultiGzDecoder::new(archive)
        .read_to_end(&mut tar)
        .map_err(|e| format!("gzip: {e}"))?;
    let mut members = Vec::new();
    let mut offset = 0;
    let mut pax_path: Option<String> = None;
    let mut pax_size: Option<u64> = None;
    let octal = |field: &[u8]| -> Result<u64, String> {
        let text: String = field
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| b as char)
            .collect();
        let text = text.trim();
        if text.is_empty() {
            return Ok(0);
        }
        u64::from_str_radix(text, 8).map_err(|_| "bad number field".to_string())
    };
    while offset + BLOCK <= tar.len() {
        let header = &tar[offset..offset + BLOCK];
        if header.iter().all(|&b| b == 0) {
            break;
        }
        let stored: u32 = octal(&header[148..156])? as u32;
        let mut sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
        sum = sum - header[148..156].iter().map(|&b| u32::from(b)).sum::<u32>() + 8 * 32;
        if stored != sum {
            return Err("bad checksum".to_string());
        }
        let size = pax_size.take().unwrap_or(octal(&header[124..136])?);
        let data_start = offset + BLOCK;
        let data_end = data_start + size as usize;
        if data_end > tar.len() {
            return Err("truncated member".to_string());
        }
        let data = &tar[data_start..data_end];
        offset = data_start + (size as usize).div_ceil(BLOCK) * BLOCK;
        match header[156] {
            b'x' => {
                let text = String::from_utf8_lossy(data);
                for record in text.split('\n').filter(|r| !r.is_empty()) {
                    let Some((_, kv)) = record.split_once(' ') else {
                        continue;
                    };
                    match kv.split_once('=') {
                        Some(("path", value)) => pax_path = Some(value.to_string()),
                        Some(("size", value)) => pax_size = value.parse().ok(),
                        _ => {}
                    }
                }
            }
            b'0' | 0 => {
                let name = pax_path.take().unwrap_or_else(|| {
                    let field = |bytes: &[u8]| {
                        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                        String::from_utf8_lossy(&bytes[..end]).into_owned()
                    };
                    let name = field(&header[..100]);
                    // GNU archives write "ustar " and keep other data where the prefix would be.
                    let prefix = match &header[257..263] {
                        b"ustar\0" => field(&header[345..500]),
                        _ => String::new(),
                    };
                    if prefix.is_empty() {
                        name
                    } else {
                        format!("{prefix}/{name}")
                    }
                });
                members.push((name, data.to_vec()));
            }
            _ => {
                let name = pax_path.take().unwrap_or_default();
                return Err(format!("not a regular file: {name}"));
            }
        }
    }
    Ok(members)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The JetBrains plugin splits a path over 100 bytes into the header's name and prefix.
    #[test]
    fn a_path_split_into_name_and_prefix_is_joined() {
        let mut header = header_block(b"File.kt", 0o644, 2, b'0');
        let folder = "folder/".repeat(20);
        let prefix = folder.trim_end_matches('/').as_bytes();
        header[345..345 + prefix.len()].copy_from_slice(prefix);
        header[148..156].fill(b' ');
        let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        header.extend_from_slice(b"x\n");
        pad(&mut header);
        let read = read_archive(&gzip(&header, 1)).unwrap();
        assert_eq!(read, [(format!("{folder}File.kt"), b"x\n".to_vec())]);
    }

    #[test]
    fn archives_round_trip() {
        let long = format!("{}/x.py", "d".repeat(120));
        let members = vec![
            ("a.py".to_string(), 0o644, &b"print(1)\n"[..]),
            ("ü/é.txt".to_string(), 0o755, &b""[..]),
            (long.clone(), 0o600, &b"y"[..]),
        ];
        let tar = archive_tar(&members);
        assert_eq!(tar.len() % RECORD, 0);
        let read = read_archive(&gzip(&tar, 1)).unwrap();
        let names: Vec<&str> = read.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["a.py", "ü/é.txt", long.as_str()]);
        assert_eq!(read[0].1, b"print(1)\n");
        let (payload, body) = payload_bytes("x.tar.gz", b"abc");
        assert!(payload.starts_with(b"BAIC-ENCODED-CONTEXT-V1\narchive-name: x.tar.gz\n"));
        assert_eq!(body, b"YWJj");
    }
}

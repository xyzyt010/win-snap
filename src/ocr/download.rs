//! Streaming HTTP downloads with progress, size and SHA-256 verification.

use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

#[allow(dead_code)]
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("read: {e}"))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// Download `url` into `dest` (via `dest.part`), calling `progress(bytes, total)`
/// at most a few times per second. Verifies size and SHA-256 when given.
pub fn download_file(
    url: &str,
    dest: &Path,
    expected_size: Option<u64>,
    expected_sha256: Option<&str>,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let part = dest.with_extension(format!(
        "{}.part",
        dest.extension().and_then(|e| e.to_str()).unwrap_or("dl")
    ));
    let _ = std::fs::remove_file(&part);

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(120))
        .build();
    let resp = agent
        .get(url)
        .set("User-Agent", concat!("win-snap/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| format!("download failed ({url}): {e}"))?;
    if !(200..300).contains(&resp.status()) {
        return Err(format!("download failed ({url}): HTTP {}", resp.status()));
    }
    let total: Option<u64> = resp
        .header("Content-Length")
        .and_then(|v| v.trim().parse().ok());
    let mut reader = resp.into_reader();
    let file = File::create(&part).map_err(|e| format!("create {}: {e}", part.display()))?;
    let mut writer = std::io::BufWriter::new(file);
    let mut hasher = Sha256::new();
    let mut got: u64 = 0;
    let mut buf = vec![0u8; 65536];
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    progress(0, total);
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("read error: {e}"))?;
        if n == 0 {
            break;
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| format!("write error: {e}"))?;
        hasher.update(&buf[..n]);
        got += n as u64;
        if last_emit.elapsed() >= Duration::from_millis(120) {
            progress(got, total);
            last_emit = Instant::now();
        }
    }
    writer
        .flush()
        .map_err(|e| format!("flush error: {e}"))?;
    drop(writer);

    if let Some(sz) = expected_size {
        if got != sz {
            let _ = std::fs::remove_file(&part);
            return Err(format!(
                "size mismatch for {}: got {} bytes, expected {sz}",
                dest.display(),
                got
            ));
        }
    }
    if let Some(want) = expected_sha256 {
        let have = hex(&hasher.finalize());
        if !have.eq_ignore_ascii_case(want) {
            let _ = std::fs::remove_file(&part);
            return Err(format!(
                "checksum mismatch for {}: got {have}, expected {want}",
                dest.display()
            ));
        }
    }
    progress(got, total.or(Some(got)));
    std::fs::rename(&part, dest).map_err(|e| format!("rename: {e}"))?;
    Ok(())
}

pub fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

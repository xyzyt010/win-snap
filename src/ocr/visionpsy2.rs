//! VisionPsy2 490M local VLM via llama.cpp's OpenAI-compatible server.
//!
//! Weights (`qvac/VisionPsy2-490M-GGUF`) and the pinned llama.cpp b11938
//! runtime are downloaded on first use. The server is started lazily on a
//! free localhost port, kept warm for 150 s after the last job, then
//! stopped to release RAM (mirrors the OmniSuite supervisor).

use super::download::{download_file, file_size};
use crate::settings::{cache_dir, models_dir, runtime_dir};
use image::{imageops::FilterType, DynamicImage, RgbaImage};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const GGUF_URL: &str = "https://huggingface.co/qvac/VisionPsy2-490M-GGUF/resolve/main/VisionPsy2-490M-q4_k_m-imat.gguf";
const GGUF_SIZE: u64 = 244_321_248;
const GGUF_SHA256: &str = "4a4e4740e1867d54acaa0d1a2eb189c08e30e1a63a29ee93cd4e0da9116595be";
const MMPROJ_URL: &str = "https://huggingface.co/qvac/VisionPsy2-490M-GGUF/resolve/main/mmproj-VisionPsy2-490M-q8.gguf";
const MMPROJ_SIZE: u64 = 113_564_288;
const MMPROJ_SHA256: &str = "fc5ef34ef2f6d5f87aa6876f678db20d1c49c2eaa3cd59a9e860309a4870a622";

const RUNTIME_X64_URL: &str = "https://github.com/ggml-org/llama.cpp/releases/download/b11938/llama-b11938-bin-ubuntu-x64.tar.gz";
const RUNTIME_X64_SIZE: u64 = 22_516_517;
const RUNTIME_X64_SHA256: &str = "0206adf559a226dfcafadf8051a91f1f813cf53b2ad570b1262658f1fddaefa4";
const RUNTIME_ARM64_URL: &str = "https://github.com/ggml-org/llama.cpp/releases/download/b11938/llama-b11938-bin-ubuntu-arm64.tar.gz";
const RUNTIME_ARM64_SIZE: u64 = 18_260_085;
const RUNTIME_ARM64_SHA256: &str = "b855c113fc46540b9678375f74fae7a5e1e26eeae3833d3885931474d37bfa77";

const IDLE_SECONDS: u64 = 150;
const OCR_PROMPT: &str = "You are a precise OCR engine. Transcribe ALL visible text in this document image exactly, in natural reading order. Preserve headings, paragraphs, line breaks, lists and tables; use Markdown for structure and Markdown tables when a table is present. Keep the original language, spelling and punctuation. Do not translate. Do not describe the image, do not summarize, do not answer questions and do not add commentary. Output only the transcribed text, without code fences. If there is no readable text, output nothing.";

pub fn model_dir() -> PathBuf {
    models_dir().join("visionpsy2-490m")
}
pub fn runtime_dir_path() -> PathBuf {
    runtime_dir().join("llama-b11938")
}
fn gguf_path() -> PathBuf {
    model_dir().join("VisionPsy2-490M-q4_k_m-imat.gguf")
}
fn mmproj_path() -> PathBuf {
    model_dir().join("mmproj-VisionPsy2-490M-q8.gguf")
}
fn server_bin() -> PathBuf {
    runtime_dir_path().join("llama-server")
}

pub fn model_present() -> bool {
    file_size(&server_bin()) > 4_000
        && runtime_dir_path().join("libllama-server-impl.so").is_file()
        && file_size(&gguf_path()) == GGUF_SIZE
        && file_size(&mmproj_path()) == MMPROJ_SIZE
}

fn runtime_for_arch() -> Result<(&'static str, u64, &'static str), String> {
    match std::env::consts::ARCH {
        "x86_64" => Ok((RUNTIME_X64_URL, RUNTIME_X64_SIZE, RUNTIME_X64_SHA256)),
        "aarch64" => Ok((RUNTIME_ARM64_URL, RUNTIME_ARM64_SIZE, RUNTIME_ARM64_SHA256)),
        other => Err(format!("VisionPsy2 llama.cpp runtime is not available for {other}")),
    }
}

pub fn install(progress: &mut dyn FnMut(f32, String)) -> Result<(), String> {
    let (rt_url, rt_size, rt_sha) = runtime_for_arch()?;
    let cache = cache_dir();
    std::fs::create_dir_all(&cache).map_err(|e| format!("mkdir cache: {e}"))?;
    let total = rt_size + GGUF_SIZE + MMPROJ_SIZE;
    let mut last_pct = -1i32;
    let emit = |p: f32, msg: &str, last: &mut i32, progress: &mut dyn FnMut(f32, String)| {
        let pct = (p * 100.0) as i32;
        if pct != *last {
            *last = pct;
            progress(p, format!("{msg} ({pct}%)"));
        }
    };

    let base_rt = rt_size as f32 / total as f32;
    if !server_bin().is_file() {
        let tgz = cache.join("llama-b11938.tar.gz");
        download_file(rt_url, &tgz, Some(rt_size), Some(rt_sha), &mut |got, tot| {
            let tot = tot.unwrap_or(rt_size).max(1);
            let p = (got as f32 / tot as f32) * base_rt;
            emit(p, "Downloading llama.cpp runtime", &mut last_pct, progress);
        })?;
        progress(base_rt, "Installing llama.cpp runtime…".into());
        extract_runtime(&tgz)?;
        let _ = std::fs::remove_file(&tgz);
    }

    let base_gguf = base_rt;
    let gguf_share = GGUF_SIZE as f32 / total as f32;
    download_file(GGUF_URL, &gguf_path(), Some(GGUF_SIZE), Some(GGUF_SHA256), &mut |got, tot| {
        let tot = tot.unwrap_or(GGUF_SIZE).max(1);
        let p = base_gguf + (got as f32 / tot as f32) * gguf_share;
        emit(p, "Downloading VisionPsy2 490M weights", &mut last_pct, progress);
    })?;

    let base_mm = base_gguf + gguf_share;
    let mm_share = MMPROJ_SIZE as f32 / total as f32;
    download_file(MMPROJ_URL, &mmproj_path(), Some(MMPROJ_SIZE), Some(MMPROJ_SHA256), &mut |got, tot| {
        let tot = tot.unwrap_or(MMPROJ_SIZE).max(1);
        let p = base_mm + (got as f32 / tot as f32) * mm_share;
        emit(p, "Downloading VisionPsy2 vision projector", &mut last_pct, progress);
    })?;
    progress(1.0, "Ready".into());
    Ok(())
}

fn extract_runtime(tgz: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let f = std::fs::File::open(tgz).map_err(|e| format!("open runtime archive: {e}"))?;
    let dec = flate2::read::GzDecoder::new(f);
    let mut ar = tar::Archive::new(dec);
    let dest = runtime_dir();
    std::fs::create_dir_all(&dest).map_err(|e| format!("mkdir runtime: {e}"))?;
    ar.unpack(&dest).map_err(|e| format!("extract llama.cpp runtime: {e}"))?;
    let bin = server_bin();
    if !bin.is_file() {
        return Err("llama-server missing after extracting runtime".into());
    }
    // Make all runtime executables/shared objects readable+executable.
    if let Ok(rd) = std::fs::read_dir(runtime_dir_path()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() {
                let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
            }
        }
    }
    Ok(())
}

pub fn remove() {
    let _ = stop_server();
    let _ = std::fs::remove_dir_all(model_dir());
    let _ = std::fs::remove_dir_all(runtime_dir_path());
}

// ---------------------------------------------------------------------------
// llama-server supervision
// ---------------------------------------------------------------------------

struct Server {
    pid: i32,
    port: u16,
    last_used: Instant,
}

unsafe impl Send for Server {}

fn pid_alive(pid: i32) -> bool {
    pid > 1 && unsafe { libc::kill(pid, 0) == 0 }
}

fn kill_pid(pid: i32) {
    if !pid_alive(pid) {
        return;
    }
    unsafe { libc::kill(pid, libc::SIGTERM) };
    for _ in 0..20 {
        if !pid_alive(pid) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    unsafe { libc::kill(pid, libc::SIGKILL) };
}

static SERVER: Mutex<Option<Server>> = Mutex::new(None);
static JANITOR: std::sync::Once = std::sync::Once::new();
static RUN_LOCK: Mutex<()> = Mutex::new(());

fn spawn_janitor() {
    JANITOR.call_once(|| {
        std::thread::Builder::new()
            .name("vlm-janitor".into())
            .spawn(|| loop {
                std::thread::sleep(Duration::from_secs(5));
                if let Ok(mut g) = SERVER.lock() {
                    let stop = match g.as_ref() {
                        Some(s) => {
                            !pid_alive(s.pid)
                                || s.last_used.elapsed() >= Duration::from_secs(IDLE_SECONDS)
                        }
                        None => false,
                    };
                    if stop {
                        if let Some(s) = g.take() {
                            if pid_alive(s.pid) {
                                eprintln!("win-snap: VisionPsy2 idle — stopping llama-server");
                                kill_pid(s.pid);
                            }
                        }
                    }
                }
            })
            .ok();
    });
}

pub fn stop_server() -> Result<(), String> {
    if let Ok(mut g) = SERVER.lock() {
        if let Some(s) = g.take() {
            kill_pid(s.pid);
        }
    }
    Ok(())
}

fn log_tail() -> String {
    let path = cache_dir().join("llama-server.log");
    let Ok(text) = std::fs::read_to_string(path) else {
        return String::new();
    };
    text.lines()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ")
}

fn free_port() -> Result<u16, String> {
    let l = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("bind: {e}"))?;
    l.local_addr()
        .map(|a| a.port())
        .map_err(|e| format!("local_addr: {e}"))
}

fn ensure_server(progress: &mut dyn FnMut(String)) -> Result<u16, String> {
    spawn_janitor();
    let mut guard = SERVER.lock().map_err(|_| "server lock poisoned".to_string())?;
    if let Some(s) = guard.as_ref() {
        if pid_alive(s.pid) {
            let port = s.port;
            guard.as_mut().unwrap().last_used = Instant::now();
            return Ok(port);
        }
        *guard = None;
    }
    if !model_present() {
        return Err("VisionPsy2 490M is not downloaded".into());
    }
    progress("Starting VisionPsy2 490M…".into());
    let port = free_port()?;
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .max(1);
    let rt = runtime_dir_path();
    let log_path = cache_dir().join("llama-server.log");
    let _ = std::fs::create_dir_all(cache_dir());
    let log = std::fs::File::create(&log_path).map_err(|e| format!("log file: {e}"))?;
    let log2 = log.try_clone().map_err(|e| format!("log clone: {e}"))?;
    let mut cmd = Command::new(server_bin());
    cmd.current_dir(&rt)
        .arg("-m")
        .arg(gguf_path())
        .arg("--mmproj")
        .arg(mmproj_path())
        .args(["-c", "16384", "-t", &threads.to_string(), "--threads-batch", &threads.to_string()])
        .args([
            "-ngl",
            "0",
            "--jinja",
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "--no-warmup",
            "--no-webui",
            "--chat-template-kwargs",
            r#"{"enable_thinking":false}"#,
            "--image-min-tokens",
            "1024",
            "--image-max-tokens",
            "4096",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log2));
    let ld = match std::env::var("LD_LIBRARY_PATH") {
        Ok(cur) if !cur.is_empty() => format!("{}:{cur}", rt.display()),
        _ => rt.display().to_string(),
    };
    cmd.env("LD_LIBRARY_PATH", ld);
    // Spawn under a long-lived supervisor thread: PR_SET_PDEATHSIG is tied
    // to the spawning *thread*, so a short-lived OCR worker would kill the
    // server as soon as the job completes. The supervisor reaps the child
    // when it exits and dies (killing the child) with the process.
    let (tx, rx) = std::sync::mpsc::channel::<Result<i32, String>>();
    let _ = std::thread::Builder::new()
        .name("llama-server-supervisor".into())
        .spawn(move || {
            unsafe {
                cmd.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    Ok(())
                });
            }
            match cmd.spawn() {
                Ok(mut child) => {
                    let _ = tx.send(Ok(child.id() as i32));
                    let _ = child.wait();
                }
                Err(e) => {
                    let _ = tx.send(Err(format!("spawn llama-server: {e}")));
                }
            }
        });
    let pid = match rx.recv_timeout(Duration::from_secs(20)) {
        Ok(Ok(pid)) => pid,
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err("timed out spawning llama-server".into()),
    };
    progress("Loading VisionPsy2 490M weights…".into());
    let health_agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(1))
        .timeout(Duration::from_secs(2))
        .build();
    let health_url = format!("http://127.0.0.1:{port}/health");
    let started = Instant::now();
    loop {
        if !pid_alive(pid) {
            let tail = log_tail();
            return Err(format!(
                "llama-server exited early{}",
                if tail.is_empty() { String::new() } else { format!(": {tail}") }
            ));
        }
        if let Ok(resp) = health_agent.get(&health_url).call() {
            if resp.status() == 200 {
                break;
            }
        }
        if started.elapsed() > Duration::from_secs(90) {
            kill_pid(pid);
            return Err(format!("llama-server did not become ready: {}", log_tail()));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    *guard = Some(Server {
        pid,
        port,
        last_used: Instant::now(),
    });
    Ok(port)
}

pub fn run(img: &RgbaImage, progress: &mut dyn FnMut(String)) -> Result<String, String> {
    let _serial = RUN_LOCK.lock().map_err(|_| "ocr lock poisoned".to_string())?;
    let port = ensure_server(progress)?;
    progress("VisionPsy2 490M is reading the image…".into());

    let dynimg = DynamicImage::ImageRgba8(img.clone());
    let (w, h) = (dynimg.width(), dynimg.height());
    let resized = if w.max(h) > 1700 {
        dynimg.resize(1700, 1700, FilterType::CatmullRom)
    } else {
        dynimg
    };
    let rgb = resized.to_rgb8();
    let mut jpeg = Vec::new();
    {
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85);
        enc.encode_image(&DynamicImage::ImageRgb8(rgb))
            .map_err(|e| format!("jpeg encode: {e}"))?;
    }
    use base64::Engine as _;
    let data_url = format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&jpeg)
    );
    let body = serde_json::json!({
        "messages": [{
            "role": "user",
            "content": [
                {"type": "image_url", "image_url": {"url": data_url}},
                {"type": "text", "text": OCR_PROMPT}
            ]
        }],
        "max_tokens": 2048,
        "temperature": 0.0,
        "chat_template_kwargs": {"enable_thinking": false}
    });
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(3))
        .timeout(Duration::from_secs(600))
        .build();
    let url = format!("http://127.0.0.1:{port}/v1/chat/completions");
    let body_str = body.to_string();
    let result = agent
        .post(&url)
        .set("Content-Type", "application/json")
        .send_string(&body_str);
    // Refresh last-used timestamp for the idle reaper.
    if let Ok(mut g) = SERVER.lock() {
        if let Some(s) = g.as_mut() {
            s.last_used = Instant::now();
        }
    }
    let resp = match result {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            return Err(format!("VisionPsy2 request failed (HTTP {code}): {}", tail_str(&text, 240)));
        }
        Err(e) => return Err(format!("VisionPsy2 request failed: {e}")),
    };
    let text = resp.into_string().map_err(|e| format!("read response: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("bad response JSON: {e}"))?;
    let content = v["choices"][0]["message"]["content"]
        .as_str()
        .or_else(|| v["choices"][0]["text"].as_str())
        .unwrap_or("");
    Ok(clean_content(content))
}

fn tail_str(s: &str, n: usize) -> String {
    let t = s.trim();
    if t.len() <= n {
        t.to_string()
    } else {
        t[t.len() - n..].to_string()
    }
}

/// Strip ` thinking…</think>` blocks some chat templates emit and trim.
pub fn clean_content(content: &str) -> String {
    let s = content;
    loop {
        let Some(start) = s.find(" thinking") else { break };
        let Some(end_rel) = s[start..].find("</think>") else {
            break;
        };
        let end = start + end_rel + "</think>".len();
        let joined = format!("{}{}", &s[..start], &s[end..]);
        return clean_content(&joined);
    }
    s.trim().to_string()
}

#[allow(dead_code)]
fn _read(_: &mut dyn Read) {}

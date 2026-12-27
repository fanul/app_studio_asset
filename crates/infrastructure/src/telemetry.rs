//! Telemetry: one JSON object per line in `logs/telemetry.jsonl` under the data
//! directory, and the same event on the tracing log. It answers what a piece of work
//! cost: tokens, time, memory, processor time and disk.
//!
//! Events never carry the model key or a prompt's text; they carry sizes and counts.

use serde_json::{Map, Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

const LOG_DIR: &str = "logs";
const LOG_FILE: &str = "telemetry.jsonl";
const OLD_LOG_FILE: &str = "telemetry.1.jsonl";
/// The log starts a new file at this size and keeps one old file, so it never holds
/// more than twice this.
const MAX_LOG_BYTES: u64 = 16 * 1024 * 1024;
/// How far back `recent` reads.
const TAIL_BYTES: u64 = 2 * 1024 * 1024;

struct Log {
    file: File,
    bytes: u64,
}

pub struct Telemetry {
    data_dir: PathBuf,
    path: PathBuf,
    log: Mutex<Log>,
    started: Instant,
    /// When the processor time was last read, and what it was, for the share in between.
    last_cpu: Mutex<(Instant, u64)>,
}

fn open_log(path: &Path) -> std::io::Result<Log> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let bytes = file.metadata()?.len();
    Ok(Log { file, bytes })
}

impl Telemetry {
    pub fn open(data_dir: &Path) -> std::io::Result<Self> {
        let dir = data_dir.join(LOG_DIR);
        fs::create_dir_all(&dir)?;
        let path = dir.join(LOG_FILE);
        let log = open_log(&path)?;
        Ok(Self {
            data_dir: data_dir.to_path_buf(),
            path,
            log: Mutex::new(log),
            started: Instant::now(),
            last_cpu: Mutex::new((Instant::now(), process::cpu_millis())),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes one event. `fields` must be a JSON object; `ts` and `kind` are added.
    /// A log that cannot be written is reported once on the tracing log, never raised:
    /// telemetry must not break the work it measures.
    pub fn record(&self, kind: &str, fields: Value) {
        let mut event = Map::new();
        event.insert("ts".into(), json!(application::now()));
        event.insert("kind".into(), json!(kind));
        if let Value::Object(fields) = fields {
            event.extend(fields);
        }
        let event = Value::Object(event);
        tracing::info!(target: "telemetry", kind, event = %event);
        let mut line = event.to_string();
        line.push('\n');
        let mut log = self
            .log
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if log.bytes + line.len() as u64 > MAX_LOG_BYTES {
            let old = self.path.with_file_name(OLD_LOG_FILE);
            let rotated = fs::rename(&self.path, old).and_then(|()| open_log(&self.path));
            match rotated {
                Ok(fresh) => *log = fresh,
                Err(error) => tracing::warn!(%error, "the telemetry log could not be rotated"),
            }
        }
        match log.file.write_all(line.as_bytes()) {
            Ok(()) => log.bytes += line.len() as u64,
            Err(error) => tracing::warn!(%error, "the telemetry log could not be written"),
        }
    }

    /// The newest events, oldest first. `kind` keeps events whose kind starts with it;
    /// `asset` keeps events about that asset.
    pub fn recent(&self, limit: usize, kind: Option<&str>, asset: Option<&str>) -> Vec<Value> {
        let Ok(mut file) = File::open(&self.path) else {
            return Vec::new();
        };
        let length = file.metadata().map(|meta| meta.len()).unwrap_or(0);
        let from = length.saturating_sub(TAIL_BYTES);
        let mut text = String::new();
        if file.seek(SeekFrom::Start(from)).is_err() {
            return Vec::new();
        }
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return Vec::new();
        }
        text.push_str(&String::from_utf8_lossy(&bytes));
        // A read that starts mid-file starts mid-line: drop the broken first line.
        let lines = text.lines().skip(usize::from(from > 0));
        let mut events: Vec<Value> = lines
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|event| {
                let is = |key: &str, wanted: &str| {
                    event.get(key).and_then(Value::as_str) == Some(wanted)
                };
                let kind_ok = kind.is_none_or(|prefix| {
                    event
                        .get("kind")
                        .and_then(Value::as_str)
                        .is_some_and(|found| found.starts_with(prefix))
                });
                kind_ok && asset.is_none_or(|id| is("asset_id", id))
            })
            .collect();
        let extra = events.len().saturating_sub(limit);
        events.drain(..extra);
        events
    }

    /// What the server process is using right now: memory, processor time, the machine
    /// it runs on and how much disk the data directory takes.
    pub fn resources(&self) -> Value {
        let (cpu_user_ms, cpu_system_ms) = process::cpu_millis_split();
        let cpu_ms = cpu_user_ms + cpu_system_ms;
        let cpu_percent = {
            let mut last = self
                .last_cpu
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let wall_ms = last.0.elapsed().as_millis() as u64;
            let share = if wall_ms == 0 {
                0.0
            } else {
                cpu_ms.saturating_sub(last.1) as f64 * 100.0 / wall_ms as f64
            };
            *last = (Instant::now(), cpu_ms);
            (share * 10.0).round() / 10.0
        };
        let memory = process::memory();
        json!({
            "process": {
                "pid": std::process::id(),
                "uptime_seconds": self.started.elapsed().as_secs(),
                "rss_bytes": memory.resident,
                "peak_rss_bytes": memory.peak,
                "virtual_bytes": memory.mapped,
                "threads": memory.threads,
                "cpu_user_ms": cpu_user_ms,
                "cpu_system_ms": cpu_system_ms,
                // Of one core, since the previous reading.
                "cpu_percent": cpu_percent,
            },
            "system": {
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "cores": std::thread::available_parallelism().map(usize::from).unwrap_or(0),
                "memory_bytes": process::system_memory(),
                "load_average": process::load_average(),
            },
            "storage": self.storage(),
        })
    }

    /// Bytes and file counts of everything in the data directory, by top-level name.
    fn storage(&self) -> Value {
        let mut parts = Map::new();
        let (mut total_bytes, mut total_files) = (0u64, 0u64);
        if let Ok(entries) = fs::read_dir(&self.data_dir) {
            for entry in entries.flatten() {
                let (bytes, files) = size_of(&entry.path(), 0);
                total_bytes += bytes;
                total_files += files;
                let name = entry.file_name().to_string_lossy().into_owned();
                parts.insert(name, json!({ "bytes": bytes, "files": files }));
            }
        }
        json!({ "bytes": total_bytes, "files": total_files, "parts": parts })
    }
}

/// Bytes and file count under `path`. Links are not followed and the walk stops eight
/// levels down, so a loop in the tree cannot hang it.
fn size_of(path: &Path, depth: u8) -> (u64, u64) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return (0, 0);
    };
    if meta.is_file() {
        return (meta.len(), 1);
    }
    if !meta.is_dir() || depth >= 8 {
        return (0, 0);
    }
    let mut total = (0, 0);
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let (bytes, files) = size_of(&entry.path(), depth + 1);
            total.0 += bytes;
            total.1 += files;
        }
    }
    total
}

/// What the operating system knows about this process. Each reading is 0 where the
/// platform does not offer it.
mod process {
    #[derive(Default)]
    pub struct Memory {
        pub resident: u64,
        pub peak: u64,
        pub mapped: u64,
        pub threads: u64,
    }

    #[cfg(unix)]
    fn usage() -> Option<libc::rusage> {
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
        // SAFETY: getrusage writes one rusage into the buffer it is given, which is the
        // right size and lives until the call returns; RUSAGE_SELF is always valid.
        let filled = unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } == 0;
        // SAFETY: the call succeeded, so the buffer is initialised.
        filled.then(|| unsafe { usage.assume_init() })
    }

    /// Processor time used so far: (user, system) in milliseconds.
    pub fn cpu_millis_split() -> (u64, u64) {
        #[cfg(unix)]
        if let Some(usage) = usage() {
            let millis =
                |time: libc::timeval| time.tv_sec as u64 * 1000 + time.tv_usec as u64 / 1000;
            return (millis(usage.ru_utime), millis(usage.ru_stime));
        }
        (0, 0)
    }

    pub fn cpu_millis() -> u64 {
        let (user, system) = cpu_millis_split();
        user + system
    }

    pub fn memory() -> Memory {
        let mut memory = Memory::default();
        #[cfg(unix)]
        if let Some(usage) = usage() {
            // The high-water mark is in bytes on macOS and in kilobytes elsewhere.
            let unit = if cfg!(target_os = "macos") { 1 } else { 1024 };
            memory.peak = usage.ru_maxrss as u64 * unit;
        }
        #[cfg(target_os = "macos")]
        {
            let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::zeroed();
            let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
            // SAFETY: proc_pidinfo fills at most `size` bytes of the buffer, which is a
            // proc_taskinfo of exactly that size, for our own process id.
            let written = unsafe {
                libc::proc_pidinfo(
                    std::process::id() as libc::c_int,
                    libc::PROC_PIDTASKINFO,
                    0,
                    info.as_mut_ptr().cast(),
                    size,
                )
            };
            if written == size {
                // SAFETY: the kernel reported a whole struct written.
                let info = unsafe { info.assume_init() };
                memory.resident = info.pti_resident_size;
                memory.mapped = info.pti_virtual_size;
                memory.threads = info.pti_threadnum as u64;
            }
        }
        #[cfg(target_os = "linux")]
        if let Ok(statm) = std::fs::read_to_string("/proc/self/statm") {
            let mut pages = statm
                .split_whitespace()
                .filter_map(|n| n.parse::<u64>().ok());
            let page = page_size();
            memory.mapped = pages.next().unwrap_or(0) * page;
            memory.resident = pages.next().unwrap_or(0) * page;
            memory.threads = std::fs::read_dir("/proc/self/task")
                .map(|tasks| tasks.count() as u64)
                .unwrap_or(0);
        }
        memory
    }

    #[cfg(unix)]
    fn page_size() -> u64 {
        // SAFETY: sysconf only reads a system constant.
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        size.max(0) as u64
    }

    /// The machine's memory in bytes.
    pub fn system_memory() -> u64 {
        #[cfg(unix)]
        {
            // SAFETY: sysconf only reads a system constant.
            let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
            pages.max(0) as u64 * page_size()
        }
        #[cfg(not(unix))]
        0
    }

    /// Runnable processes averaged over the last 1, 5 and 15 minutes.
    pub fn load_average() -> [f64; 3] {
        let mut loads = [0.0f64; 3];
        #[cfg(unix)]
        {
            // SAFETY: getloadavg writes at most three doubles into the three we give it.
            unsafe { libc::getloadavg(loads.as_mut_ptr(), 3) };
        }
        loads.map(|load| (load * 100.0).round() / 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "asset-studio-telemetry-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn events_are_appended_and_read_back_by_kind_and_asset() {
        let dir = temp_dir("events");
        let telemetry = Telemetry::open(&dir).unwrap();
        telemetry.record("llm.call", json!({ "asset_id": "a", "total_tokens": 10 }));
        telemetry.record("film.create", json!({ "asset_id": "a", "shots": 6 }));
        telemetry.record("film.play", json!({ "asset_id": "b", "fps": 60 }));
        // Not an object: only the stamp and the kind are written.
        telemetry.record("odd", json!(7));

        let all = telemetry.recent(100, None, None);
        assert_eq!(all.len(), 4);
        assert!(all[0]["ts"].as_str().is_some_and(|ts| ts.ends_with('Z')));
        let films = telemetry.recent(100, Some("film."), None);
        assert_eq!(
            films
                .iter()
                .map(|e| e["kind"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["film.create", "film.play"]
        );
        assert_eq!(telemetry.recent(100, None, Some("a")).len(), 2);
        assert_eq!(telemetry.recent(1, None, None)[0]["kind"], "odd");

        // A second open appends to the same file.
        let again = Telemetry::open(&dir).unwrap();
        again.record("server.start", json!({}));
        assert_eq!(again.recent(100, None, None).len(), 5);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resources_describe_the_process_the_machine_and_the_disk() {
        let dir = temp_dir("resources");
        fs::create_dir_all(dir.join("media")).unwrap();
        fs::write(dir.join("media/a.png"), [0u8; 1200]).unwrap();
        let telemetry = Telemetry::open(&dir).unwrap();
        let seen = telemetry.resources();
        assert_eq!(seen["storage"]["parts"]["media"]["bytes"], 1200);
        assert_eq!(seen["storage"]["parts"]["media"]["files"], 1);
        assert!(seen["system"]["cores"].as_u64().unwrap() >= 1);
        if cfg!(any(target_os = "macos", target_os = "linux")) {
            assert!(seen["process"]["rss_bytes"].as_u64().unwrap() > 1_000_000);
            assert!(seen["process"]["peak_rss_bytes"].as_u64().unwrap() > 1_000_000);
            assert!(seen["system"]["memory_bytes"].as_u64().unwrap() > 100_000_000);
        }
        let _ = fs::remove_dir_all(&dir);
    }
}

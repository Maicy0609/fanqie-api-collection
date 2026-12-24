// Rust 核心日志：落盘到运行时目录的 `rust.log`，同时镜像到 stdout。
//
// 上游在 Android 上镜像到 logcat（应用读不到自己的 logcat，落盘副本是唯一观测面）。
// 服务端没有 logcat，但容器只采集 stdout，所以镜像目标是 stdout。两条出口形状不同：
// 落盘副本保持 Dart 解析形状，终端副本与 HTTP 日志统一行形（见 `print_terminal_tagged`）。
//
// 落盘行格式与 Dart 侧 `app.log` 同形（`[级别] ISO标签: 消息`），Dart 因此可以复用
// 同一个解析器；标签固定为 `core`（冒号无关），模块路径放进消息里，避免被解析截断。
//
// `install` 由服务端在启动时调用一次；未安装时 `log` 宏保持 no-op（测试与库使用者
// 不装 logger 也不会报错）。

use std::fs::{self, File, OpenOptions};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use log::{Log, Metadata, Record};

/// core 落盘文件名（Dart 侧按同名读取）。
pub const LOG_FILE_NAME: &str = "rust.log";
/// HTTP access 落盘文件名，与 core 分开、轮换策略一致。
pub const ACCESS_LOG_FILE_NAME: &str = "access.log";
/// 单文件上限，与 Dart 侧 `app.log` 同一预算。
const MAX_BYTES: u64 = 1 << 20;
/// 备份份数。
const MAX_BACKUPS: usize = 1;

/// 追加写 + 大小轮换的日志文件。
///
/// 独立于全局 logger，因此在主机上也能单测轮换与格式（只有 Android 才装 logger）。
pub struct RotatingFile {
    dir: PathBuf,
    name: &'static str,
    max_bytes: u64,
    max_backups: usize,
    file: Option<File>,
    size: u64,
    /// Do not retry rotation until the file grows past this many bytes.
    /// Set when a rotation (and the truncate fallback) failed, e.g. the
    /// file is held open on Windows: without it every line would retry
    /// the rename, and resetting `size` to 0 (the old behaviour) let the
    /// file grow without bound while discarding the backup each time.
    rotate_floor: u64,
}

/// Longest single line kept in a log file. One pathological error string
/// must not evict the whole rotation budget (or the diagnostic history
/// in the backup) in a single write.
const MAX_LINE_BYTES: usize = 16 * 1024;

impl RotatingFile {
    pub fn open(dir: &Path, max_bytes: u64, max_backups: usize) -> std::io::Result<Self> {
        Self::open_named(dir, LOG_FILE_NAME, max_bytes, max_backups)
    }

    pub fn open_named(
        dir: &Path,
        name: &'static str,
        max_bytes: u64,
        max_backups: usize,
    ) -> std::io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join(name);
        let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self {
            dir: dir.to_path_buf(),
            name,
            max_bytes,
            max_backups,
            file: Some(file),
            size,
            rotate_floor: 0,
        })
    }

    /// 当前文件路径。
    pub fn path(&self) -> PathBuf {
        self.dir.join(self.name)
    }

    /// 追加一行。任何 IO 失败都只丢这一行——日志不能反过来拖垮核心。
    pub fn write_line(&mut self, line: &str) {
        if self.file.is_none() {
            // A reopen that failed inside `rotate` must only lose that rotation,
            // not the rest of the session - which is what the contract above
            // promises. Retry lazily on the next line instead of staying mute
            // until the process restarts.
            self.file = self.open_current();
        }
        if self.file.is_none() {
            return;
        }
        let line = truncate_line(line);
        let bytes = line.len() as u64 + 1;
        if self.size + bytes > self.max_bytes && self.size >= self.rotate_floor {
            self.rotate();
        }
        if let Some(file) = self.file.as_mut() {
            // One write for line + newline: two writes could tear the line
            // if the process dies between them.
            let mut buf = Vec::with_capacity(line.len() + 1);
            buf.extend_from_slice(line.as_bytes());
            buf.push(b'\n');
            if file.write_all(&buf).is_ok() {
                let _ = file.flush();
                self.size += bytes;
            }
        }
    }

    fn backup_path(&self, index: usize) -> PathBuf {
        self.dir.join(format!("{}.{index}", self.name))
    }

    fn rotate(&mut self) {
        // 先关句柄再改名：Windows 上被占用的文件改名会失败。
        self.file = None;
        let current = self.path();
        if !current.exists() {
            self.size = 0;
            self.rotate_floor = 0;
            self.file = self.open_current();
            return;
        }
        // Only discard the oldest backup once the current file is safely
        // renamed over it; deleting first (the old order) lost the backup
        // on every failed rotation and still grew the current file.
        let renamed = if self.max_backups == 0 {
            fs::remove_file(&current).is_ok()
        } else {
            for index in (1..self.max_backups).rev() {
                let from = self.backup_path(index);
                if from.exists() {
                    let _ = fs::rename(&from, self.backup_path(index + 1));
                }
            }
            // rename replaces the destination on Unix; on Windows it fails
            // if the backup exists, so clear it only at this point.
            #[cfg(windows)]
            let _ = fs::remove_file(self.backup_path(1));
            fs::rename(&current, self.backup_path(1)).is_ok()
        };
        if renamed {
            self.size = 0;
            self.rotate_floor = 0;
        } else if OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&current)
            .is_ok()
        {
            // Rename refused (file held open): truncating in place loses
            // the history but keeps the size bound, which is the contract
            // that protects the disk.
            self.size = 0;
            self.rotate_floor = 0;
        } else {
            // Neither worked: keep the true size (never reset it to 0) and
            // back off until another budget of bytes has accumulated.
            self.size = fs::metadata(&current).map(|m| m.len()).unwrap_or(self.size);
            self.rotate_floor = self.size + self.max_bytes;
        }
        self.file = self.open_current();
    }

    /// Opens (creating if needed) the current log file; `None` on any IO error.
    fn open_current(&self) -> Option<File> {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path())
            .ok()
    }
}

/// Caps one log line at [`MAX_LINE_BYTES`], marking the cut.
fn truncate_line(line: &str) -> std::borrow::Cow<'_, str> {
    if line.len() <= MAX_LINE_BYTES {
        return std::borrow::Cow::Borrowed(line);
    }
    let mut end = MAX_LINE_BYTES;
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    std::borrow::Cow::Owned(format!(
        "{}...[truncated {} bytes]",
        &line[..end],
        line.len() - end
    ))
}

/// Makes untrusted text safe to embed in one log line: ESC and other
/// control characters (including CR/LF, which would forge extra log
/// lines) are escaped, and the result is capped at `max_chars`. Applied
/// to upstream messages and error strings before they reach either sink;
/// `NO_COLOR` cannot stop escape sequences carried inside the message
/// itself.
pub fn sanitize_log_text(text: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max_chars * 2));
    for (index, ch) in text.chars().enumerate() {
        if index >= max_chars {
            out.push_str("...");
            break;
        }
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => out.push_str(&format!("\\u{{{:x}}}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out
}

/// Business-code rejection carried in an otherwise successful (HTTP 200)
/// upstream envelope: top-level `code`/`Code` or `BaseResp.StatusCode`
/// non-zero. Returns the code and a sanitized, truncated message; the
/// payload itself is never included. Observation only - callers log the
/// result and pass the envelope through unchanged.
pub fn envelope_rejection(value: &serde_json::Value) -> Option<(i64, String)> {
    fn code_of(value: Option<&serde_json::Value>) -> Option<i64> {
        match value {
            Some(serde_json::Value::Number(n)) => n.as_i64(),
            Some(serde_json::Value::String(s)) => s.trim().parse().ok(),
            _ => None,
        }
    }
    fn message_of(object: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
        ["message", "Message", "msg", "StatusMessage"]
            .iter()
            .find_map(|key| object.get(*key).and_then(|v| v.as_str()))
            .map(|text| sanitize_log_text(text, 120))
    }
    let object = value.as_object()?;
    for key in ["code", "Code"] {
        if let Some(code) = code_of(object.get(key)) {
            if code != 0 {
                return Some((code, message_of(object).unwrap_or_default()));
            }
            break;
        }
    }
    if let Some(base) = object.get("BaseResp").and_then(|v| v.as_object()) {
        if let Some(code) = code_of(base.get("StatusCode")) {
            if code != 0 {
                return Some((
                    code,
                    message_of(base)
                        .or_else(|| message_of(object))
                        .unwrap_or_default(),
                ));
            }
        }
    }
    None
}

/// 全局 logger：单条落盘出口。
pub struct CoreLogger {
    /// `None` when the log file could not be opened at install time: the
    /// terminal sink still works, so logging degrades instead of going
    /// completely mute (the old install returned without a logger).
    file: Option<Mutex<RotatingFile>>,
}

impl CoreLogger {
    pub fn new(file: RotatingFile) -> Self {
        Self {
            file: Some(Mutex::new(file)),
        }
    }

    fn terminal_only() -> Self {
        Self { file: None }
    }

    /// 单条日志的行格式。与 Dart 侧 `app.log` 同形，便于共用解析器。
    pub fn format_line(record: &Record) -> String {
        Self::format_line_at(record, &iso_utc_now())
    }

    fn format_line_at(record: &Record, stamp: &str) -> String {
        format!(
            "[{}] {} core: {}: {}",
            level_token(record.level()),
            stamp,
            record.target(),
            sanitize_log_text(&record.args().to_string(), 4096)
        )
    }
}

impl Log for CoreLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        // Containers read stdout, not a file inside the data volume, so the
        // same record also goes there. The file copy stays plain and
        // complete (it is the diagnostic record, Dart-parser shape); the
        // terminal copy is presentation shared with the server's HTTP
        // access log: one sink, `[level] <iso> core:|access: message`, level
        // and source colour plus consecutive-repeat folding, so a polling
        // client or a retry loop cannot bury the lines an operator is
        // watching for.
        //
        // Both copies share one timestamp generated inside the terminal
        // lock (lock order terminal -> core file, same as access), so file
        // order, terminal order and stamps agree; generating the file
        // stamp first let concurrent records appear in opposite orders.
        // A poisoned file lock is recovered, not dropped: one panicking
        // producer must not mute file logging for the rest of the process.
        let message = sanitize_log_text(&record.args().to_string(), 4096);
        let key = format!(
            "core {} {} {}",
            level_token(record.level()),
            record.target(),
            message
        );
        let key = terminal_safe(&key);
        let mut guard = TERMINAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let stamp = iso_utc_now();
        if let Some(file) = &self.file {
            let line = format!(
                "[{}] {} core: {}: {}",
                level_token(record.level()),
                stamp,
                record.target(),
                message
            );
            let mut file = file.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            file.write_line(&line);
        }
        let line = terminal_safe(&format_terminal_line(
            "core",
            level_token(record.level()),
            &stamp,
            &format!("{}: {}", record.target(), message),
        ));
        let lines = guard
            .get_or_insert_with(RepeatFolder::new)
            .push(&key, &line, Instant::now());
        write_terminal_lines(&lines);
    }

    fn flush(&self) {
        flush_terminal();
    }
}

/// 全局 logger 的持有者：`log::set_logger` 要 `&'static dyn Log`，而本 crate 未开
/// `log/alloc`（`set_boxed_logger` 用不了），因此用 `OnceLock` 取静态引用。
static LOGGER: OnceLock<CoreLogger> = OnceLock::new();

/// HTTP access 落盘出口（`access.log`），与 core 的 `rust.log` 分开。
/// `install` 时打开；打开失败只丢文件副本，终端照常。
static ACCESS_FILE: OnceLock<Mutex<RotatingFile>> = OnceLock::new();

/// Directory the logger was installed for, so a second `install` with a
/// different directory is reported instead of silently writing to the old
/// one.
static INSTALLED_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Level from `RUST_LOG` (`error`/`warn`/`info`/`debug`/`trace`/`off`,
/// optionally `target=level` pairs - the most verbose wins). Default
/// Info, matching upstream's android_logger configuration; `debug`
/// exists so the trace lines demoted out of Info stay reachable when
/// diagnosing playback.
fn level_from_env() -> log::LevelFilter {
    let Ok(raw) = std::env::var("RUST_LOG") else {
        return log::LevelFilter::Info;
    };
    let mut level: Option<log::LevelFilter> = None;
    for part in raw.split(',') {
        let name = part.rsplit('=').next().unwrap_or("").trim();
        let parsed = match name.to_ascii_lowercase().as_str() {
            "off" => Some(log::LevelFilter::Off),
            "error" => Some(log::LevelFilter::Error),
            "warn" => Some(log::LevelFilter::Warn),
            "info" => Some(log::LevelFilter::Info),
            "debug" => Some(log::LevelFilter::Debug),
            "trace" => Some(log::LevelFilter::Trace),
            _ => None,
        };
        if let Some(parsed) = parsed {
            level = Some(level.map_or(parsed, |current| current.max(parsed)));
        }
    }
    level.unwrap_or(log::LevelFilter::Info)
}

/// 安装全局 logger：落盘 + 终端。落盘打开失败时降级为只有终端并在
/// stderr 明示，绝不静默全哑；已在别处安装过则保持原样并明示。
pub fn install(runtime_dir: &Path) {
    if let Some(previous) = INSTALLED_DIR.get() {
        if previous != runtime_dir {
            eprintln!(
                "fqapi: log already installed for {}; ignoring {}",
                previous.display(),
                runtime_dir.display()
            );
        }
        return;
    }
    let _ = INSTALLED_DIR.set(runtime_dir.to_path_buf());
    let logger = match RotatingFile::open(runtime_dir, MAX_BYTES, MAX_BACKUPS) {
        Ok(file) => CoreLogger::new(file),
        Err(error) => {
            eprintln!(
                "fqapi: cannot open {} in {} ({error}); core logs go to the terminal only",
                LOG_FILE_NAME,
                runtime_dir.display()
            );
            CoreLogger::terminal_only()
        }
    };
    match RotatingFile::open_named(runtime_dir, ACCESS_LOG_FILE_NAME, MAX_BYTES, MAX_BACKUPS) {
        Ok(access) => {
            let _ = ACCESS_FILE.set(Mutex::new(access));
        }
        Err(error) => {
            eprintln!(
                "fqapi: cannot open {} in {} ({error}); access logs go to the terminal only",
                ACCESS_LOG_FILE_NAME,
                runtime_dir.display()
            );
        }
    }
    let logger = LOGGER.get_or_init(|| logger);
    match log::set_logger(logger) {
        Ok(()) => log::set_max_level(level_from_env()),
        Err(_) => eprintln!("fqapi: another logger is already installed; core logs may be missing"),
    }
    // A folded run whose repeats stop arriving would otherwise strand its
    // `[xN]` summary until the next different line (or forever, on
    // SIGKILL). Flush stale summaries on a timer.
    static FLUSHER: OnceLock<()> = OnceLock::new();
    FLUSHER.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("fqapi-log-flush".into())
            .spawn(|| loop {
                std::thread::sleep(FOLD_FLUSH_AFTER);
                flush_terminal();
            });
    });
}

/// Whether stdout gets ANSI colour: a real terminal, `NO_COLOR` unset
/// (presence alone disables, per <https://no-color.org>), and `TERM` not
/// `dumb`. Pipes, redirects and `docker logs` therefore stay plain
/// (term-style `core:`/`access:` shape, no ANSI), matching the
/// plain file copies in `rust.log` / `access.log`.
fn color_wanted(stream_is_terminal: bool) -> bool {
    if std::env::var_os("NO_COLOR").is_some() {
        return false;
    }
    if std::env::var("TERM").is_ok_and(|term| term == "dumb") {
        return false;
    }
    if !stream_is_terminal {
        return false;
    }
    enable_windows_vt();
    true
}

pub fn color_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| color_wanted(std::io::stdout().is_terminal()))
}

/// Colour decision for stderr (banner, shutdown lines). Deciding by
/// stdout leaked ANSI into a redirected stderr file whenever stdout was
/// still a terminal.
pub fn color_enabled_stderr() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| color_wanted(std::io::stderr().is_terminal()))
}

/// Legacy Windows consoles only interpret ANSI escapes after
/// `ENABLE_VIRTUAL_TERMINAL_PROCESSING` is set on the output handle;
/// Windows Terminal and PowerShell 7 already have it. No dependency for
/// two kernel32 calls.
#[cfg(windows)]
fn enable_windows_vt() {
    #[allow(unsafe_code)]
    unsafe {
        extern "system" {
            fn GetStdHandle(n_std_handle: i32) -> isize;
            fn GetConsoleMode(handle: isize, mode: *mut u32) -> i32;
            fn SetConsoleMode(handle: isize, mode: u32) -> i32;
        }
        const STD_OUTPUT_HANDLE: i32 = -11;
        const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0u32;
        if handle != 0
            && handle != -1
            && GetConsoleMode(handle, &mut mode) != 0
            && mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING == 0
        {
            let _ = SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
        }
    }
}

#[cfg(not(windows))]
fn enable_windows_vt() {}

/// Wraps `text` in an SGR sequence when colour is on, plain otherwise.
/// Codes used here: `1;31` bold red (error), `33` yellow (warning),
/// `36` cyan (info), `32` green (success), `2` dim (debug/timestamps).
pub fn paint(code: &str, text: &str) -> String {
    if color_enabled() {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

/// [`paint`] for text that goes to stderr (banner, shutdown lines).
pub fn paint_stderr(code: &str, text: &str) -> String {
    if color_enabled_stderr() {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

fn level_code(token: char) -> &'static str {
    match token {
        'E' => "1;31",
        'W' => "33",
        'I' => "36",
        _ => "2",
    }
}

fn source_code(source: &str) -> &'static str {
    match source {
        "core" => "1;36",   // bold cyan
        "access" => "1;35", // bold magenta
        _ => "2",
    }
}

/// The one line shape shared by core and HTTP logs, terminal and file
/// alike: `[level] <iso-utc> core:|access: message` (the term style).
/// File copies are this shape plain - no ANSI, no folding; the
/// terminal copy adds colour and repeat folding only.
fn format_terminal_line(source: &str, level: char, stamp: &str, message: &str) -> String {
    format!("[{level}] {stamp} {source}: {message}")
}

/// Colourises the level token, dims the timestamp and colours the
/// `core:`/`access:` source tag of a formatted terminal line; the
/// message itself stays plain for readability (the HTTP status inside
/// it carries its own colour from the caller).
fn render_terminal_line(line: &str) -> String {
    render_terminal_line_with(line, color_enabled())
}

/// Pure core of [`render_terminal_line`]; split out so the coloured
/// path is unit-testable off-TTY (`color_enabled` is cached process
/// state).
fn render_terminal_line_with(line: &str, color: bool) -> String {
    if !color {
        return line.to_string();
    }
    let paint = |code: &str, text: &str| format!("\x1b[{code}m{text}\x1b[0m");
    let bytes = line.as_bytes();
    if bytes.len() > 4 && bytes[0] == b'[' && bytes[2] == b']' {
        let token = bytes[1] as char;
        let rest = &line[3..];
        // `[I] <iso> core: ...`: dim the stamp, colour the source tag.
        if let Some(stripped) = rest.strip_prefix(' ') {
            if let Some((stamp, tail)) = stripped.split_once(' ') {
                if let Some((tag, message)) = tail.split_once(' ') {
                    if let Some(source) = tag.strip_suffix(':') {
                        return format!(
                            "{} {} {} {message}",
                            paint(level_code(token), &line[..3]),
                            paint("2", stamp),
                            paint(source_code(source), tag)
                        );
                    }
                }
                return format!(
                    "{} {} {tail}",
                    paint(level_code(token), &line[..3]),
                    paint("2", stamp)
                );
            }
        }
        return format!("{}{rest}", paint(level_code(token), &line[..3]));
    }
    line.to_string()
}

/// How long a run of repeats may stay folded before a summary is emitted
/// even though nothing different has arrived, so a still-repeating line
/// remains visibly alive instead of going silent.
const FOLD_FLUSH_AFTER: Duration = Duration::from_secs(10);

/// Consecutive-repeat folder for the terminal surface. The first line of a
/// run prints immediately; identical followers (same `key`, timestamps and
/// durations excluded by the caller) are counted, and the run closes with
/// `<first line> [xN]` (N = total occurrences) when a different line
/// arrives, when [`FOLD_FLUSH_AFTER`] elapses, or on [`flush_terminal`].
struct RepeatFolder {
    last_key: Option<String>,
    last_line: String,
    repeats: u64,
    run_started: Option<Instant>,
}

impl RepeatFolder {
    fn new() -> Self {
        Self {
            last_key: None,
            last_line: String::new(),
            repeats: 0,
            run_started: None,
        }
    }

    fn summary(&self) -> Option<String> {
        if self.repeats == 0 {
            return None;
        }
        Some(format!(
            "{} {}",
            render_terminal_line(&self.last_line),
            paint("2", &format!("[x{}]", self.repeats + 1))
        ))
    }

    /// Feeds one line; returns the terminal lines to print now.
    fn push(&mut self, key: &str, line: &str, now: Instant) -> Vec<String> {
        let mut out = Vec::new();
        let same = self.last_key.as_deref() == Some(key);
        let stale = self
            .run_started
            .is_some_and(|started| now.duration_since(started) >= FOLD_FLUSH_AFTER);
        if same && !stale {
            self.repeats += 1;
            return out;
        }
        if let Some(summary) = self.summary() {
            out.push(summary);
        }
        out.push(render_terminal_line(line));
        self.last_key = Some(key.to_string());
        self.last_line = line.to_string();
        self.repeats = 0;
        self.run_started = Some(now);
        out
    }

    fn flush(&mut self) -> Vec<String> {
        let out = self.summary().into_iter().collect();
        self.last_key = None;
        self.repeats = 0;
        self.run_started = None;
        out
    }
}

static TERMINAL: Mutex<Option<RepeatFolder>> = Mutex::new(None);

/// Terminal-safe rendering of a log line. Own log lines are English,
/// but embedded upstream/client messages may carry Chinese, which a
/// terminal without a CJK font - or a legacy GBK console reading UTF-8
/// bytes - turns into mojibake. The terminal copy therefore escapes
/// CJK/fullwidth chars as `\\u{XXXX}` (reversible; symbols like the
/// banner box and warning sign pass through), while the `rust.log`
/// file copy keeps the full UTF-8 text.
pub fn terminal_safe(text: &str) -> String {
    if text.chars().all(|ch| !is_cjk(ch) && !ch.is_control()) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if is_cjk(ch) || ch.is_control() {
            // Control characters (ESC above all) inside an embedded
            // upstream/client message must not reach the terminal raw:
            // they could repaint the screen or forge log lines.
            out.push_str(&format!("\\u{{{:x}}}", ch as u32));
        } else {
            out.push(ch);
        }
    }
    out
}

/// [`terminal_safe`] that lets well-formed SGR sequences (`ESC[...m`,
/// as produced by [`paint`]) through, for the access line whose status
/// is painted by the caller. Callers must sanitize user-derived text
/// first; any other control character is still escaped.
fn terminal_safe_preserving_sgr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            let rest: String = chars.clone().take(12).collect();
            if let Some(end) = rest.find('m') {
                let params = &rest[..end];
                if params.starts_with('[')
                    && params[1..].chars().all(|c| c.is_ascii_digit() || c == ';')
                {
                    out.push(ch);
                    for _ in 0..=end {
                        if let Some(c) = chars.next() {
                            out.push(c);
                        }
                    }
                    continue;
                }
            }
            out.push_str("\\u{1b}");
        } else if is_cjk(ch) || ch.is_control() {
            out.push_str(&format!("\\u{{{:x}}}", ch as u32));
        } else {
            out.push(ch);
        }
    }
    out
}

fn is_cjk(ch: char) -> bool {
    matches!(ch,
        '\u{2e80}'..='\u{9fff}'   // CJK radicals, kana, han
        | '\u{f900}'..='\u{faff}' // compatibility ideographs
        | '\u{ff00}'..='\u{ffef}' // fullwidth forms
    )
}

/// Prints one log line to the shared terminal surface (stdout) as
/// `[level] <iso-utc> core:|access: message`, with level/source colour and
/// repeat folding. `source` is `core` or `access`; `key` decides identity
/// for folding and must exclude volatile fields (timestamp, duration).
/// Core logs and the server's HTTP access log share this one sink, so
/// both streams interleave in a single terminal window and fold
/// against one state.
///
/// The folder lock is held across the actual writes: releasing it
/// between deciding what to print and printing let a concurrent line
/// overtake a pending `[xN]` summary (or split a multi-line summary).
/// Terminal order is therefore lock-acquisition order, and the
/// timestamp is generated inside the lock so stamps never go backwards
/// down the window. Holding the lock across writes trades head-of-line
/// blocking (a stalled stdout stalls log producers, including the
/// access-log middleware before it returns the response) for lines
/// that never interleave; lines are short and stdout is the operator's
/// terminal or a drained pipe in practice. A poisoned lock is
/// recovered rather than dropping the line - logging must not go mute
/// because some earlier caller panicked.
pub fn print_terminal_tagged(source: &str, level: char, key: &str, message: &str) {
    debug_assert!(
        !source.is_empty() && !source.contains([' ', ':', '\n']),
        "source tag must be one token: {source:?}"
    );
    let key = terminal_safe(key);
    let mut guard = TERMINAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let line = terminal_safe(&format_terminal_line(
        source,
        level,
        &iso_utc_now(),
        message,
    ));
    let lines = guard
        .get_or_insert_with(RepeatFolder::new)
        .push(&key, &line, Instant::now());
    write_terminal_lines(&lines);
}

/// One HTTP access record, both exits: `access.log` gets every record
/// complete and plain (`[level] <iso> access: <plain_message>`, no ANSI,
/// no folding - the file is the diagnostic record, same rotation as
/// `rust.log`), and the terminal gets the same line shape with colour
/// and repeat folding (`terminal_message` may carry the painted status).
/// Both copies share one timestamp, generated inside the terminal lock
/// so file order, terminal order and stamps agree. Lock order is
/// terminal -> access file; nothing takes them in the other order.
/// Without `install` (tests, library use) only the terminal copy prints.
pub fn log_access(level: char, key: &str, plain_message: &str, terminal_message: &str) {
    log_access_inner(level, key, plain_message, terminal_message, true);
}

/// [`log_access`] without the file copy, for high-frequency probe/poll
/// traffic (health checks, favicon, admin state polling) whose success
/// lines would otherwise rotate away the access history that matters.
/// The terminal copy (folded) still shows them.
pub fn log_access_terminal_only(
    level: char,
    key: &str,
    plain_message: &str,
    terminal_message: &str,
) {
    log_access_inner(level, key, plain_message, terminal_message, false);
}

fn log_access_inner(
    level: char,
    key: &str,
    plain_message: &str,
    terminal_message: &str,
    to_file: bool,
) {
    let key = terminal_safe(key);
    let plain_message = sanitize_log_text(plain_message, 1024);
    let mut guard = TERMINAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let stamp = iso_utc_now();
    if to_file {
        if let Some(file) = ACCESS_FILE.get() {
            let line = format_terminal_line("access", level, &stamp, &plain_message);
            let mut file = file.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            file.write_line(&line);
        }
    }
    // The terminal message carries our own painted status (SGR); the
    // caller sanitizes user-derived parts (method/path) before painting.
    let line = terminal_safe_preserving_sgr(&format_terminal_line(
        "access",
        level,
        &stamp,
        terminal_message,
    ));
    let lines = guard
        .get_or_insert_with(RepeatFolder::new)
        .push(&key, &line, Instant::now());
    write_terminal_lines(&lines);
}

/// Emits any pending `[xN]` repeat summary. Call before printing a banner
/// or shutting down so the summary is not stranded after unrelated output.
pub fn flush_terminal() {
    let mut guard = TERMINAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let lines = guard.as_mut().map(RepeatFolder::flush).unwrap_or_default();
    write_terminal_lines(&lines);
}

/// Writes rendered lines to stdout. Caller holds the terminal lock, so
/// lines from concurrent core/HTTP producers cannot interleave or
/// reorder. Write errors (closed pipe) drop the line instead of
/// panicking the producer, matching the file sink's contract.
fn write_terminal_lines(lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in lines {
        let _ = writeln!(out, "{line}");
    }
    let _ = out.flush();
}

fn level_token(level: log::Level) -> char {
    match level {
        log::Level::Error => 'E',
        log::Level::Warn => 'W',
        log::Level::Info => 'I',
        log::Level::Debug => 'D',
        log::Level::Trace => 'D',
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ`（UTC）。`T` 分隔让 Dart 的 `DateTime.tryParse` 与
/// 日志解析正则都能直接吃下（`timeutil` 默认用空格，这里换成 ISO 形态）；
/// `Z` 明示 UTC，否则 Dart 按本地时区解析差一个时区。
fn iso_utc_now() -> String {
    format!(
        "{}Z",
        crate::timeutil::format_unix(crate::timeutil::now_secs()).replacen(' ', "T", 1)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fqapi-core-log-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn rotating_file_keeps_backup_and_bounds_current_file() {
        let dir = temp_dir("rotate");
        let mut file = RotatingFile::open(&dir, 60, 1).expect("open");
        for index in 0..12 {
            file.write_line(&format!("line-{index}-xxxxxxxxxxxxxxxx"));
        }
        assert!(file.path().exists(), "current file must exist");
        assert!(
            dir.join(format!("{LOG_FILE_NAME}.1")).exists(),
            "backup must be kept"
        );
        let current = fs::metadata(file.path()).expect("metadata").len();
        assert!(
            current < 60,
            "rotated file must be back under the cap: {current}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotating_file_appends_across_open() {
        let dir = temp_dir("append");
        {
            let mut file = RotatingFile::open(&dir, 1 << 20, 1).expect("open");
            file.write_line("first");
        }
        let mut file = RotatingFile::open(&dir, 1 << 20, 1).expect("reopen");
        file.write_line("second");
        let content = fs::read_to_string(file.path()).expect("read");
        assert!(
            content.contains("first"),
            "reopen must append, not truncate"
        );
        assert!(content.contains("second"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotating_file_named_keeps_its_own_backup() {
        // access.log rotates independently of rust.log, same policy.
        let dir = temp_dir("access-rotate");
        let mut file = RotatingFile::open_named(&dir, ACCESS_LOG_FILE_NAME, 60, 1).expect("open");
        for index in 0..12 {
            file.write_line(&format!("[I] t access: GET /x{index} 200 1ms"));
        }
        assert!(dir.join("access.log").exists());
        assert!(dir.join("access.log.1").exists(), "own backup kept");
        assert!(!dir.join(LOG_FILE_NAME).exists(), "core file untouched");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn line_format_matches_the_dart_parser_shape() {
        // Dart 侧 `_parseHistoryLines` 的正则是 `^\[([DIWE])\] (\S+) ([^:]*): (.*)$`，
        // 这里用等价的手写判定守住同一形态（级别单字符、时间戳无空格、标签无冒号）。
        let record = Record::builder()
            .args(format_args!("boom"))
            .level(log::Level::Warn)
            .target("fqapi_core::upstream")
            .build();
        let line = CoreLogger::format_line(&record);

        // 形态：[W] <iso> core: <target>: <msg>
        assert!(line.starts_with("[W] "), "level token first: {line}");
        let rest = &line[4..];
        let (stamp, tail) = rest.split_once(' ').expect("timestamp then rest");
        assert!(stamp.contains('T'), "ISO timestamp expected: {stamp}");
        assert!(
            !stamp.contains(' '),
            "timestamp must be space-free: {stamp}"
        );
        let (tag, message) = tail.split_once(' ').expect("tag then message");
        assert_eq!(tag, "core:", "tag must be the colon-terminated literal");
        assert!(
            message.starts_with("fqapi_core::upstream: "),
            "target kept in message: {message}"
        );
        assert!(message.ends_with("boom"), "message kept: {message}");
    }

    #[test]
    fn terminal_safe_escapes_cjk_but_keeps_symbols() {
        // Embedded Chinese (upstream/client messages) must not reach a
        // terminal without CJK support as mojibake; the file copy keeps
        // the original. Symbols (banner box, warning sign) pass through.
        assert_eq!(
            terminal_safe("api failed: 缺少参数"),
            "api failed: \\u{7f3a}\\u{5c11}\\u{53c2}\\u{6570}"
        );
        assert_eq!(terminal_safe("⚠ warn ─ │ …"), "⚠ warn ─ │ …");
        assert_eq!(terminal_safe("plain english"), "plain english");
    }

    #[test]
    fn repeat_folder_folds_consecutive_duplicates() {
        let t0 = Instant::now();
        let mut folder = RepeatFolder::new();
        assert_eq!(
            folder.push("a", "[I] t access: GET /x 200 1ms", t0).len(),
            1
        );
        // Same key, different volatile fields: folded, nothing printed.
        assert!(folder
            .push("a", "[I] t access: GET /x 200 9ms", t0)
            .is_empty());
        assert!(folder
            .push("a", "[I] t access: GET /x 200 3ms", t0)
            .is_empty());
        // A different line closes the run with the total count first.
        let out = folder.push("b", "[W] t core: m: slow", t0);
        assert_eq!(out.len(), 2, "summary then the new line: {out:?}");
        assert!(out[0].contains("[x3]"), "total occurrences: {}", out[0]);
        assert!(out[1].contains("slow"));
        // No repeats pending: flush is silent.
        assert!(folder.flush().is_empty());
    }

    #[test]
    fn repeat_folder_flushes_stale_runs_and_on_demand() {
        let t0 = Instant::now();
        let mut folder = RepeatFolder::new();
        folder.push("a", "line-a", t0);
        folder.push("a", "line-a", t0);
        // Still repeating after the interval: summary, then the line again
        // so the operator sees it is alive.
        let out = folder.push("a", "line-a", t0 + FOLD_FLUSH_AFTER);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("[x2]"), "{}", out[0]);
        folder.push("a", "line-a", t0 + FOLD_FLUSH_AFTER);
        let out = folder.flush();
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("[x2]"), "{}", out[0]);
        assert!(folder.flush().is_empty(), "second flush is a no-op");
    }

    #[test]
    fn terminal_line_shape_is_shared_by_core_and_http() {
        // One sink, one term-style shape for both streams, terminal and
        // file alike, so a single window reads as one log.
        assert_eq!(
            format_terminal_line(
                "core",
                'W',
                "2026-12-24T12:00:00",
                "fqapi_core::upstream: slow"
            ),
            "[W] 2026-12-24T12:00:00 core: fqapi_core::upstream: slow"
        );
        assert_eq!(
            format_terminal_line(
                "access",
                'I',
                "2026-12-24T12:00:01",
                "GET /api/v1/search 200 42ms"
            ),
            "[I] 2026-12-24T12:00:01 access: GET /api/v1/search 200 42ms"
        );
    }

    #[test]
    fn terminal_rendering_colours_level_stamp_and_source() {
        let core = render_terminal_line_with(
            "[W] 2026-12-24T12:00:00 core: fqapi_core::upstream: slow [retry]",
            true,
        );
        assert_eq!(
            core,
            "\x1b[33m[W]\x1b[0m \x1b[2m2026-12-24T12:00:00\x1b[0m \
             \x1b[1;36mcore:\x1b[0m fqapi_core::upstream: slow [retry]"
        );
        // HTTP status colour embedded by the caller survives untouched.
        let http = render_terminal_line_with(
            "[I] 2026-12-24T12:00:01 access: GET /x \x1b[32m200\x1b[0m 1ms",
            true,
        );
        assert!(http.contains("\x1b[1;35maccess:\x1b[0m"), "{http:?}");
        assert!(http.contains("\x1b[32m200\x1b[0m"), "{http:?}");
    }

    #[test]
    fn repeat_folder_never_folds_across_streams() {
        // Same text, different source-prefixed keys: both print.
        let t0 = Instant::now();
        let mut folder = RepeatFolder::new();
        assert_eq!(folder.push("core I m: x", "[I] t core: m: x", t0).len(), 1);
        assert_eq!(
            folder.push("access I m: x", "[I] t access: m: x", t0).len(),
            1
        );
    }

    #[test]
    fn sanitize_escapes_control_and_caps_length() {
        assert_eq!(
            sanitize_log_text("a\x1b[31mred\nforged\rline", 100),
            "a\\u{1b}[31mred\\nforged\\rline"
        );
        assert_eq!(sanitize_log_text("abcdef", 3), "abc...");
        assert_eq!(terminal_safe("x\x1b[2Jy"), "x\\u{1b}[2Jy");
    }

    #[test]
    fn envelope_rejection_reads_business_codes_only() {
        let rejected = serde_json::json!({"code": 110001, "message": "denied\nforged"});
        assert_eq!(
            envelope_rejection(&rejected),
            Some((110001, "denied\\nforged".to_string()))
        );
        let upper = serde_json::json!({"Code": 110, "Message": "no"});
        assert_eq!(envelope_rejection(&upper).map(|(c, _)| c), Some(110));
        let base = serde_json::json!({"BaseResp": {"StatusCode": 101144, "StatusMessage": "word"}});
        assert_eq!(envelope_rejection(&base).map(|(c, _)| c), Some(101144));
        assert_eq!(
            envelope_rejection(&serde_json::json!({"code": 0, "data": {}})),
            None
        );
        assert_eq!(envelope_rejection(&serde_json::json!({"data": {}})), None);
        assert_eq!(envelope_rejection(&serde_json::json!([1, 2])), None);
        // Top-level code 0 must not mask a BaseResp rejection.
        let masked = serde_json::json!({"code": 0, "BaseResp": {"StatusCode": 7}});
        assert_eq!(envelope_rejection(&masked).map(|(c, _)| c), Some(7));
        assert_eq!(
            terminal_safe_preserving_sgr("GET /x \x1b[32m200\x1b[0m \x1b[2J"),
            "GET /x \x1b[32m200\x1b[0m \\u{1b}[2J"
        );
    }

    #[test]
    fn rotating_file_bounds_growth_when_rename_fails() {
        // A directory where the backup belongs makes rename fail; the
        // truncate fallback must still bound the current file instead of
        // resetting the size counter and growing without limit.
        let dir = temp_dir("rotate-fail");
        fs::create_dir_all(dir.join(format!("{LOG_FILE_NAME}.1"))).expect("block backup");
        let mut file = RotatingFile::open(&dir, 60, 1).expect("open");
        for index in 0..12 {
            file.write_line(&format!("line-{index}-xxxxxxxxxxxxxxxx"));
        }
        let current = fs::metadata(file.path()).expect("metadata").len();
        assert!(current < 120, "growth stays bounded: {current}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotating_file_truncates_one_huge_line() {
        let dir = temp_dir("huge-line");
        let mut file = RotatingFile::open(&dir, 1 << 20, 1).expect("open");
        file.write_line(&"x".repeat(200_000));
        let content = fs::read_to_string(file.path()).expect("read");
        assert!(content.len() < MAX_LINE_BYTES + 64, "{}", content.len());
        assert!(content.contains("[truncated"), "cut is marked");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn terminal_rendering_is_plain_without_colour() {
        // Tests do not run on a TTY, so colour must be off and the line
        // byte-identical - the machine-readable shape is preserved.
        assert!(!color_enabled());
        let line = "[E] 2026-12-20T01:37:13 core: m: boom";
        assert_eq!(render_terminal_line(line), line);
        assert_eq!(paint("33", "warn"), "warn");
    }
}

// Rust 核心日志：落盘到运行时目录的 `rust.log`，同时镜像到 stdout。
//
// 上游在 Android 上镜像到 logcat（应用读不到自己的 logcat，落盘副本是唯一观测面）。
// 服务端没有 logcat，但容器只采集 stdout，所以镜像目标是 stdout。两条出口同一格式。
//
// 行格式与 Dart 侧 `app.log` 同形（`[级别] ISO标签: 消息`），Dart 因此可以复用同一个
// 解析器；标签固定为 `core`（冒号无关），模块路径放进消息里，避免被解析截断。
//
// `install` 由服务端在启动时调用一次；未安装时 `log` 宏保持 no-op（测试与库使用者
// 不装 logger 也不会报错）。

use std::fs::{self, File, OpenOptions};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use log::{Log, Metadata, Record};

/// 落盘文件名（Dart 侧按同名读取）。
pub const LOG_FILE_NAME: &str = "rust.log";
/// 单文件上限，与 Dart 侧 `app.log` 同一预算。
const MAX_BYTES: u64 = 1 << 20;
/// 备份份数。
const MAX_BACKUPS: usize = 1;

/// 追加写 + 大小轮换的日志文件。
///
/// 独立于全局 logger，因此在主机上也能单测轮换与格式（只有 Android 才装 logger）。
pub struct RotatingFile {
    dir: PathBuf,
    max_bytes: u64,
    max_backups: usize,
    file: Option<File>,
    size: u64,
}

impl RotatingFile {
    pub fn open(dir: &Path, max_bytes: u64, max_backups: usize) -> std::io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join(LOG_FILE_NAME);
        let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self {
            dir: dir.to_path_buf(),
            max_bytes,
            max_backups,
            file: Some(file),
            size,
        })
    }

    /// 当前文件路径。
    pub fn path(&self) -> PathBuf {
        self.dir.join(LOG_FILE_NAME)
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
        let bytes = line.len() as u64 + 1;
        if self.size + bytes > self.max_bytes {
            self.rotate();
        }
        if let Some(file) = self.file.as_mut() {
            let written = file.write_all(line.as_bytes()).is_ok() && file.write_all(b"\n").is_ok();
            if written {
                let _ = file.flush();
                self.size += bytes;
            }
        }
    }

    fn backup_path(&self, index: usize) -> PathBuf {
        self.dir.join(format!("{LOG_FILE_NAME}.{index}"))
    }

    fn rotate(&mut self) {
        // 先关句柄再改名：Windows 上被占用的文件改名会失败。
        self.file = None;
        let _ = fs::remove_file(self.backup_path(self.max_backups));
        for index in (1..self.max_backups).rev() {
            let from = self.backup_path(index);
            if from.exists() {
                let _ = fs::rename(&from, self.backup_path(index + 1));
            }
        }
        let current = self.path();
        if current.exists() {
            let _ = fs::rename(&current, self.backup_path(1));
        }
        self.size = 0;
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

/// 全局 logger：单条落盘出口。
pub struct CoreLogger {
    file: Mutex<RotatingFile>,
}

impl CoreLogger {
    pub fn new(file: RotatingFile) -> Self {
        Self {
            file: Mutex::new(file),
        }
    }

    /// 单条日志的行格式。与 Dart 侧 `app.log` 同形，便于共用解析器。
    pub fn format_line(record: &Record) -> String {
        format!(
            "[{}] {} core: {}: {}",
            level_token(record.level()),
            iso_utc_now(),
            record.target(),
            record.args()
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
        let line = Self::format_line(record);
        if let Ok(mut file) = self.file.lock() {
            file.write_line(&line);
        }
        // Containers read stdout, not a file inside the data volume, so the
        // same line also goes there. The file copy stays plain and complete
        // (it is the diagnostic record); the terminal copy is presentation:
        // level colour plus consecutive-repeat folding, so a polling client
        // or a retry loop cannot bury the lines an operator is watching for.
        let key = format!(
            "{} {} {}",
            level_token(record.level()),
            record.target(),
            record.args()
        );
        print_terminal(&key, &line);
    }

    fn flush(&self) {}
}

/// 全局 logger 的持有者：`log::set_logger` 要 `&'static dyn Log`，而本 crate 未开
/// `log/alloc`（`set_boxed_logger` 用不了），因此用 `OnceLock` 取静态引用。
static LOGGER: OnceLock<CoreLogger> = OnceLock::new();

/// 安装全局 logger：落盘。已在别处安装过则保持原样。
pub fn install(runtime_dir: &Path) {
    let file = match RotatingFile::open(runtime_dir, MAX_BYTES, MAX_BACKUPS) {
        Ok(file) => file,
        // 落盘不可用时保持 no-op，不影响核心启动。
        Err(_) => return,
    };
    let logger = LOGGER.get_or_init(|| CoreLogger::new(file));
    if log::set_logger(logger).is_ok() {
        // 与上游 android_logger 的配置同一级别（Info 及以上）。
        log::set_max_level(log::LevelFilter::Info);
    }
}

/// Whether stdout gets ANSI colour: a real terminal, `NO_COLOR` unset
/// (presence alone disables, per <https://no-color.org>), and `TERM` not
/// `dumb`. Pipes, redirects and `docker logs` therefore stay plain, which
/// also keeps the Dart-parser line shape intact for machine readers.
pub fn color_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        if std::env::var_os("NO_COLOR").is_some() {
            return false;
        }
        if std::env::var("TERM").is_ok_and(|term| term == "dumb") {
            return false;
        }
        if !std::io::stdout().is_terminal() {
            return false;
        }
        enable_windows_vt();
        true
    })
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

fn level_code(token: char) -> &'static str {
    match token {
        'E' => "1;31",
        'W' => "33",
        'I' => "36",
        _ => "2",
    }
}

/// Colourises the leading `[X]` level token and dims the timestamp of a
/// formatted log line; the message itself stays plain for readability.
fn render_terminal_line(line: &str) -> String {
    if !color_enabled() {
        return line.to_string();
    }
    let bytes = line.as_bytes();
    if bytes.len() > 4 && bytes[0] == b'[' && bytes[2] == b']' {
        let token = bytes[1] as char;
        let rest = &line[3..];
        // ` [I] <iso> ...`: dim the timestamp token when present.
        if let Some(stripped) = rest.strip_prefix(' ') {
            if let Some((stamp, tail)) = stripped.split_once(' ') {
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
    if text.chars().all(|ch| !is_cjk(ch)) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if is_cjk(ch) {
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

/// Prints one log line to the terminal surface (stdout) with level colour
/// and repeat folding. `key` decides identity for folding and must exclude
/// volatile fields (timestamp, duration). Shared by core logs and the
/// server's access log so interleaved streams fold against one state.
pub fn print_terminal(key: &str, line: &str) {
    let key = terminal_safe(key);
    let line = terminal_safe(line);
    let lines = match TERMINAL.lock() {
        Ok(mut guard) => {
            guard
                .get_or_insert_with(RepeatFolder::new)
                .push(&key, &line, Instant::now())
        }
        Err(_) => vec![render_terminal_line(&line)],
    };
    for line in lines {
        println!("{line}");
    }
}

/// Emits any pending `[xN]` repeat summary. Call before printing a banner
/// or shutting down so the summary is not stranded after unrelated output.
pub fn flush_terminal() {
    let lines = match TERMINAL.lock() {
        Ok(mut guard) => guard.as_mut().map(RepeatFolder::flush).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    for line in lines {
        println!("{line}");
    }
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

/// `YYYY-MM-DDTHH:MM:SS`（UTC）。`T` 分隔让 Dart 的 `DateTime.tryParse` 与
/// 日志解析正则都能直接吃下（`timeutil` 默认用空格，这里换成 ISO 形态）。
fn iso_utc_now() -> String {
    crate::timeutil::format_unix(crate::timeutil::now_secs()).replacen(' ', "T", 1)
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
    fn terminal_rendering_is_plain_without_colour() {
        // Tests do not run on a TTY, so colour must be off and the line
        // byte-identical - the machine-readable shape is preserved.
        assert!(!color_enabled());
        let line = "[E] 2026-12-20T01:37:13 core: m: boom";
        assert_eq!(render_terminal_line(line), line);
        assert_eq!(paint("33", "warn"), "warn");
    }
}

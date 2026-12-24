//! Terminal presentation: the startup banner and coloured status lines.
//!
//! Colour and repeat folding live in `fqapi_core::core_log` (shared with
//! core logs); this module only decides what the operator sees at startup.
//! Everything degrades to plain text when stdout is not a terminal or
//! `NO_COLOR` is set, so pipes and `docker logs` keep a stable shape.

use std::net::SocketAddr;
use std::time::Duration;

use fqapi_core::core_log::{paint, paint_stderr};

use crate::config::Config;

/// One `label  value` row of the banner; labels are padded to a column.
fn row(label: &str, value: &str) -> String {
    format!("{label:<13}{value}")
}

/// Builds the banner lines (without trailing newline). Pure, so the layout
/// is unit-tested; colour is applied by the caller through `paint`, which
/// is a no-op off-terminal.
/// Formats a startup duration the way operators read it: milliseconds
/// under a second, one decimal above.
pub fn format_startup(elapsed: Duration) -> String {
    if elapsed < Duration::from_secs(1) {
        format!("{}ms", elapsed.as_millis())
    } else {
        format!("{:.2}s", elapsed.as_secs_f64())
    }
}

pub fn banner_lines(cfg: &Config, bound: SocketAddr, startup: Duration) -> Vec<String> {
    let on_off = |on: bool| if on { "on" } else { "off" };
    let rows = [
        row("Listening", &format!("http://{bound}")),
        row("Admin", &format!("http://{bound}/admin")),
        row("Data dir", &cfg.data_dir.display().to_string()),
        row("Tokens", &cfg.tokens.len().to_string()),
        row("Startup", &format!("{} (ready)", format_startup(startup))),
        row("Anonymous", on_off(cfg.anonymous_read)),
        row(
            "Deadline",
            &format!(
                "{}s    Concurrency  {}",
                cfg.timeout.as_secs(),
                cfg.max_concurrency
            ),
        ),
        row(
            "Account",
            &format!(
                "routes {} · write {}",
                on_off(cfg.account_routes),
                on_off(cfg.account_write && cfg.account_routes)
            ),
        ),
    ];
    let title = format!("fanqie-api-collection v{}", env!("CARGO_PKG_VERSION"));
    let inner = rows
        .iter()
        .map(|r| r.chars().count())
        .max()
        .unwrap_or(0)
        .max(title.chars().count() + 2);
    let mut lines = Vec::with_capacity(rows.len() + 4);
    lines.push(String::new());
    lines.push(format!(
        "╭─ {} {}╮",
        paint_stderr("1;36", &title),
        "─".repeat(inner - title.chars().count() + 1)
    ));
    for r in &rows {
        let pad = inner - r.chars().count();
        lines.push(format!("│  {r}{}  │", " ".repeat(pad)));
    }
    lines.push(format!("╰{}╯", "─".repeat(inner + 4)));
    // Warnings sit below the box, yellow, one short line each: these are
    // the switches that change the security posture, not decoration.
    if cfg.anonymous_read {
        lines.push(paint_stderr(
            "33",
            "  ⚠ anonymous read is ON — most routes need no token",
        ));
    }
    if cfg.account_routes {
        lines.push(paint_stderr(
            "33",
            "  ⚠ account routes ON — /api/v1/account/* forwards a user's upstream cookie \
             (--no-account-routes to refuse)",
        ));
    }
    if cfg.account_write && cfg.account_routes {
        lines.push(paint_stderr(
            "33",
            "  ⚠ account write ON — shelf/progress/comment writes modify the user's Fanqie account",
        ));
    }
    lines
}

/// Prints the startup banner to stderr (the historical stream for the
/// listening line; core/access logs own stdout).
pub fn print_banner(cfg: &Config, bound: SocketAddr, startup: Duration) {
    // Close any folded core-log run first so its [xN] summary lands above
    // the banner, not stranded after it.
    fqapi_core::core_log::flush_terminal();
    for line in banner_lines(cfg, bound, startup) {
        eprintln!("{line}");
    }
    eprintln!();
}

/// Access-log level token + status colour by status class: 5xx error,
/// 4xx warning, everything else info; the status itself is green/yellow/
/// red so a wall of 200s scans differently from failures.
pub fn access_level(status: u16) -> char {
    match status {
        500..=599 => 'E',
        400..=499 => 'W',
        _ => 'I',
    }
}

pub fn paint_status(status: u16) -> String {
    let code = match status {
        500..=599 => "1;31",
        400..=499 => "33",
        _ => "32",
    };
    paint(code, &status.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

    fn config() -> Config {
        Config {
            data_dir: PathBuf::from("./data-video-test"),
            listen: "127.0.0.1:18921".parse().expect("addr"),
            tokens: vec!["fqtest".to_string()],
            anonymous_read: false,
            max_concurrency: 60,
            timeout: Duration::from_secs(60),
            cors_origins: Vec::new(),
            upstream_origin: String::new(),
            pretty_json: false,
            gzip_json: false,
            account_routes: true,
            account_write: false,
        }
    }

    #[test]
    fn banner_is_a_closed_box_with_aligned_rows() {
        let cfg = config();
        let lines = banner_lines(&cfg, cfg.listen, Duration::from_millis(1234));
        let text = lines.join("\n");
        assert!(text.contains("fanqie-api-collection v"), "{text}");
        assert!(
            text.contains("Listening    http://127.0.0.1:18921"),
            "{text}"
        );
        assert!(
            text.contains("Admin        http://127.0.0.1:18921/admin"),
            "{text}"
        );
        assert!(
            text.contains("Account      routes on · write off"),
            "{text}"
        );
        // Every box row has the same visible width (tests run off-TTY, so
        // no ANSI codes disturb the count).
        let widths: Vec<usize> = lines
            .iter()
            .filter(|l| l.starts_with(['╭', '│', '╰']))
            .map(|l| l.chars().count())
            .collect();
        assert!(
            widths.windows(2).all(|w| w[0] == w[1]),
            "box rows must align: {widths:?}\n{text}"
        );
        // Account routes on => exactly one warning line below the box.
        assert_eq!(text.matches('⚠').count(), 1, "{text}");
    }

    #[test]
    fn banner_warnings_follow_the_switches() {
        let mut cfg = config();
        cfg.account_routes = false;
        let text = banner_lines(&cfg, cfg.listen, Duration::from_millis(1234)).join("\n");
        assert!(!text.contains('⚠'), "all off, no warnings: {text}");
        cfg.anonymous_read = true;
        cfg.account_routes = true;
        cfg.account_write = true;
        let text = banner_lines(&cfg, cfg.listen, Duration::from_millis(1234)).join("\n");
        assert_eq!(text.matches('⚠').count(), 3, "{text}");
        assert!(text.contains("routes on · write on"), "{text}");
    }

    #[test]
    fn startup_duration_formats_by_magnitude() {
        assert_eq!(format_startup(Duration::from_millis(42)), "42ms");
        assert_eq!(format_startup(Duration::from_millis(1234)), "1.23s");
        assert_eq!(format_startup(Duration::from_secs(12)), "12.00s");
    }

    #[test]
    fn access_levels_follow_status_class() {
        assert_eq!(access_level(200), 'I');
        assert_eq!(access_level(401), 'W');
        assert_eq!(access_level(503), 'E');
        assert_eq!(paint_status(200), "200", "plain off-terminal");
    }
}

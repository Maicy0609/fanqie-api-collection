//! Server configuration: command-line flags with environment fallbacks.
//!
//! Deliberately hand-rolled rather than pulling in an argument parser: the flag
//! set is small and fixed, and this crate's dependency budget is spent on the
//! HTTP layer instead.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

pub const USAGE: &str = "\
fqapi-server - HTTP front end for fqapi_core

Usage: fqapi-server [options]
       fqapi-server login [--data-dir <path>] [--browser <path>]
                          [--timeout-secs <n>] [--renew]
         Open a dedicated Chrome/Edge window (isolated profile under the
         data dir) at fanqienovel.com/main/writer/login, wait for login (QR scan works in
         the web page), then store the cookie encrypted as cookie.enc.
         --renew relaunches the kept profile headless to refresh it.
         FQ_BROWSER overrides browser discovery.

Options:
  --data-dir <path>        Runtime data directory (default ./data)
  --listen <addr:port>     Listen address (default 127.0.0.1:18921)
  --token <token>          API token; repeatable or comma-separated
  --anonymous-read         Open non-exception paths without a token (including /metrics)
  --cors-origin <origin>   Allowed CORS origin; repeatable or comma-separated
  --gzip-json              gzip JSON over 256 bytes when the client accepts it
  --account=<mode>         Account routes: off (refuse /api/v1/account/*),
                           read (default; read-only collection), or write
                           (also enable account writes, cookie-personalized
                           recommend and login-bound writes; these modify
                           the user's Fanqie account)
  -h, --help               Print this help and exit

Environment (tokens/CORS merge with flags; other values fill gaps):
  FQ_DATA_DIR  FQ_LISTEN  FQ_API_TOKENS  FQ_ANONYMOUS_READ
  FQ_CORS_ORIGINS  FQ_GZIP_JSON  FQ_ACCOUNT
  FQ_MAX_CONCURRENCY  Dispatch concurrency cap (default 60, env only)
  FQ_TIMEOUT_SECS     Dispatch deadline seconds (default 60, env only)
  FQ_UPSTREAM_ORIGIN  Redirect ordinary upstream calls (offline testing;
                      account routes excluded; env only)
  FQ_SIGN_PROFILE     Main-chain signing profile: default v041003 (APK
                      7.4.7.32 six-header envelope, per-aid constants,
                      registration included, X-Neptune without aid);
                      legacy restores the v04.04.05 envelope
  Legacy env still honoured when FQ_ACCOUNT/--account is unset:
  FQ_ACCOUNT_ROUTES=0 (off) and FQ_ACCOUNT_WRITE=1 (write).
";

#[derive(Debug, Clone)]
pub struct Config {
    pub data_dir: PathBuf,
    pub listen: SocketAddr,
    /// Accepted bearer tokens. Empty means "refuse to start": an open listener
    /// would let anyone spend this host's device identities.
    pub tokens: Vec<String>,
    pub anonymous_read: bool,
    pub max_concurrency: usize,
    pub timeout: Duration,
    /// Empty means "no CORS layer"; native clients do not need one.
    pub cors_origins: Vec<String>,
    /// Offline test seam, passed straight to the core. Empty in normal use.
    pub upstream_origin: String,
    /// gzip `application/json` responses over 256 bytes for clients that send
    /// `Accept-Encoding`, including large admin API JSON. Off by default.
    pub gzip_json: bool,
    /// Serve `/api/v1/account/*`, which forwards a user's upstream cookie.
    /// On by default for compatibility; operators who do not need account
    /// capture should turn it off (`--account=off`).
    pub account_routes: bool,
    /// Account writes. Default off (opt-in: they modify the user's
    /// account); also requires account routes to be enabled.
    pub account_write: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AccountMode {
    Off,
    Read,
    Write,
}

impl AccountMode {
    fn parse(raw: &str) -> Result<Self, String> {
        Self::parse_named(raw, "--account")
    }
    fn parse_named(raw: &str, name: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" => Ok(Self::Off),
            "read" => Ok(Self::Read),
            "write" => Ok(Self::Write),
            other => Err(format!("{name} must be off, read or write: {other}")),
        }
    }
}

pub enum ParseOutcome {
    Run(Box<Config>),
    Help,
}

/// Parses the process arguments and environment.
pub fn parse() -> Result<ParseOutcome, String> {
    parse_from(std::env::args().skip(1), |key| std::env::var(key).ok())
}

/// Testable core of [`parse`]: arguments and environment are injected.
pub fn parse_from(
    args: impl IntoIterator<Item = String>,
    env: impl Fn(&str) -> Option<String>,
) -> Result<ParseOutcome, String> {
    let mut data_dir: Option<String> = None;
    let mut listen: Option<String> = None;
    let mut tokens: Vec<String> = Vec::new();
    let mut anonymous_read = false;
    let mut cors_origins: Vec<String> = Vec::new();
    let mut gzip_json = false;
    let mut account: Option<AccountMode> = None;

    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| -> Result<String, String> {
            args.next().ok_or_else(|| format!("{name} needs a value"))
        };
        if let Some(mode) = arg.strip_prefix("--account=") {
            account = Some(AccountMode::parse(mode)?);
            continue;
        }
        match arg.as_str() {
            "-h" | "--help" => return Ok(ParseOutcome::Help),
            "--data-dir" => data_dir = Some(value("--data-dir")?),
            "--listen" => listen = Some(value("--listen")?),
            "--token" => push_list(&mut tokens, &value("--token")?),
            "--anonymous-read" => anonymous_read = true,
            "--cors-origin" => push_list(&mut cors_origins, &value("--cors-origin")?),
            "--gzip-json" => gzip_json = true,
            "--account" => account = Some(AccountMode::parse(&value("--account")?)?),
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    let data_dir = data_dir
        .or_else(|| env("FQ_DATA_DIR"))
        .unwrap_or_else(|| "data".to_string());
    let listen = listen
        .or_else(|| env("FQ_LISTEN"))
        .unwrap_or_else(|| "127.0.0.1:18921".to_string());
    let listen: SocketAddr = listen
        .parse()
        .map_err(|_| format!("--listen is not an address:port: {listen}"))?;

    if let Some(raw) = env("FQ_API_TOKENS") {
        push_list(&mut tokens, &raw);
    }
    if !anonymous_read {
        anonymous_read = matches!(env("FQ_ANONYMOUS_READ").as_deref(), Some("1" | "true"));
    }
    if !gzip_json {
        gzip_json = matches!(env("FQ_GZIP_JSON").as_deref(), Some("1" | "true"));
    }
    let account = match account {
        Some(mode) => mode,
        None => match env("FQ_ACCOUNT").filter(|v| !v.trim().is_empty()) {
            Some(raw) => AccountMode::parse_named(&raw, "FQ_ACCOUNT")?,
            // Legacy env names, honoured only when the merged knob is unset.
            None if matches!(
                env("FQ_ACCOUNT_ROUTES")
                    .as_deref()
                    .map(|v| v.trim().to_ascii_lowercase())
                    .as_deref(),
                Some("0" | "false" | "no" | "off")
            ) =>
            {
                AccountMode::Off
            }
            None if matches!(env("FQ_ACCOUNT_WRITE").as_deref(), Some("1" | "true")) => {
                AccountMode::Write
            }
            None => AccountMode::Read,
        },
    };
    if let Some(raw) = env("FQ_CORS_ORIGINS") {
        push_list(&mut cors_origins, &raw);
    }

    let max_concurrency = match env("FQ_MAX_CONCURRENCY") {
        Some(raw) => raw
            .parse()
            .map_err(|_| format!("FQ_MAX_CONCURRENCY is not a number: {raw}"))?,
        None => 60,
    };
    if max_concurrency == 0 {
        return Err("FQ_MAX_CONCURRENCY must be at least 1".to_string());
    }

    let timeout_secs = match env("FQ_TIMEOUT_SECS") {
        Some(raw) => raw
            .parse()
            .map_err(|_| format!("FQ_TIMEOUT_SECS is not a number: {raw}"))?,
        None => 60,
    };
    if timeout_secs == 0 {
        return Err("FQ_TIMEOUT_SECS must be at least 1 second".to_string());
    }

    Ok(ParseOutcome::Run(Box::new(Config {
        data_dir: PathBuf::from(data_dir),
        listen,
        tokens,
        anonymous_read,
        max_concurrency,
        timeout: Duration::from_secs(timeout_secs),
        cors_origins,
        upstream_origin: env("FQ_UPSTREAM_ORIGIN").unwrap_or_default(),
        gzip_json,
        account_routes: account != AccountMode::Off,
        account_write: account == AccountMode::Write,
    })))
}

/// Accepts both `--token a --token b` and `--token a,b`.
fn push_list(target: &mut Vec<String>, raw: &str) {
    for part in raw.split(',') {
        let part = part.trim();
        if !part.is_empty() && !target.iter().any(|existing| existing == part) {
            target.push(part.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str], env: &[(&str, &str)]) -> Result<Config, String> {
        let env: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        match parse_from(args.iter().map(std::string::ToString::to_string), |key| {
            env.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
        })? {
            ParseOutcome::Run(cfg) => Ok(*cfg),
            ParseOutcome::Help => Err("help".to_string()),
        }
    }

    #[test]
    fn defaults_are_loopback_and_conservative() {
        let cfg = run(&[], &[]).expect("defaults");
        assert_eq!(cfg.listen.to_string(), "127.0.0.1:18921");
        assert_eq!(cfg.data_dir.to_str(), Some("data"));
        assert_eq!(cfg.max_concurrency, 60);
        assert_eq!(cfg.timeout, Duration::from_secs(60));
        assert!(cfg.tokens.is_empty(), "no token is configured by default");
        assert!(!cfg.anonymous_read);
        assert!(cfg.cors_origins.is_empty());
    }

    #[test]
    fn account_mode_defaults_to_read_and_merges_the_old_switches() {
        let cfg = run(&[], &[]).expect("defaults");
        assert!(cfg.account_routes && !cfg.account_write, "default is read");

        for (args, routes, write) in [
            (vec!["--account=off"], false, false),
            (vec!["--account", "read"], true, false),
            (vec!["--account=write"], true, true),
        ] {
            let cfg = run(&args, &[]).expect("flag");
            assert_eq!((cfg.account_routes, cfg.account_write), (routes, write));
        }
        assert!(run(&["--account=full"], &[]).is_err());
        assert!(
            run(&["--no-account-routes"], &[]).is_err(),
            "old flag removed"
        );
        assert!(run(&["--account-write"], &[]).is_err(), "old flag removed");
        assert!(
            run(&["--experimental-account-write"], &[]).is_err(),
            "legacy alias removed"
        );

        let cfg = run(&[], &[("FQ_ACCOUNT", "write")]).expect("env");
        assert!(cfg.account_routes && cfg.account_write);
        // Legacy env names still work when the merged knob is unset.
        for value in ["0", "false", "no", "off", " FALSE "] {
            let cfg = run(&[], &[("FQ_ACCOUNT_ROUTES", value)]).expect("env");
            assert!(!cfg.account_routes, "{value} must disable account routes");
        }
        let cfg = run(&[], &[("FQ_ACCOUNT_WRITE", "1")]).expect("env");
        assert!(cfg.account_write);
        assert!(
            !run(&[], &[("FQ_EXPERIMENTAL_ACCOUNT_WRITE", "1")])
                .expect("env")
                .account_write,
            "legacy env alias removed"
        );
        // The merged knob wins over legacy env.
        let cfg = run(
            &["--account=read"],
            &[("FQ_ACCOUNT_WRITE", "1"), ("FQ_ACCOUNT_ROUTES", "0")],
        )
        .expect("flag wins");
        assert!(cfg.account_routes && !cfg.account_write);
        // Env merged knob also wins over legacy env; empty FQ_ACCOUNT is unset.
        let cfg = run(&[], &[("FQ_ACCOUNT", "off"), ("FQ_ACCOUNT_WRITE", "1")]).expect("env wins");
        assert!(!cfg.account_routes && !cfg.account_write);
        assert!(
            run(&[], &[("FQ_ACCOUNT", "")])
                .expect("empty")
                .account_routes
        );
        assert!(run(&[], &[("FQ_ACCOUNT", "full")]).is_err());
        assert!(run(&["--account="], &[]).is_err());
        assert!(run(&["--account"], &[]).is_err());
        // Legacy double-set: off wins (routes closed either way).
        let cfg = run(
            &[],
            &[("FQ_ACCOUNT_ROUTES", "0"), ("FQ_ACCOUNT_WRITE", "1")],
        )
        .expect("legacy both");
        assert!(!cfg.account_routes && !cfg.account_write);
        // Affirmative/unknown legacy routes value must not close routes.
        for value in ["1", "true", "yes", "maybe"] {
            assert!(
                run(&[], &[("FQ_ACCOUNT_ROUTES", value)])
                    .expect("env")
                    .account_routes
            );
        }
        // Repeated --account: last wins.
        assert!(
            run(&["--account=off", "--account=write"], &[])
                .expect("repeat")
                .account_write
        );
    }

    #[test]
    fn tokens_accept_repeats_and_commas_without_duplicates() {
        let cfg = run(&["--token", "a,b", "--token", "b", "--token", "c"], &[]).expect("tokens");
        assert_eq!(cfg.tokens, vec!["a", "b", "c"]);
    }

    #[test]
    fn gzip_is_opt_in_and_pretty_json_is_gone() {
        assert!(!run(&[], &[]).expect("defaults").gzip_json);
        assert!(run(&["--gzip-json"], &[]).expect("flag").gzip_json);
        assert!(
            run(&[], &[("FQ_GZIP_JSON", "true")])
                .expect("env")
                .gzip_json
        );
        assert!(run(&["--pretty-json"], &[]).is_err(), "flag removed");
    }

    #[test]
    fn flags_win_over_environment() {
        let cfg = run(
            &["--listen", "0.0.0.0:9000"],
            &[("FQ_LISTEN", "127.0.0.1:1"), ("FQ_TIMEOUT_SECS", "99")],
        )
        .expect("flags");
        assert_eq!(cfg.listen.to_string(), "0.0.0.0:9000");
        assert_eq!(cfg.timeout, Duration::from_secs(99), "timeout is env-only");
    }

    #[test]
    fn environment_fills_the_gaps() {
        let cfg = run(
            &[],
            &[
                ("FQ_API_TOKENS", "x,y"),
                ("FQ_ANONYMOUS_READ", "1"),
                ("FQ_CORS_ORIGINS", "https://a.example"),
                ("FQ_UPSTREAM_ORIGIN", "http://127.0.0.1:1"),
            ],
        )
        .expect("env");
        assert_eq!(cfg.tokens, vec!["x", "y"]);
        assert!(cfg.anonymous_read);
        assert_eq!(cfg.cors_origins, vec!["https://a.example"]);
        assert_eq!(cfg.upstream_origin, "http://127.0.0.1:1");
    }

    #[test]
    fn a_flag_missing_its_value_is_an_error() {
        assert!(run(&["--token"], &[]).is_err());
        assert!(run(&["--listen"], &[]).is_err());
    }

    #[test]
    fn unknown_arguments_and_zero_limits_are_rejected() {
        assert!(run(&["--nope"], &[]).is_err());
        assert!(run(&["--max-concurrency", "5"], &[]).is_err(), "env only");
        assert!(run(&["--timeout", "5"], &[]).is_err(), "env only");
        assert!(
            run(&["--upstream-origin", "http://x"], &[]).is_err(),
            "env only"
        );
        assert!(run(&[], &[("FQ_MAX_CONCURRENCY", "0")]).is_err());
        assert!(run(&[], &[("FQ_TIMEOUT_SECS", "0")]).is_err());
        assert!(run(&["--listen", "not-an-address"], &[]).is_err());
    }
}

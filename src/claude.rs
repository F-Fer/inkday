//! Claude subscription usage (Pro/Max plan limits).
//!
//! Claude subscriptions have no public usage API, but Claude Code reports the current limits with
//! every reply. So inkday runs Claude Code headless with a one-word prompt (a few hundred tokens,
//! no tools, no project context) and reads the `rate_limit_event` from its JSON output.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::config::ClaudeConfig;

/// Claude Code can be slow to start on a small Pi.
const TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    /// Percentage of the limit used, 0-100.
    pub used_pct: f64,
    pub resets_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    /// The rolling 5-hour session limit.
    pub session: Option<Limit>,
    /// The weekly limit across all models.
    pub weekly: Option<Limit>,
}

/// Where to look for Claude Code when `command` is not set in the config.
fn find_claude() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join("claude"))
                .collect()
        })
        .unwrap_or_default();
    candidates.push(PathBuf::from("/var/lib/inkday/.local/bin/claude"));
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(Path::new(&home).join(".local/bin/claude"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

pub fn fetch(cfg: &ClaudeConfig) -> Result<Usage> {
    let program = if cfg.command.trim().is_empty() {
        find_claude().context(
            "Claude Code is not installed; run the inkday install script again to add it",
        )?
    } else {
        PathBuf::from(cfg.command.trim())
    };
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_dir())
        .unwrap_or_else(std::env::temp_dir);

    let mut child = Command::new(&program)
        .args([
            "-p",
            "ok",
            "--model",
            "haiku",
            "--output-format",
            "stream-json",
            "--verbose",
            "--max-turns",
            "1",
            "--tools",
            "",
            "--system-prompt",
            "Reply with the single word ok.",
            "--strict-mcp-config",
            "--mcp-config",
            r#"{"mcpServers":{}}"#,
            "--setting-sources",
            "",
            "--disable-slash-commands",
            "--no-session-persistence",
        ])
        // A clean environment, so no other credentials or settings leak in.
        .env_clear()
        .env(
            "PATH",
            std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into()),
        )
        .env("HOME", &home)
        .env("CLAUDE_CODE_OAUTH_TOKEN", cfg.oauth_token.trim())
        // Updates come from the install script, not from background downloads.
        .env("DISABLE_AUTOUPDATER", "1")
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
        .current_dir(&home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("starting {}", program.display()))?;

    let mut stdout = child.stdout.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");
    let out = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            break;
        }
        if start.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Claude Code did not answer within {} s", TIMEOUT.as_secs());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();

    let report = parse_stream(&out);
    if let Some(usage) = report.usage {
        return Ok(usage);
    }
    let detail = report
        .error
        .or_else(|| {
            err.lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "no usage information in Claude Code's output".into());
    let lower = detail.to_lowercase();
    if [
        "401",
        "403",
        "invalid api key",
        "oauth",
        "token",
        "/login",
        "authenticat",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        bail!("Claude token rejected ({detail}); create a new one with `claude setup-token`");
    }
    bail!("Claude Code: {detail}");
}

#[derive(Debug, Default)]
struct Report {
    usage: Option<Usage>,
    error: Option<String>,
}

fn limit(v: &Value) -> Option<Limit> {
    let used = v.get("utilization")?.as_f64()?;
    let resets_at = v
        .get("resetsAt")
        .and_then(Value::as_i64)
        .and_then(|s| DateTime::from_timestamp(s, 0));
    Some(Limit {
        used_pct: (used * 100.0).clamp(0.0, 100.0),
        resets_at,
    })
}

/// Reads Claude Code's `--output-format stream-json` output.
fn parse_stream(out: &str) -> Report {
    let mut report = Report::default();
    let mut session = None;
    let mut weekly = None;
    let mut seen = false;
    for line in out.lines() {
        let Ok(msg) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match msg.get("type").and_then(Value::as_str) {
            Some("rate_limit_event") => {
                let Some(info) = msg.get("rate_limit_info") else {
                    continue;
                };
                seen = true;
                if let Some(w) = info.get("unifiedWindows") {
                    session = w.get("five_hour").and_then(limit).or(session);
                    weekly = w.get("seven_day").and_then(limit).or(weekly);
                } else {
                    match info.get("rateLimitType").and_then(Value::as_str) {
                        Some("five_hour") => session = limit(info).or(session),
                        Some("seven_day") => weekly = limit(info).or(weekly),
                        _ => {}
                    }
                }
            }
            Some("result") if msg.get("is_error").and_then(Value::as_bool) == Some(true) => {
                report.error = msg
                    .get("result")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| {
                        msg.get("subtype")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    });
            }
            _ => {}
        }
    }
    if seen && (session.is_some() || weekly.is_some()) {
        report.usage = Some(Usage { session, weekly });
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rate_limit_event() {
        let out = r#"{"type":"system","subtype":"init","model":"claude-haiku"}
not json
{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","resetsAt":1796389800,"rateLimitType":"five_hour","unifiedWindows":{"five_hour":{"utilization":0.39,"resetsAt":1796389800,"status":"allowed"},"seven_day":{"utilization":0.06,"resetsAt":1796922000,"status":"allowed"}}}}
{"type":"result","subtype":"success","is_error":false,"result":"ok"}"#;
        let u = parse_stream(out).usage.unwrap();
        let s = u.session.unwrap();
        assert!((s.used_pct - 39.0).abs() < 1e-9);
        assert_eq!(s.resets_at.unwrap().timestamp(), 1796389800);
        assert!((u.weekly.unwrap().used_pct - 6.0).abs() < 1e-9);
    }

    #[test]
    fn falls_back_to_single_window() {
        let out = r#"{"type":"rate_limit_event","rate_limit_info":{"rateLimitType":"seven_day","utilization":1.0,"resetsAt":1796922000,"status":"rejected"}}"#;
        let u = parse_stream(out).usage.unwrap();
        assert_eq!(u.session, None);
        assert_eq!(u.weekly.unwrap().used_pct, 100.0);
    }

    #[test]
    fn reports_errors() {
        let out = r#"{"type":"result","subtype":"success","is_error":true,"result":"Invalid API key · Please run /login"}"#;
        let r = parse_stream(out);
        assert!(r.usage.is_none());
        assert_eq!(
            r.error.as_deref(),
            Some("Invalid API key · Please run /login")
        );
    }
}

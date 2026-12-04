//! Claude subscription usage (Pro/Max plan limits).
//!
//! Uses the same endpoint Claude Code's `/usage` screen reads. It is not a documented public API,
//! so the response is parsed leniently and the panel simply disappears if it stops working.

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde_json::Value;

const URL: &str = "https://api.anthropic.com/api/oauth/usage";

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

pub fn fetch(agent: &ureq::Agent, token: &str) -> Result<Usage> {
    let mut resp = agent
        .get(URL)
        .header("Authorization", &format!("Bearer {}", token.trim()))
        .header("anthropic-beta", "oauth-2025-04-20")
        .config()
        .http_status_as_error(false)
        .build()
        .call()
        .context("contacting api.anthropic.com")?;
    let status = resp.status();
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    if status == 401 || status == 403 {
        bail!("Claude token rejected (HTTP {status}); create a new one with `claude setup-token`");
    }
    if !status.is_success() {
        bail!(
            "Claude usage request failed: HTTP {status}: {}",
            body.chars().take(200).collect::<String>()
        );
    }
    let json: Value = serde_json::from_str(&body).context("Claude usage response is not JSON")?;
    let usage = parse(&json);
    if usage.session.is_none() && usage.weekly.is_none() {
        bail!("Claude usage response has an unexpected format");
    }
    Ok(usage)
}

fn limit(v: &Value) -> Option<Limit> {
    let used = v.get("utilization")?.as_f64()?;
    let resets_at = v
        .get("resets_at")
        .and_then(Value::as_str)
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc));
    Some(Limit {
        used_pct: used.clamp(0.0, 100.0),
        resets_at,
    })
}

pub fn parse(json: &Value) -> Usage {
    Usage {
        session: json.get("five_hour").and_then(limit),
        weekly: json.get("seven_day").and_then(limit),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_usage() {
        let j: Value = serde_json::from_str(
            r#"{"five_hour":{"utilization":42.0,"resets_at":"2026-12-04T15:00:00.123+00:00"},
                "seven_day":{"utilization":7.5,"resets_at":"2026-12-08T09:00:00+00:00"},
                "seven_day_opus":null,"extra":{"foo":1}}"#,
        )
        .unwrap();
        let u = parse(&j);
        assert_eq!(u.session.as_ref().unwrap().used_pct, 42.0);
        assert_eq!(
            u.weekly.as_ref().unwrap().resets_at.unwrap().to_rfc3339(),
            "2026-12-08T09:00:00+00:00"
        );
    }

    #[test]
    fn tolerates_missing_reset() {
        let j: Value =
            serde_json::from_str(r#"{"five_hour":{"utilization":0,"resets_at":null}}"#).unwrap();
        let u = parse(&j);
        assert_eq!(
            u.session,
            Some(Limit {
                used_pct: 0.0,
                resets_at: None
            })
        );
        assert_eq!(u.weekly, None);
    }
}

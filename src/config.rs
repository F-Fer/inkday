use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::NaiveTime;
use serde::Deserialize;

/// Where `inkday` looks for its config when `--config` is not given.
pub const DEFAULT_PATHS: &[&str] = &["/etc/inkday/config.toml", "config.toml"];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// IANA time zone, e.g. "Europe/Berlin".
    pub timezone: String,
    #[serde(default)]
    pub display: DisplayConfig,
    #[serde(default)]
    pub schedule: ScheduleConfig,
    pub weather: WeatherConfig,
    #[serde(default)]
    pub calendar: CalendarConfig,
    #[serde(default)]
    pub claude: ClaudeConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayConfig {
    /// Panel driver. Currently supported: "waveshare_7in5_v1".
    #[serde(default = "default_model")]
    pub model: String,
    /// Rotate the picture by 180 degrees (for mounting the panel upside down).
    #[serde(default)]
    pub flip: bool,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            model: default_model(),
            flip: false,
        }
    }
}

fn default_model() -> String {
    "waveshare_7in5_v1".into()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleConfig {
    /// Minutes between refreshes.
    #[serde(default = "default_refresh")]
    pub refresh_minutes: u32,
    /// Also refresh the moment a calendar event starts or ends.
    #[serde(default = "default_true")]
    pub refresh_on_event_change: bool,
    /// No refreshes between these times ("HH:MM"). Leave both out to refresh around the clock.
    pub quiet_from: Option<String>,
    pub quiet_until: Option<String>,
}

impl Default for ScheduleConfig {
    fn default() -> Self {
        Self {
            refresh_minutes: default_refresh(),
            refresh_on_event_change: true,
            quiet_from: Some("00:00".into()),
            quiet_until: Some("06:00".into()),
        }
    }
}

fn default_refresh() -> u32 {
    15
}

fn default_true() -> bool {
    true
}

impl ScheduleConfig {
    pub fn quiet_hours(&self) -> Result<Option<(NaiveTime, NaiveTime)>> {
        match (&self.quiet_from, &self.quiet_until) {
            (None, None) => Ok(None),
            (Some(a), Some(b)) => Ok(Some((parse_hhmm(a)?, parse_hhmm(b)?))),
            _ => bail!("schedule: set both quiet_from and quiet_until, or neither"),
        }
    }
}

fn parse_hhmm(s: &str) -> Result<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M")
        .with_context(|| format!("invalid time {s:?}, expected HH:MM"))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeatherConfig {
    /// Shown in the weather panel, e.g. "Munich".
    pub location_name: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalendarConfig {
    /// Secret iCal addresses (Google Calendar: Settings > your calendar > Integrate calendar).
    #[serde(default)]
    pub ical_urls: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaudeConfig {
    /// OAuth token from `claude setup-token`. Leave empty to hide the Claude panel.
    #[serde(default)]
    pub oauth_token: String,
    /// Path to the Claude Code executable. Empty: look in PATH and where the installer puts it.
    #[serde(default)]
    pub command: String,
}

impl Config {
    pub fn load(explicit: Option<&Path>) -> Result<(Config, PathBuf)> {
        let path = match explicit {
            Some(p) => p.to_path_buf(),
            None => DEFAULT_PATHS
                .iter()
                .map(PathBuf::from)
                .find(|p| p.exists())
                .with_context(|| {
                    format!(
                        "no config file found (looked in {})",
                        DEFAULT_PATHS.join(", ")
                    )
                })?,
        };
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let cfg: Config =
            toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        cfg.validate()?;
        Ok((cfg, path))
    }

    fn validate(&self) -> Result<()> {
        self.tz()?;
        self.schedule.quiet_hours()?;
        if self.schedule.refresh_minutes == 0 {
            bail!("schedule.refresh_minutes must be at least 1");
        }
        if self.display.model != "waveshare_7in5_v1" {
            bail!(
                "display.model {:?} is not supported (supported: waveshare_7in5_v1)",
                self.display.model
            );
        }
        Ok(())
    }

    pub fn tz(&self) -> Result<chrono_tz::Tz> {
        self.timezone
            .parse()
            .map_err(|_| anyhow::anyhow!("unknown timezone {:?}", self.timezone))
    }
}

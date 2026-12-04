//! Fetching data, deciding when to refresh, and driving the display.

use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;

use crate::calendar::{self, Event};
use crate::claude::{self, Usage};
use crate::config::Config;
use crate::render::canvas::{Canvas, Fonts};
use crate::render::{self, ClaudePanel, Screen};
use crate::weather::{self, Weather};

/// The latest successful result of a data source, plus the most recent error.
struct Source<T> {
    name: &'static str,
    value: Option<(T, DateTime<Utc>)>,
    error: Option<(String, DateTime<Utc>)>,
    /// Older data than this is not shown at all.
    max_age: TimeDelta,
}

impl<T> Source<T> {
    fn new(name: &'static str, max_age: TimeDelta) -> Self {
        Source {
            name,
            value: None,
            error: None,
            max_age,
        }
    }

    fn update(&mut self, result: Result<T>) {
        let now = Utc::now();
        match result {
            Ok(v) => {
                self.value = Some((v, now));
                self.error = None;
            }
            Err(e) => {
                log::warn!("{}: {e:#}", self.name);
                // Keep the time of the first failure in a row.
                let since = self.error.as_ref().map(|(_, t)| *t).unwrap_or(now);
                self.error = Some((format!("{e:#}"), since));
            }
        }
    }

    fn get(&self) -> Option<&T> {
        self.value
            .as_ref()
            .filter(|(_, t)| Utc::now() - *t <= self.max_age)
            .map(|(v, _)| v)
    }

    /// A short notice if the last attempt failed.
    fn notice(&self, tz: Tz) -> Option<String> {
        let (_, since) = self.error.as_ref()?;
        Some(match self.value {
            Some((_, t)) => format!(
                "{} offline, data from {}",
                self.name,
                t.with_timezone(&tz).format("%H:%M")
            ),
            None => format!(
                "{} offline since {}",
                self.name,
                since.with_timezone(&tz).format("%H:%M")
            ),
        })
    }
}

pub struct App {
    cfg: Config,
    tz: Tz,
    fonts: Fonts,
    agent: ureq::Agent,
    calendar: Source<Vec<Event>>,
    weather: Source<Weather>,
    claude: Source<Usage>,
}

impl App {
    pub fn new(cfg: Config) -> Result<App> {
        Ok(App {
            tz: cfg.tz()?,
            cfg,
            fonts: Fonts::load()?,
            agent: calendar::agent(),
            calendar: Source::new("Calendar", TimeDelta::hours(24)),
            weather: Source::new("Weather", TimeDelta::hours(12)),
            claude: Source::new("Claude", TimeDelta::hours(6)),
        })
    }

    pub fn now(&self) -> DateTime<Tz> {
        Utc::now().with_timezone(&self.tz)
    }

    fn start_of_day(&self, t: DateTime<Tz>) -> DateTime<Tz> {
        let d = t.date_naive().and_hms_opt(0, 0, 0).unwrap();
        self.tz.from_local_datetime(&d).earliest().unwrap_or(t)
    }

    pub fn refresh_data(&mut self) {
        let now = self.now();
        let from = self.start_of_day(now);
        let to = self.start_of_day(from + TimeDelta::hours(50)); // end of tomorrow
        if !self.cfg.calendar.ical_urls.is_empty() {
            let r = calendar::fetch_events(
                &self.agent,
                &self.cfg.calendar.ical_urls,
                self.tz,
                from,
                to,
            );
            self.calendar.update(r);
        }
        let r = weather::fetch(&self.agent, &self.cfg.weather, self.tz, now);
        self.weather.update(r);
        if !self.cfg.claude.oauth_token.trim().is_empty() {
            let r = claude::fetch(&self.cfg.claude);
            self.claude.update(r);
        }
    }

    pub fn render(&self) -> Canvas {
        let now = self.now();
        let no_calendar = self.cfg.calendar.ical_urls.is_empty();
        let mut notices: Vec<String> = Vec::new();
        notices.extend(self.calendar.notice(self.tz));
        notices.extend(self.weather.notice(self.tz));
        let claude = if self.cfg.claude.oauth_token.trim().is_empty() {
            ClaudePanel::Hidden
        } else if let Some(u) = self.claude.get() {
            notices.extend(self.claude.notice(self.tz));
            ClaudePanel::Usage(u)
        } else if self
            .claude
            .error
            .as_ref()
            .is_some_and(|(e, _)| e.contains("token rejected"))
        {
            ClaudePanel::Unavailable(
                "Token expired: run `claude setup-token` and update the config",
            )
        } else if self
            .claude
            .error
            .as_ref()
            .is_some_and(|(e, _)| e.contains("not installed"))
        {
            ClaudePanel::Unavailable("Claude Code is not installed on this device")
        } else {
            ClaudePanel::Unavailable("Usage not available right now")
        };
        let empty: Vec<Event> = Vec::new();
        let screen = Screen {
            now,
            events: if no_calendar {
                Some(&empty)
            } else {
                self.calendar.get().map(|v| v.as_slice())
            },
            weather: self.weather.get(),
            claude,
            notices,
        };
        let canvas = render::render(&self.fonts, &screen);
        if self.cfg.display.flip {
            canvas.flipped()
        } else {
            canvas
        }
    }

    /// When the next refresh should happen after `now`.
    pub fn next_refresh(&self, now: DateTime<Tz>) -> DateTime<Tz> {
        let s = &self.cfg.schedule;
        let step = TimeDelta::minutes(s.refresh_minutes as i64);
        // Align to the interval (e.g. :00, :15, :30, :45), relative to midnight.
        let midnight = self.start_of_day(now);
        let n = ((now - midnight).num_seconds() / step.num_seconds()) + 1;
        let mut next = midnight + step * n as i32;
        if s.refresh_on_event_change
            && let Some(events) = self.calendar.get()
        {
            let change = events
                .iter()
                .filter(|e| !e.all_day)
                .flat_map(|e| [e.start, e.end])
                .filter(|t| *t > now)
                .min();
            if let Some(t) = change {
                next = next.min(t);
            }
        }
        // Always redraw shortly after midnight so the date is right.
        let tomorrow = self.start_of_day(midnight + TimeDelta::hours(26));
        next = next.min(tomorrow + TimeDelta::seconds(5));
        self.skip_quiet_hours(next)
    }

    fn skip_quiet_hours(&self, t: DateTime<Tz>) -> DateTime<Tz> {
        let Ok(Some((from, until))) = self.cfg.schedule.quiet_hours() else {
            return t;
        };
        if !in_quiet(t.time(), from, until) {
            return t;
        }
        // Move to the end of the quiet period (today or tomorrow).
        let mut day = t.date_naive();
        if until <= t.time() {
            day = day.succ_opt().unwrap_or(day);
        }
        self.tz
            .from_local_datetime(&day.and_time(until))
            .earliest()
            .unwrap_or(t)
    }

    /// Main loop: refresh data, redraw when the picture changed, sleep until the next refresh.
    pub fn run(&mut self, mut show: impl FnMut(&Canvas) -> Result<()>) -> ! {
        let mut last_shown: Option<Vec<bool>> = None;
        loop {
            let now = self.now();
            self.refresh_data();
            let canvas = self.render();
            let bits = canvas_bits(&canvas);
            if last_shown.as_ref() != Some(&bits) {
                match show(&canvas) {
                    Ok(()) => {
                        log::info!("display updated");
                        last_shown = Some(bits);
                    }
                    Err(e) => log::error!("display update failed: {e:#}"),
                }
            } else {
                log::info!("nothing changed, display left alone");
            }
            let next = self.next_refresh(now.max(self.now()));
            log::info!("next refresh at {}", next.format("%a %H:%M:%S"));
            sleep_until(next);
        }
    }
}

fn in_quiet(t: NaiveTime, from: NaiveTime, until: NaiveTime) -> bool {
    if from <= until {
        from <= t && t < until
    } else {
        t >= from || t < until
    }
}

fn canvas_bits(c: &Canvas) -> Vec<bool> {
    (0..c.height)
        .flat_map(|y| (0..c.width).map(move |x| (x, y)))
        .map(|(x, y)| c.is_black(x, y))
        .collect()
}

/// Sleeps in short steps so that a changed system clock (e.g. after NTP sync) is noticed.
fn sleep_until(t: DateTime<Tz>) {
    loop {
        let left = t.with_timezone(&Utc) - Utc::now();
        if left <= TimeDelta::zero() {
            return;
        }
        let step = left
            .to_std()
            .unwrap_or_default()
            .min(Duration::from_secs(30));
        std::thread::sleep(step);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::*;

    fn app(quiet: Option<(&str, &str)>) -> App {
        let cfg = Config {
            timezone: "Europe/Berlin".into(),
            display: DisplayConfig::default(),
            schedule: ScheduleConfig {
                refresh_minutes: 15,
                refresh_on_event_change: true,
                quiet_from: quiet.map(|q| q.0.into()),
                quiet_until: quiet.map(|q| q.1.into()),
            },
            weather: WeatherConfig {
                location_name: "X".into(),
                latitude: 0.0,
                longitude: 0.0,
            },
            calendar: CalendarConfig::default(),
            claude: ClaudeConfig::default(),
        };
        App::new(cfg).unwrap()
    }

    fn at(h: u32, m: u32) -> DateTime<Tz> {
        chrono_tz::Europe::Berlin
            .with_ymd_and_hms(2026, 12, 4, h, m, 7)
            .unwrap()
    }

    #[test]
    fn schedule_aligns_and_respects_quiet_hours() {
        let a = app(Some(("00:00", "06:00")));
        assert_eq!(
            a.next_refresh(at(12, 3)),
            chrono_tz::Europe::Berlin
                .with_ymd_and_hms(2026, 12, 4, 12, 15, 0)
                .unwrap()
        );
        assert_eq!(
            a.next_refresh(at(23, 50)),
            chrono_tz::Europe::Berlin
                .with_ymd_and_hms(2026, 12, 5, 6, 0, 0)
                .unwrap()
        );
        let a = app(Some(("22:00", "07:00")));
        assert_eq!(
            a.next_refresh(at(21, 50)),
            chrono_tz::Europe::Berlin
                .with_ymd_and_hms(2026, 12, 5, 7, 0, 0)
                .unwrap()
        );
        let a = app(None);
        assert_eq!(
            a.next_refresh(at(23, 50)),
            chrono_tz::Europe::Berlin
                .with_ymd_and_hms(2026, 12, 5, 0, 0, 0)
                .unwrap()
        );
    }
}

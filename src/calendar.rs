//! Minimal iCalendar (RFC 5545) reader: enough for Google Calendar's secret iCal feeds,
//! including recurring events, exceptions (EXDATE) and moved/cancelled instances (RECURRENCE-ID).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub title: String,
    pub location: Option<String>,
    pub start: DateTime<Tz>,
    pub end: DateTime<Tz>,
    pub all_day: bool,
}

/// Download every feed and return the events overlapping `[from, to)`, sorted by start.
pub fn fetch_events(
    agent: &ureq::Agent,
    urls: &[String],
    tz: Tz,
    from: DateTime<Tz>,
    to: DateTime<Tz>,
) -> Result<Vec<Event>> {
    let mut all = Vec::new();
    for (i, url) in urls.iter().enumerate() {
        let url = url.trim().replacen("webcal://", "https://", 1);
        let body = agent
            .get(&url)
            .call()
            .and_then(|mut r| {
                r.body_mut()
                    .with_config()
                    .limit(32 * 1024 * 1024)
                    .read_to_string()
            })
            .with_context(|| format!("downloading calendar #{}", i + 1))?;
        let events = parse_ics(&body, tz, from, to)
            .with_context(|| format!("reading calendar #{}", i + 1))?;
        all.extend(events);
    }
    all.sort_by(|a, b| (a.start, !a.all_day, &a.title).cmp(&(b.start, !b.all_day, &b.title)));
    all.dedup();
    Ok(all)
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent(concat!("inkday/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

// ---------------------------------------------------------------------------------------------
// Parsing

#[derive(Debug, Clone)]
struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Prop {
    fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
}

type Component = Vec<Prop>;

fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = raw.strip_prefix(' ').or_else(|| raw.strip_prefix('\t'))
            && let Some(last) = lines.last_mut()
        {
            last.push_str(rest);
            continue;
        }
        if !raw.is_empty() {
            lines.push(raw.to_string());
        }
    }
    lines
}

fn parse_prop(line: &str) -> Option<Prop> {
    // Find the first ':' that is not inside a quoted parameter value.
    let mut in_quotes = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.trim().to_ascii_uppercase();
    let params = parts
        .filter_map(|p| {
            let (k, v) = p.split_once('=')?;
            Some((
                k.trim().to_ascii_uppercase(),
                v.trim_matches('"').to_string(),
            ))
        })
        .collect();
    Some(Prop {
        name,
        params,
        value: value.to_string(),
    })
}

fn vevents(text: &str) -> Vec<Component> {
    let mut out = Vec::new();
    let mut current: Option<Component> = None;
    let mut nested = 0usize; // e.g. VALARM inside VEVENT
    for line in unfold(text) {
        let Some(prop) = parse_prop(&line) else {
            continue;
        };
        match (
            prop.name.as_str(),
            prop.value.trim().to_ascii_uppercase().as_str(),
        ) {
            ("BEGIN", "VEVENT") if current.is_none() => current = Some(Vec::new()),
            ("BEGIN", _) if current.is_some() => nested += 1,
            ("END", "VEVENT") if nested == 0 => {
                if let Some(c) = current.take() {
                    out.push(c);
                }
            }
            ("END", _) if current.is_some() => nested = nested.saturating_sub(1),
            _ => {
                if nested == 0
                    && let Some(c) = current.as_mut()
                {
                    c.push(prop);
                }
            }
        }
    }
    out
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push(' '),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// A DATE or DATE-TIME value, resolved to an instant in a concrete zone.
#[derive(Debug, Clone, Copy)]
struct When {
    at: DateTime<Tz>,
    all_day: bool,
}

fn resolve_local(tz: Tz, naive: NaiveDateTime) -> Result<DateTime<Tz>> {
    tz.from_local_datetime(&naive)
        .earliest()
        // Inside a DST gap: shift forward by an hour.
        .or_else(|| {
            tz.from_local_datetime(&(naive + TimeDelta::hours(1)))
                .earliest()
        })
        .ok_or_else(|| anyhow!("cannot resolve local time {naive} in {tz}"))
}

fn parse_when(
    value: &str,
    tzid: Option<&str>,
    value_type: Option<&str>,
    default_tz: Tz,
) -> Result<When> {
    let v = value.trim();
    let zone = tzid
        .and_then(|id| id.trim_start_matches('/').parse::<Tz>().ok())
        .unwrap_or(default_tz);
    if value_type.is_some_and(|t| t.eq_ignore_ascii_case("DATE")) || v.len() == 8 {
        let d =
            NaiveDate::parse_from_str(v, "%Y%m%d").with_context(|| format!("bad date {v:?}"))?;
        return Ok(When {
            at: resolve_local(default_tz, d.and_hms_opt(0, 0, 0).unwrap())?,
            all_day: true,
        });
    }
    if let Some(utc) = v.strip_suffix('Z') {
        let n = NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S")
            .with_context(|| format!("bad date-time {v:?}"))?;
        return Ok(When {
            at: Utc.from_utc_datetime(&n).with_timezone(&zone),
            all_day: false,
        });
    }
    let n = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S")
        .with_context(|| format!("bad date-time {v:?}"))?;
    Ok(When {
        at: resolve_local(zone, n)?,
        all_day: false,
    })
}

fn parse_when_prop(p: &Prop, default_tz: Tz) -> Result<When> {
    parse_when(&p.value, p.param("TZID"), p.param("VALUE"), default_tz)
}

/// Parses an RFC 5545 DURATION such as "PT1H30M" or "P1D".
fn parse_duration(s: &str) -> Option<TimeDelta> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let s = s.strip_prefix('P')?;
    let mut total = 0i64;
    let mut num = String::new();
    let mut in_time = false;
    for c in s.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => num.push(c),
            unit => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                total += n * match (unit, in_time) {
                    ('W', _) => 7 * 86400,
                    ('D', _) => 86400,
                    ('H', true) => 3600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
            }
        }
    }
    Some(TimeDelta::seconds(if neg { -total } else { total }))
}

struct RawEvent {
    uid: String,
    title: String,
    location: Option<String>,
    start: When,
    duration: TimeDelta,
    rrule: Option<String>,
    exdates: Vec<DateTime<Tz>>,
    rdates: Vec<DateTime<Tz>>,
    recurrence_id: Option<DateTime<Tz>>,
    cancelled: bool,
}

fn raw_event(c: &Component, tz: Tz) -> Result<RawEvent> {
    let get = |n: &str| c.iter().find(|p| p.name == n);
    let start = parse_when_prop(get("DTSTART").context("event without DTSTART")?, tz)?;
    let duration = if let Some(end) = get("DTEND") {
        parse_when_prop(end, tz)?.at - start.at
    } else if let Some(d) = get("DURATION").and_then(|p| parse_duration(&p.value)) {
        d
    } else if start.all_day {
        TimeDelta::days(1)
    } else {
        TimeDelta::zero()
    };
    let mut exdates = Vec::new();
    let mut rdates = Vec::new();
    for p in c {
        let target = match p.name.as_str() {
            "EXDATE" => &mut exdates,
            "RDATE"
                if p.param("VALUE")
                    .is_none_or(|v| !v.eq_ignore_ascii_case("PERIOD")) =>
            {
                &mut rdates
            }
            _ => continue,
        };
        for v in p.value.split(',') {
            target.push(parse_when(v, p.param("TZID"), p.param("VALUE"), tz)?.at);
        }
    }
    Ok(RawEvent {
        uid: get("UID").map(|p| p.value.clone()).unwrap_or_default(),
        title: get("SUMMARY")
            .map(|p| unescape(&p.value))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "(No title)".into()),
        location: get("LOCATION")
            .map(|p| unescape(&p.value))
            .filter(|s| !s.is_empty()),
        start,
        duration: duration.max(TimeDelta::zero()),
        rrule: get("RRULE").map(|p| p.value.clone()),
        exdates,
        rdates,
        recurrence_id: get("RECURRENCE-ID")
            .map(|p| parse_when_prop(p, tz))
            .transpose()?
            .map(|w| w.at),
        cancelled: get("STATUS").is_some_and(|p| p.value.trim().eq_ignore_ascii_case("CANCELLED")),
    })
}

/// Start times of a recurring event within `[from, to]`.
fn expand(ev: &RawEvent, from: DateTime<Tz>, to: DateTime<Tz>) -> Result<Vec<DateTime<Tz>>> {
    let zone = ev.start.at.timezone();
    let rz = rrule::Tz::Tz(zone);
    let dt_start = ev.start.at.with_timezone(&rz);
    let rule_text = ev.rrule.as_deref().unwrap_or_default();

    // UNTIL is handled separately: Google writes it either as UTC or as a bare date, and the
    // rrule crate wants it in UTC whenever DTSTART has a zone.
    let mut until = None;
    let parts: Vec<&str> = rule_text
        .split(';')
        .filter(|part| match part.split_once('=') {
            Some((k, v)) if k.eq_ignore_ascii_case("UNTIL") => {
                until = Some(v.to_string());
                false
            }
            _ => !part.trim().is_empty(),
        })
        .collect();
    let mut rule: rrule::RRule<rrule::Unvalidated> = parts
        .join(";")
        .parse()
        .map_err(|e| anyhow!("RRULE {rule_text:?}: {e}"))?;
    if let Some(u) = until {
        let mut when = parse_when(&u, None, None, zone)?;
        if when.all_day {
            when.at += TimeDelta::days(1) - TimeDelta::seconds(1);
        }
        rule = rule.until(when.at.with_timezone(&rrule::Tz::UTC));
    }
    let rule = rule
        .validate(dt_start)
        .map_err(|e| anyhow!("RRULE {rule_text:?}: {e}"))?;
    let mut set = rrule::RRuleSet::new(dt_start).rrule(rule);
    for d in &ev.exdates {
        set = set.exdate(d.with_timezone(&rz));
    }
    for d in &ev.rdates {
        set = set.rdate(d.with_timezone(&rz));
    }
    let set = set
        .after((from - TimeDelta::seconds(1)).with_timezone(&rz))
        .before((to + TimeDelta::seconds(1)).with_timezone(&rz));
    let result = set.all(2000);
    Ok(result
        .dates
        .into_iter()
        .map(|d| d.with_timezone(&zone))
        .collect())
}

pub fn parse_ics(text: &str, tz: Tz, from: DateTime<Tz>, to: DateTime<Tz>) -> Result<Vec<Event>> {
    if !text.contains("BEGIN:VCALENDAR") {
        bail!("not an iCalendar file (check the URL)");
    }
    let mut raws = Vec::new();
    for c in vevents(text) {
        match raw_event(&c, tz) {
            Ok(r) => raws.push(r),
            Err(e) => log::warn!("skipping unreadable event: {e:#}"),
        }
    }

    // Instances that were moved or cancelled individually: (UID, original start).
    let overridden: HashSet<(String, i64)> = raws
        .iter()
        .filter_map(|r| r.recurrence_id.map(|id| (r.uid.clone(), id.timestamp())))
        .collect();

    // Events may have started before `from` and still be running, so look back a bit further.
    let longest = raws
        .iter()
        .map(|r| r.duration)
        .max()
        .unwrap_or_default()
        .min(TimeDelta::days(60));
    let search_from = from - longest;

    let mut out = Vec::new();
    let mut seen: HashMap<(String, i64), ()> = HashMap::new();
    for r in &raws {
        if r.cancelled {
            continue;
        }
        let starts = if r.rrule.is_some() && r.recurrence_id.is_none() {
            match expand(r, search_from, to) {
                Ok(s) => s,
                Err(e) => {
                    log::warn!("cannot expand recurring event {:?}: {e:#}", r.title);
                    vec![r.start.at]
                }
            }
        } else {
            vec![r.start.at]
        };
        for s in starts {
            if r.recurrence_id.is_none() && overridden.contains(&(r.uid.clone(), s.timestamp())) {
                continue;
            }
            if seen
                .insert((r.uid.clone() + &r.title, s.timestamp()), ())
                .is_some()
                && !r.uid.is_empty()
            {
                continue;
            }
            let (start, end) = if r.start.all_day {
                // All-day events are dates, not instants: keep them on the same calendar days.
                let d = s.with_timezone(&tz).date_naive();
                let days = (r.duration.num_hours() as f64 / 24.0).round().max(1.0) as i64;
                (
                    resolve_local(tz, d.and_hms_opt(0, 0, 0).unwrap())?,
                    resolve_local(
                        tz,
                        (d + TimeDelta::days(days)).and_hms_opt(0, 0, 0).unwrap(),
                    )?,
                )
            } else {
                (s.with_timezone(&tz), (s + r.duration).with_timezone(&tz))
            };
            let overlaps = start < to && (end > from || (end == start && start >= from));
            if overlaps {
                out.push(Event {
                    title: r.title.clone(),
                    location: r.location.clone(),
                    start,
                    end,
                    all_day: r.start.all_day,
                });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn berlin() -> Tz {
        "Europe/Berlin".parse().unwrap()
    }

    fn day(y: i32, m: u32, d: u32) -> DateTime<Tz> {
        berlin().with_ymd_and_hms(y, m, d, 0, 0, 0).unwrap()
    }

    const SAMPLE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n\
BEGIN:VEVENT\r\nUID:a\r\nDTSTART;TZID=Europe/Berlin:20261204T090000\r\nDTEND;TZID=Europe/Berlin:20261204T100000\r\nSUMMARY:Standup with a very long\r\n  title\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:b\r\nDTSTART;VALUE=DATE:20261204\r\nDTEND;VALUE=DATE:20261205\r\nSUMMARY:Holiday\\, yay\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:c\r\nDTSTART;TZID=Europe/Berlin:20261101T180000\r\nDTEND;TZID=Europe/Berlin:20261101T190000\r\nRRULE:FREQ=WEEKLY;BYDAY=FR;UNTIL=20261231T225959Z\r\nEXDATE;TZID=Europe/Berlin:20261211T180000\r\nSUMMARY:Climbing\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nEND:VALARM\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:c\r\nRECURRENCE-ID;TZID=Europe/Berlin:20261218T180000\r\nDTSTART;TZID=Europe/Berlin:20261218T200000\r\nDTEND;TZID=Europe/Berlin:20261218T210000\r\nSUMMARY:Climbing (late)\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:d\r\nDTSTART:20261204T170000Z\r\nDURATION:PT30M\r\nSUMMARY:Call\r\nSTATUS:CONFIRMED\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:e\r\nDTSTART:20261204T120000Z\r\nSUMMARY:Cancelled thing\r\nSTATUS:CANCELLED\r\nEND:VEVENT\r\n\
END:VCALENDAR\r\n";

    #[test]
    fn parses_a_day() {
        let ev = parse_ics(SAMPLE, berlin(), day(2026, 12, 4), day(2026, 12, 5)).unwrap();
        let titles: Vec<_> = ev.iter().map(|e| e.title.as_str()).collect();
        assert!(titles.contains(&"Standup with a very long title"));
        assert!(titles.contains(&"Holiday, yay"));
        assert!(titles.contains(&"Climbing"));
        assert!(titles.contains(&"Call"));
        assert!(!titles.contains(&"Cancelled thing"));
        let call = ev.iter().find(|e| e.title == "Call").unwrap();
        assert_eq!(call.start.format("%H:%M").to_string(), "18:00");
        assert_eq!((call.end - call.start).num_minutes(), 30);
        let hol = ev.iter().find(|e| e.all_day).unwrap();
        assert_eq!(hol.start, day(2026, 12, 4));
        assert_eq!(hol.end, day(2026, 12, 5));
    }

    #[test]
    fn handles_exdate_and_moved_instances() {
        let ev = parse_ics(SAMPLE, berlin(), day(2026, 12, 11), day(2026, 12, 12)).unwrap();
        assert!(
            ev.iter().all(|e| e.title != "Climbing"),
            "EXDATE ignored: {ev:?}"
        );
        let ev = parse_ics(SAMPLE, berlin(), day(2026, 12, 18), day(2026, 12, 19)).unwrap();
        let names: Vec<_> = ev
            .iter()
            .map(|e| (e.title.as_str(), e.start.format("%H:%M").to_string()))
            .collect();
        assert_eq!(names, vec![("Climbing (late)", "20:00".to_string())]);
        let ev = parse_ics(SAMPLE, berlin(), day(2027, 1, 1), day(2027, 1, 2)).unwrap();
        assert!(ev.iter().all(|e| e.title != "Climbing"), "UNTIL ignored");
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("PT1H30M"), Some(TimeDelta::minutes(90)));
        assert_eq!(parse_duration("P1D"), Some(TimeDelta::days(1)));
        assert_eq!(parse_duration("P1W"), Some(TimeDelta::weeks(1)));
    }
}

//! The dashboard layout.
//!
//! Designed for the 7.5" V1 panel, which draws thin strokes unreliably: all text is at least
//! 22 px in SemiBold or Bold, there are no hairlines, and shapes are solid or outlined at 3 px.

pub mod canvas;
pub mod icons;

use chrono::{DateTime, Datelike, TimeDelta};
use chrono_tz::Tz;

use crate::calendar::Event;
use crate::claude::{Limit, Usage};
use crate::weather::Weather;
use canvas::{Canvas, Fonts, Ink, ellipsize, text_width, tidy, wrap};

pub const WIDTH: u32 = 640;
pub const HEIGHT: u32 = 384;

const MARGIN: f32 = 24.0;
const RIGHT: f32 = WIDTH as f32 - MARGIN;
const RULE_Y: i32 = 118;
const RULE_H: i32 = 4;
const EVENTS_TOP: f32 = 136.0;
/// Top of the Claude band at the bottom.
const CLAUDE_TOP: f32 = 300.0;

/// Text sizes. Nothing smaller than `SMALL` is drawn.
const DAY: f32 = 56.0;
const BIG: f32 = 28.0;
const MID: f32 = 24.0;
const SMALL: f32 = 22.0;

const ROW_H: f32 = 38.0;
const TIME_W: f32 = 96.0;

pub enum ClaudePanel<'a> {
    Hidden,
    Unavailable(&'a str),
    Usage(&'a Usage),
}

pub struct Screen<'a> {
    pub now: DateTime<Tz>,
    /// Events from the start of today to the end of tomorrow; `None` if never loaded.
    pub events: Option<&'a [Event]>,
    pub weather: Option<&'a Weather>,
    pub claude: ClaudePanel<'a>,
    /// Short status lines, e.g. "Weather offline since 12:15".
    pub notices: Vec<String>,
}

pub fn render(fonts: &Fonts, s: &Screen) -> Canvas {
    let mut c = Canvas::new(WIDTH, HEIGHT);
    header(&mut c, fonts, s);
    c.hline(
        MARGIN as i32,
        RULE_Y,
        (RIGHT - MARGIN) as i32,
        RULE_H,
        Ink::Black,
    );
    let claude_shown = !matches!(s.claude, ClaudePanel::Hidden);
    let mut bottom = if claude_shown {
        CLAUDE_TOP - 14.0
    } else {
        HEIGHT as f32 - 16.0
    };
    if !s.notices.is_empty() {
        let text = ellipsize(&fonts.bold, SMALL, &s.notices.join(", "), RIGHT - MARGIN);
        c.text(&fonts.bold, SMALL, MARGIN, bottom - 4.0, &text, Ink::Black);
        bottom -= 34.0;
    }
    agenda(&mut c, fonts, s, bottom);
    if claude_shown {
        claude(&mut c, fonts, s);
    }
    c
}

fn fmt_temp(t: f64) -> String {
    let r = t.round() as i64;
    if r < 0 {
        format!("\u{2212}{}°", -r)
    } else {
        format!("{r}°")
    }
}

fn hm(t: &DateTime<Tz>) -> String {
    t.format("%H:%M").to_string()
}

fn text_right(
    c: &mut Canvas,
    font: &fontdue::Font,
    size: f32,
    right: f32,
    y: f32,
    text: &str,
    ink: Ink,
) {
    let w = text_width(font, size, text);
    c.text(font, size, right - w, y, text, ink);
}

// ---------------------------------------------------------------------------------------------

fn header(c: &mut Canvas, f: &Fonts, s: &Screen) {
    let weekday = s.now.format("%A").to_string();
    c.text(&f.bold, DAY, MARGIN - 2.0, 62.0, &weekday, Ink::Black);
    let date = format!("{} {}", s.now.day(), s.now.format("%B"));
    c.text(&f.bold, BIG, MARGIN, 100.0, &date, Ink::Black);

    let Some(w) = s.weather else {
        text_right(c, &f.bold, MID, RIGHT, 62.0, "No weather", Ink::Black);
        return;
    };
    let icon = 76;
    let ix = RIGHT as i32 - icon;
    icons::weather_icon(c, w.sky, w.is_day, ix, 12, icon, 5.0);
    text_right(
        c,
        &f.bold,
        DAY,
        ix as f32 - 12.0,
        66.0,
        &fmt_temp(w.temp),
        Ink::Black,
    );

    // Today's high and low, plus the chance of rain when it is worth knowing, under the
    // temperature so it never runs into the icon (fog and rain draw below the cloud).
    let right = ix as f32 - 12.0;
    let hl = format!("{} / {}", fmt_temp(w.today_max), fmt_temp(w.today_min));
    let line = if w.today_precip_prob >= 30 {
        format!("{hl}   Rain {}%", w.today_precip_prob)
    } else {
        hl
    };
    text_right(c, &f.bold, MID, right, 100.0, &line, Ink::Black);
}

// ---------------------------------------------------------------------------------------------

fn agenda(c: &mut Canvas, f: &Fonts, s: &Screen, bottom: f32) {
    let x = MARGIN;
    let width = RIGHT - MARGIN;
    let Some(events) = s.events else {
        c.text(
            &f.bold,
            BIG,
            x,
            EVENTS_TOP + 30.0,
            "Calendar not available",
            Ink::Black,
        );
        return;
    };
    let today = s.now.date_naive();
    let tomorrow = today + TimeDelta::days(1);
    let on = |e: &&Event, d: chrono::NaiveDate| {
        let start = e.start.date_naive();
        let last = (e.end - TimeDelta::seconds(1)).date_naive().max(start);
        start <= d && d <= last
    };
    let all_day: Vec<&Event> = events
        .iter()
        .filter(|e| e.all_day && on(e, today))
        .collect();
    let today_timed: Vec<&Event> = events
        .iter()
        .filter(|e| !e.all_day && e.end > s.now && e.start.date_naive() <= today)
        .collect();
    let tomorrow_timed: Vec<&Event> = events
        .iter()
        .filter(|e| !e.all_day && e.start.date_naive() == tomorrow)
        .collect();

    let mut y = all_day_pills(c, f, &all_day, x, EVENTS_TOP, width, bottom);

    // With nothing left today, look ahead to tomorrow instead.
    let (list, label) = if !today_timed.is_empty() {
        (today_timed, None)
    } else if !tomorrow_timed.is_empty() {
        (tomorrow_timed, Some("Tomorrow"))
    } else {
        let msg = if all_day.is_empty() {
            "Nothing planned"
        } else {
            "Nothing else today"
        };
        if y + ROW_H <= bottom + 6.0 {
            c.text(&f.bold, BIG, x, y + 30.0, msg, Ink::Black);
        }
        return;
    };
    if let Some(label) = label {
        if y + 30.0 + ROW_H > bottom + 6.0 {
            return;
        }
        c.text(&f.bold, MID, x, y + 24.0, label, Ink::Black);
        y += 30.0;
    }

    let fit = ((bottom + 6.0 - y) / ROW_H).floor().max(0.0) as usize;
    let shown = list.len().min(fit);
    for (i, e) in list.iter().take(shown).enumerate() {
        // The last row that fits also says how many did not.
        let hidden = list.len() - shown;
        let more = (i + 1 == shown && hidden > 0).then(|| format!("+{hidden} more"));
        event_row(c, f, e, s.now, y, more.as_deref());
        y += ROW_H;
    }
}

/// All-day events as solid black pills with white text. Returns the y below them.
fn all_day_pills(
    c: &mut Canvas,
    f: &Fonts,
    events: &[&Event],
    x: f32,
    y: f32,
    width: f32,
    bottom: f32,
) -> f32 {
    if events.is_empty() {
        return y;
    }
    let h = 34.0;
    let pad = 14.0;
    let (mut cx, mut cy) = (x - 6.0, y);
    for e in events {
        let max = width + 12.0 - 2.0 * pad;
        let text = ellipsize(&f.bold, MID, &tidy(&f.bold, &e.title), max);
        let w = text_width(&f.bold, MID, &text) + 2.0 * pad;
        if cx + w > x + width + 6.0 && cx > x {
            cx = x - 6.0;
            cy += h + 8.0;
        }
        if cy + h > bottom {
            break;
        }
        c.fill_round_rect(cx, cy, w, h, h / 2.0, Ink::Black);
        c.text(&f.bold, MID, cx + pad, cy + 25.0, &text, Ink::White);
        cx += w + 10.0;
    }
    cy + h + 6.0
}

/// One timed event on a single line. `y` is the top of the row.
fn event_row(c: &mut Canvas, f: &Fonts, e: &Event, now: DateTime<Tz>, y: f32, more: Option<&str>) {
    let (x, width) = (MARGIN, RIGHT - MARGIN);
    let ongoing = e.start <= now && now < e.end;
    let ink = if ongoing { Ink::White } else { Ink::Black };
    let base = y + 28.0;
    let mut title_w = width - TIME_W;
    if ongoing {
        c.fill_round_rect(x - 10.0, y - 1.0, width + 20.0, ROW_H, 10.0, Ink::Black);
    }
    // Right-hand note: how many more events follow, or when the current one ends.
    let note = more
        .map(str::to_string)
        .or_else(|| ongoing.then(|| format!("until {}", hm(&e.end))));
    if let Some(note) = note {
        let nw = text_width(&f.bold, SMALL, &note);
        if nw + 120.0 < title_w {
            c.text(&f.bold, SMALL, x + width - nw, base - 1.0, &note, ink);
            title_w -= nw + 16.0;
        }
    }
    let time = if ongoing {
        "Now".to_string()
    } else if e.start.date_naive() < now.date_naive() {
        "…".into()
    } else {
        hm(&e.start)
    };
    c.text(&f.bold, BIG, x, base, &time, ink);
    let title = ellipsize(&f.bold, BIG, &tidy(&f.bold, &e.title), title_w);
    c.text(&f.bold, BIG, x + TIME_W, base, &title, ink);
}

// ---------------------------------------------------------------------------------------------

fn claude(c: &mut Canvas, f: &Fonts, s: &Screen) {
    let usage = match &s.claude {
        ClaudePanel::Hidden => return,
        ClaudePanel::Unavailable(msg) => {
            c.text(
                &f.bold,
                MID,
                MARGIN,
                CLAUDE_TOP + 24.0,
                "Claude",
                Ink::Black,
            );
            let lines = wrap(&f.bold, SMALL, msg, RIGHT - MARGIN, 2);
            for (i, l) in lines.iter().enumerate() {
                c.text(
                    &f.bold,
                    SMALL,
                    MARGIN,
                    CLAUDE_TOP + 54.0 + i as f32 * 28.0,
                    l,
                    Ink::Black,
                );
            }
            return;
        }
        ClaudePanel::Usage(u) => u,
    };
    let gap = 24.0;
    let col_w = (RIGHT - MARGIN - gap) / 2.0;
    if let Some(l) = &usage.session {
        limit(c, f, "Session", l, s.now, MARGIN, col_w);
    }
    if let Some(l) = &usage.weekly {
        limit(c, f, "Week", l, s.now, MARGIN + col_w + gap, col_w);
    }
}

fn limit(c: &mut Canvas, f: &Fonts, name: &str, l: &Limit, now: DateTime<Tz>, x: f32, w: f32) {
    let top = CLAUDE_TOP;
    let base = top + 24.0;
    c.text(&f.bold, MID, x, base, name, Ink::Black);
    let pct = format!("{}% left", (100.0 - l.used_pct).round() as i64);
    text_right(c, &f.bold, MID, x + w, base, &pct, Ink::Black);

    // The bar shows what is left: a full bar means the whole limit is available.
    let by = base + 10.0;
    let bh = 18.0;
    c.stroke_round_rect(
        x + 1.5,
        by + 1.5,
        w - 3.0,
        bh - 3.0,
        bh / 2.0,
        3.0,
        Ink::Black,
    );
    let left = ((100.0 - l.used_pct) / 100.0).clamp(0.0, 1.0) as f32;
    if left > 0.0 {
        c.fill_round_rect(x, by, (w * left).max(bh), bh, bh / 2.0, Ink::Black);
    }

    if let Some(reset) = l.resets_at {
        let reset = reset.with_timezone(&now.timezone());
        let when = if reset <= now {
            "resetting now".to_string()
        } else if reset - now < TimeDelta::hours(1) {
            format!("resets in {} min", (reset - now).num_minutes().max(1))
        } else if reset.date_naive() == now.date_naive() {
            format!("resets {}", hm(&reset))
        } else if reset.date_naive() == now.date_naive() + TimeDelta::days(1) {
            format!("resets tomorrow {}", hm(&reset))
        } else {
            format!("resets {} {}", reset.format("%a"), hm(&reset))
        };
        c.text(&f.bold, SMALL, x, by + bh + 26.0, &when, Ink::Black);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather::Sky;
    use chrono::TimeZone;

    fn now() -> DateTime<Tz> {
        chrono_tz::Europe::Berlin
            .with_ymd_and_hms(2026, 12, 9, 11, 20, 0)
            .unwrap()
    }

    fn ev(title: &str, h: u32, len_min: i64, day: i64, all_day: bool) -> Event {
        let d = now().date_naive() + TimeDelta::days(day);
        let start = chrono_tz::Europe::Berlin
            .from_local_datetime(&d.and_hms_opt(if all_day { 0 } else { h }, 0, 0).unwrap())
            .unwrap();
        let end = if all_day {
            start + TimeDelta::days(1)
        } else {
            start + TimeDelta::minutes(len_min)
        };
        Event {
            title: title.into(),
            location: None,
            start,
            end,
            all_day,
        }
    }

    fn weather(temp: f64, rain: u8, sky: Sky) -> Weather {
        Weather {
            location: "Munich".into(),
            temp,
            sky,
            is_day: true,
            today_max: temp + 3.0,
            today_min: temp - 2.0,
            today_precip_prob: rain,
        }
    }

    fn usage() -> Usage {
        let reset = |h| Some((now() + TimeDelta::hours(h)).with_timezone(&chrono::Utc));
        Usage {
            session: Some(Limit {
                used_pct: 12.0,
                resets_at: reset(3),
            }),
            weekly: Some(Limit {
                used_pct: 99.0,
                resets_at: reset(60),
            }),
        }
    }

    /// Renders every case; with INKDAY_RENDER_DIR set, also writes them out as PNGs to look at.
    #[test]
    fn renders_edge_cases() {
        let fonts = Fonts::load().unwrap();
        let many = vec![
            ev(
                "Birthday 🎂 of someone with a very long name indeed",
                0,
                0,
                0,
                true,
            ),
            ev("Holiday", 0, 0, 0, true),
            ev("Office closed", 0, 0, 0, true),
            ev("Standup", 11, 30, 0, false),
            ev(
                "A meeting with an extremely long title that cannot possibly fit",
                12,
                60,
                0,
                false,
            ),
            ev("Lunch", 13, 60, 0, false),
            ev("Review", 15, 60, 0, false),
            ev("Gym", 18, 60, 0, false),
        ];
        let tomorrow_only = vec![
            ev("Flight", 7, 120, 1, false),
            ev("Dinner", 19, 90, 1, false),
        ];
        let w = weather(-12.4, 80, Sky::Thunder);
        let u = usage();
        let cases: Vec<(&str, Screen)> = vec![
            (
                "many",
                Screen {
                    now: now(),
                    events: Some(&many),
                    weather: Some(&w),
                    claude: ClaudePanel::Usage(&u),
                    notices: vec![],
                },
            ),
            (
                "empty_offline",
                Screen {
                    now: now(),
                    events: Some(&[]),
                    weather: None,
                    claude: ClaudePanel::Unavailable("Usage not available right now"),
                    notices: vec![
                        "Calendar offline since 10:15".into(),
                        "Weather offline".into(),
                    ],
                },
            ),
            (
                "tomorrow_no_claude",
                Screen {
                    now: now(),
                    events: Some(&tomorrow_only),
                    weather: Some(&w),
                    claude: ClaudePanel::Hidden,
                    notices: vec![],
                },
            ),
            (
                "no_calendar",
                Screen {
                    now: now(),
                    events: None,
                    weather: Some(&w),
                    claude: ClaudePanel::Usage(&u),
                    notices: vec![],
                },
            ),
        ];
        for (name, screen) in cases {
            let c = render(&fonts, &screen);
            assert_eq!((c.width, c.height), (WIDTH, HEIGHT));
            if let Ok(dir) = std::env::var("INKDAY_RENDER_DIR") {
                c.save_png(&std::path::Path::new(&dir).join(format!("{name}.png")))
                    .unwrap();
            }
        }
    }
}

//! The dashboard layout.

pub mod canvas;
pub mod icons;

use chrono::{DateTime, Datelike, TimeDelta, Timelike};
use chrono_tz::Tz;

use crate::calendar::Event;
use crate::claude::{Limit, Usage};
use crate::weather::Weather;
use canvas::{Canvas, Fonts, Ink, ellipsize, text_width, wrap};

pub const WIDTH: u32 = 640;
pub const HEIGHT: u32 = 384;

const MARGIN: f32 = 24.0;
const HEADER_RULE_Y: i32 = 98;
const BODY_TOP: f32 = 124.0;
const SPLIT_X: f32 = 404.0; // left edge of the right column
const RIGHT_X: f32 = 428.0;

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
        HEADER_RULE_Y,
        (WIDTH as f32 - 2.0 * MARGIN) as i32,
        2,
        Ink::Black,
    );
    agenda(&mut c, fonts, s);
    // Thin vertical divider between the columns.
    let mut y = BODY_TOP as i32 - 6;
    while y < HEIGHT as i32 - 20 {
        c.set(SPLIT_X as i32, y, Ink::Black);
        y += 3;
    }
    let mut y = BODY_TOP;
    if let Some(w) = s.weather {
        y = forecast(&mut c, fonts, w, y);
    } else {
        label(&mut c, fonts, RIGHT_X, y, "WEATHER");
        c.text(
            &fonts.regular,
            15.0,
            RIGHT_X,
            y + 26.0,
            "Not available",
            Ink::Black,
        );
        y += 52.0;
    }
    claude(&mut c, fonts, s, y + 20.0);
    notices(&mut c, fonts, s);
    c
}

fn label(c: &mut Canvas, fonts: &Fonts, x: f32, y: f32, text: &str) -> f32 {
    c.spaced_text(&fonts.semibold, 12.0, x, y, text, 1.6, Ink::Black)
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

// ---------------------------------------------------------------------------------------------

fn header(c: &mut Canvas, f: &Fonts, s: &Screen) {
    let weekday = s.now.format("%A").to_string();
    c.text(&f.display, 46.0, MARGIN - 2.0, 58.0, &weekday, Ink::Black);
    let date = format!("{} {}", s.now.day(), s.now.format("%B"));
    c.text(&f.medium, 20.0, MARGIN, 84.0, &date, Ink::Black);

    if let Some(w) = s.weather {
        let icon = 62;
        let right = WIDTH as f32 - MARGIN;
        let ix = right as i32 - icon;
        icons::weather_icon(c, w.sky, w.is_day, ix, 14, icon, 3.0);
        let temp = fmt_temp(w.temp);
        let tw = text_width(&f.display, 46.0, &temp);
        let tx = ix as f32 - 12.0 - tw;
        c.text(&f.display, 46.0, tx, 58.0, &temp, Ink::Black);
        let line = format!("{} · feels {}", w.sky.describe(), fmt_temp(w.feels_like));
        let lw = text_width(&f.regular, 15.0, &line);
        c.text(&f.regular, 15.0, right - lw, 84.0, &line, Ink::Black);
    }
}

// ---------------------------------------------------------------------------------------------

fn agenda(c: &mut Canvas, f: &Fonts, s: &Screen) {
    let x = MARGIN;
    let width = SPLIT_X - 20.0 - x;
    let bottom = HEIGHT as f32 - if s.notices.is_empty() { 16.0 } else { 40.0 };
    let Some(events) = s.events else {
        label(c, f, x, BODY_TOP, "TODAY");
        c.text(
            &f.regular,
            18.0,
            x,
            BODY_TOP + 34.0,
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
    let today_all_day: Vec<&Event> = events
        .iter()
        .filter(|e| e.all_day && on(e, today))
        .collect();
    let today_timed: Vec<&Event> = events
        .iter()
        .filter(|e| !e.all_day && e.end > s.now && e.start.date_naive() <= today)
        .collect();
    let tomorrow_all_day: Vec<&Event> = events
        .iter()
        .filter(|e| e.all_day && on(e, tomorrow))
        .collect();
    let tomorrow_timed: Vec<&Event> = events
        .iter()
        .filter(|e| !e.all_day && e.start.date_naive() == tomorrow)
        .collect();

    let mut y = BODY_TOP;
    label(c, f, x, y, "TODAY");
    y += 12.0;
    y = all_day_chips(c, f, &today_all_day, x, y, width);
    if today_timed.is_empty() {
        y += 26.0;
        let msg = if today_all_day.is_empty() {
            "Nothing planned today"
        } else {
            "No more appointments today"
        };
        c.text(&f.regular, 18.0, x, y, msg, Ink::Black);
        y += 14.0;
    } else {
        let mut shown = 0;
        for (i, e) in today_timed.iter().enumerate() {
            let remaining = today_timed.len() - i;
            // Keep room for a "+N more" line if this one would not be the last that fits.
            if y + ROW_H > bottom
                || (remaining > 1 && y + 2.0 * ROW_H > bottom && y + ROW_H + 22.0 > bottom)
            {
                break;
            }
            y = event_row(c, f, e, s.now, x, y + 8.0, width);
            shown += 1;
        }
        if shown < today_timed.len() {
            let more = format!("+{} more today", today_timed.len() - shown);
            c.text(&f.medium, 14.0, x + TIME_W, y + 18.0, &more, Ink::Black);
            y += 24.0;
        }
    }

    // Tomorrow, if there is room for at least the label and one line.
    if y + 30.0 + 30.0 <= bottom && (!tomorrow_timed.is_empty() || !tomorrow_all_day.is_empty()) {
        y += 26.0;
        label(c, f, x, y, "TOMORROW");
        y += 12.0;
        y = all_day_chips(c, f, &tomorrow_all_day, x, y, width);
        for e in &tomorrow_timed {
            if y + 26.0 > bottom {
                break;
            }
            y += 24.0;
            c.text(&f.semibold, 16.0, x, y, &hm(&e.start), Ink::Black);
            let title = ellipsize(&f.regular, 16.0, &e.title, width - TIME_W);
            c.text(&f.regular, 16.0, x + TIME_W, y, &title, Ink::Black);
        }
    }
}

const ROW_H: f32 = 48.0;
const TIME_W: f32 = 64.0;

fn all_day_chips(
    c: &mut Canvas,
    f: &Fonts,
    events: &[&Event],
    x: f32,
    mut y: f32,
    width: f32,
) -> f32 {
    if events.is_empty() {
        return y;
    }
    y += 8.0;
    let mut cx = x;
    let h = 24.0;
    for (i, e) in events.iter().enumerate() {
        let max_w = (x + width - cx - 20.0).max(60.0);
        let text = ellipsize(&f.semibold, 14.0, &e.title, max_w.min(width - 20.0));
        let w = text_width(&f.semibold, 14.0, &text) + 20.0;
        if cx + w > x + width && cx > x {
            cx = x;
            y += h + 6.0;
            if i >= 4 {
                break;
            }
        }
        c.fill_round_rect(cx, y, w, h, h / 2.0, Ink::Black);
        c.text(&f.semibold, 14.0, cx + 10.0, y + 17.0, &text, Ink::White);
        cx += w + 6.0;
    }
    y + h
}

/// One timed event. `y` is the top of the row; returns the bottom.
fn event_row(
    c: &mut Canvas,
    f: &Fonts,
    e: &Event,
    now: DateTime<Tz>,
    x: f32,
    y: f32,
    width: f32,
) -> f32 {
    let ongoing = e.start <= now && now < e.end;
    let ink = if ongoing { Ink::White } else { Ink::Black };
    if ongoing {
        c.fill_round_rect(
            x - 10.0,
            y - 2.0,
            width + 20.0,
            ROW_H - 4.0,
            8.0,
            Ink::Black,
        );
    }
    let base = y + 19.0;
    let time = if ongoing {
        "Now".to_string()
    } else if e.start.date_naive() < now.date_naive() {
        "…".into()
    } else {
        hm(&e.start)
    };
    c.text(&f.semibold, 18.0, x, base, &time, ink);

    let title = ellipsize(&f.medium, 18.0, &e.title, width - TIME_W);
    c.text(&f.medium, 18.0, x + TIME_W, base, &title, ink);

    let mut detail = if ongoing {
        let left = (e.end - now).num_minutes().max(1);
        if e.end.date_naive() == now.date_naive() {
            format!("until {} · {} left", hm(&e.end), duration(left))
        } else {
            format!("until {} {}", e.end.format("%a"), hm(&e.end))
        }
    } else if e.end.date_naive() != e.start.date_naive() {
        format!("until {} {}", e.end.format("%a"), hm(&e.end))
    } else if e.end > e.start {
        format!("{} – {}", hm(&e.start), hm(&e.end))
    } else {
        String::new()
    };
    if let Some(loc) = &e.location {
        if !detail.is_empty() {
            detail.push_str(" · ");
        }
        detail.push_str(loc.lines().next().unwrap_or_default());
    }
    if !detail.is_empty() {
        let d = ellipsize(&f.regular, 14.0, &detail, width - TIME_W);
        c.text(&f.regular, 14.0, x + TIME_W, base + 19.0, &d, ink);
    }
    y + ROW_H - 8.0
}

fn duration(minutes: i64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

// ---------------------------------------------------------------------------------------------

fn forecast(c: &mut Canvas, f: &Fonts, w: &Weather, y: f32) -> f32 {
    let x = RIGHT_X;
    let right = WIDTH as f32 - MARGIN;
    let lw = label(c, f, x, y, "TODAY IN ");
    c.spaced_text(
        &f.semibold,
        12.0,
        x + lw + 1.6,
        y,
        &w.location.to_uppercase(),
        1.6,
        Ink::Black,
    );

    // High / low and rain chance for the day.
    let hl = format!("{} / {}", fmt_temp(w.today_max), fmt_temp(w.today_min));
    c.text(&f.semibold, 18.0, x, y + 28.0, &hl, Ink::Black);
    let rain = if w.today_precip_prob >= 10 || w.today_precip_mm >= 0.1 {
        format!("Rain {}%", w.today_precip_prob)
    } else {
        "Dry".to_string()
    };
    let rw = text_width(&f.medium, 15.0, &rain);
    c.text(&f.medium, 15.0, right - rw, y + 28.0, &rain, Ink::Black);

    // Hourly strip: four slots, three hours apart, starting with the next full hour.
    let slots: Vec<_> = w.hours.iter().skip(1).step_by(3).take(4).collect();
    let col_w = (right - x) / 4.0;
    let top = y + 42.0;
    for (i, h) in slots.iter().enumerate() {
        let cx = x + col_w * i as f32 + col_w / 2.0;
        let t = format!("{:02}", h.time.hour());
        let tw = text_width(&f.medium, 13.0, &t);
        c.text(&f.medium, 13.0, cx - tw / 2.0, top + 12.0, &t, Ink::Black);
        let size = 32;
        icons::weather_icon(
            c,
            h.sky,
            h.is_day,
            (cx - size as f32 / 2.0) as i32,
            (top + 15.0) as i32,
            size,
            2.2,
        );
        let temp = fmt_temp(h.temp);
        let tw = text_width(&f.semibold, 15.0, &temp);
        c.text(
            &f.semibold,
            15.0,
            cx - tw / 2.0,
            top + 62.0,
            &temp,
            Ink::Black,
        );
        if h.precip_prob >= 20 {
            let p = format!("{}%", h.precip_prob);
            let pw = text_width(&f.regular, 12.0, &p);
            c.text(&f.regular, 12.0, cx - pw / 2.0, top + 77.0, &p, Ink::Black);
        }
    }
    top + 78.0
}

// ---------------------------------------------------------------------------------------------

fn claude(c: &mut Canvas, f: &Fonts, s: &Screen, y: f32) {
    let usage = match &s.claude {
        ClaudePanel::Hidden => return,
        ClaudePanel::Unavailable(msg) => {
            label(c, f, RIGHT_X, y, "CLAUDE");
            let lines = wrap(&f.regular, 14.0, msg, WIDTH as f32 - MARGIN - RIGHT_X, 2);
            for (i, l) in lines.iter().enumerate() {
                c.text(
                    &f.regular,
                    14.0,
                    RIGHT_X,
                    y + 24.0 + i as f32 * 18.0,
                    l,
                    Ink::Black,
                );
            }
            return;
        }
        ClaudePanel::Usage(u) => u,
    };
    label(c, f, RIGHT_X, y, "CLAUDE");
    let mut y = y + 2.0;
    if let Some(l) = &usage.session {
        y = limit_row(c, f, "Session", l, s.now, y);
    }
    if let Some(l) = &usage.weekly {
        limit_row(c, f, "Week", l, s.now, y + 2.0);
    }
}

fn limit_row(c: &mut Canvas, f: &Fonts, name: &str, l: &Limit, now: DateTime<Tz>, y: f32) -> f32 {
    let x = RIGHT_X;
    let right = WIDTH as f32 - MARGIN;
    let base = y + 18.0;
    c.text(&f.medium, 15.0, x, base, name, Ink::Black);
    let pct = format!("{}% left", (100.0 - l.used_pct).round() as i64);
    let pw = text_width(&f.semibold, 15.0, &pct);
    c.text(&f.semibold, 15.0, right - pw, base, &pct, Ink::Black);

    // Bar shows what is left: a full bar means the whole limit is available.
    let by = base + 6.0;
    let bh = 8.0;
    let bw = right - x;
    c.stroke_round_rect(
        x + 0.75,
        by + 0.75,
        bw - 1.5,
        bh - 1.5,
        bh / 2.0,
        1.5,
        Ink::Black,
    );
    let left = ((100.0 - l.used_pct) / 100.0).clamp(0.0, 1.0) as f32;
    if left > 0.0 {
        c.fill_round_rect(x, by, (bw * left).max(bh), bh, bh / 2.0, Ink::Black);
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
        c.text(&f.regular, 13.0, x, by + bh + 14.0, &when, Ink::Black);
        return by + bh + 16.0;
    }
    by + bh
}

// ---------------------------------------------------------------------------------------------

fn notices(c: &mut Canvas, f: &Fonts, s: &Screen) {
    if s.notices.is_empty() {
        return;
    }
    let text = s.notices.join(" · ");
    let size = 12.0;
    let max = SPLIT_X - 20.0 - MARGIN;
    let text = ellipsize(&f.medium, size, &text, max - 16.0);
    let w = text_width(&f.medium, size, &text) + 16.0;
    let h = 18.0;
    let x = MARGIN - 8.0;
    let y = HEIGHT as f32 - h - 10.0;
    c.stroke_round_rect(x, y, w, h, h / 2.0, 1.2, Ink::Black);
    c.text(&f.medium, size, x + 8.0, y + 13.0, &text, Ink::Black);
}

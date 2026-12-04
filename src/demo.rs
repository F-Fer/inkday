//! Made-up data for previews (`inkday render --demo`), so the layout can be checked offline.

use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;

use crate::calendar::Event;
use crate::claude::{Limit, Usage};
use crate::weather::{Hour, Sky, Weather};

fn at(now: DateTime<Tz>, h: u32, m: u32, day: i64) -> DateTime<Tz> {
    let d = now.date_naive() + TimeDelta::days(day);
    now.timezone()
        .from_local_datetime(&d.and_hms_opt(h, m, 0).unwrap())
        .earliest()
        .unwrap()
}

fn ev(
    title: &str,
    loc: Option<&str>,
    start: DateTime<Tz>,
    end: DateTime<Tz>,
    all_day: bool,
) -> Event {
    Event {
        title: title.into(),
        location: loc.map(Into::into),
        start,
        end,
        all_day,
    }
}

pub fn events(now: DateTime<Tz>) -> Vec<Event> {
    vec![
        ev(
            "Christmas market with Lena",
            None,
            at(now, 0, 0, 0),
            at(now, 0, 0, 1),
            true,
        ),
        ev(
            "Team standup",
            Some("Zoom"),
            at(now, 9, 30, 0),
            at(now, 9, 45, 0),
            false,
        ),
        ev(
            "Deep work: e-ink dashboard",
            None,
            at(now, 10, 0, 0),
            at(now, 12, 30, 0),
            false,
        ),
        ev(
            "Lunch with Max",
            Some("Viktualienmarkt"),
            at(now, 12, 30, 0),
            at(now, 13, 30, 0),
            false,
        ),
        ev(
            "Dentist",
            Some("Dr. Huber, Leopoldstraße 12"),
            at(now, 15, 0, 0),
            at(now, 15, 45, 0),
            false,
        ),
        ev(
            "Climbing",
            Some("Boulderwelt West"),
            at(now, 18, 30, 0),
            at(now, 20, 30, 0),
            false,
        ),
        ev(
            "Flight to Lisbon",
            Some("MUC Terminal 1"),
            at(now, 7, 10, 1),
            at(now, 9, 40, 1),
            false,
        ),
        ev(
            "Call with Mum",
            None,
            at(now, 19, 0, 1),
            at(now, 19, 30, 1),
            false,
        ),
    ]
}

pub fn weather(now: DateTime<Tz>) -> Weather {
    let skies = [
        Sky::Cloudy,
        Sky::PartlyCloudy,
        Sky::Snow,
        Sky::Rain,
        Sky::Clear,
        Sky::Fog,
    ];
    let hours = (0..36)
        .map(|i| {
            let time = now + TimeDelta::hours(i);
            let h = (now + TimeDelta::hours(i))
                .format("%H")
                .to_string()
                .parse::<i32>()
                .unwrap();
            Hour {
                time,
                temp: -2.0 + 4.0 * ((h as f64 - 4.0) / 24.0 * std::f64::consts::TAU).sin(),
                precip_prob: [0, 10, 40, 70, 20, 0][(i as usize / 3) % 6],
                sky: skies[(i as usize / 3) % 6],
                is_day: (8..17).contains(&h),
            }
        })
        .collect();
    Weather {
        location: "Munich".into(),
        temp: -1.4,
        feels_like: -4.5,
        sky: Sky::PartlyCloudy,
        is_day: true,
        today_max: 2.0,
        today_min: -3.2,
        today_precip_prob: 40,
        today_precip_mm: 1.2,
        hours,
    }
}

pub fn claude(now: DateTime<Tz>) -> Usage {
    Usage {
        session: Some(Limit {
            used_pct: 37.0,
            resets_at: Some((now + TimeDelta::minutes(134)).with_timezone(&Utc)),
        }),
        weekly: Some(Limit {
            used_pct: 62.0,
            resets_at: Some((at(now, 9, 0, 3)).with_timezone(&Utc)),
        }),
    }
}

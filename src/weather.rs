//! Weather forecast from Open-Meteo (https://open-meteo.com, free, no API key).

use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDateTime};
use chrono_tz::Tz;
use serde::Deserialize;

use crate::config::WeatherConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sky {
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Thunder,
}

impl Sky {
    /// Maps a WMO weather interpretation code to a sky type.
    pub fn from_wmo(code: u8) -> Sky {
        match code {
            0 | 1 => Sky::Clear,
            2 => Sky::PartlyCloudy,
            3 => Sky::Cloudy,
            45 | 48 => Sky::Fog,
            51..=57 => Sky::Drizzle,
            61..=67 | 80..=82 => Sky::Rain,
            71..=77 | 85 | 86 => Sky::Snow,
            95..=99 => Sky::Thunder,
            _ => Sky::Cloudy,
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Sky::Clear => "Clear",
            Sky::PartlyCloudy => "Partly cloudy",
            Sky::Cloudy => "Cloudy",
            Sky::Fog => "Fog",
            Sky::Drizzle => "Drizzle",
            Sky::Rain => "Rain",
            Sky::Snow => "Snow",
            Sky::Thunder => "Thunderstorms",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Hour {
    pub time: DateTime<Tz>,
    pub temp: f64,
    pub precip_prob: u8,
    pub sky: Sky,
    pub is_day: bool,
}

#[derive(Debug, Clone)]
pub struct Weather {
    pub location: String,
    pub temp: f64,
    pub feels_like: f64,
    pub sky: Sky,
    pub is_day: bool,
    pub today_max: f64,
    pub today_min: f64,
    pub today_precip_prob: u8,
    pub today_precip_mm: f64,
    /// Hourly forecast from the current hour onwards (about 36 hours).
    pub hours: Vec<Hour>,
}

#[derive(Deserialize)]
struct Resp {
    current: Current,
    hourly: Hourly,
    daily: Daily,
}

#[derive(Deserialize)]
struct Current {
    temperature_2m: f64,
    apparent_temperature: f64,
    weather_code: u8,
    is_day: u8,
}

#[derive(Deserialize)]
struct Hourly {
    time: Vec<String>,
    temperature_2m: Vec<Option<f64>>,
    precipitation_probability: Vec<Option<u8>>,
    weather_code: Vec<Option<u8>>,
    is_day: Vec<Option<u8>>,
}

#[derive(Deserialize)]
struct Daily {
    temperature_2m_max: Vec<Option<f64>>,
    temperature_2m_min: Vec<Option<f64>>,
    precipitation_probability_max: Vec<Option<u8>>,
    precipitation_sum: Vec<Option<f64>>,
}

fn local(tz: Tz, s: &str) -> Option<DateTime<Tz>> {
    let n = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").ok()?;
    n.and_local_timezone(tz).earliest()
}

pub fn fetch(
    agent: &ureq::Agent,
    cfg: &WeatherConfig,
    tz: Tz,
    now: DateTime<Tz>,
) -> Result<Weather> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}\
         &current=temperature_2m,apparent_temperature,weather_code,is_day\
         &hourly=temperature_2m,precipitation_probability,weather_code,is_day\
         &daily=temperature_2m_max,temperature_2m_min,precipitation_probability_max,precipitation_sum\
         &timezone={}&forecast_days=3",
        cfg.latitude,
        cfg.longitude,
        tz.name().replace('/', "%2F"),
    );
    let r: Resp = agent
        .get(&url)
        .call()
        .context("contacting Open-Meteo")?
        .body_mut()
        .read_json()
        .context("reading Open-Meteo response")?;

    let current_hour = now.format("%Y-%m-%dT%H:00").to_string();
    let mut hours = Vec::new();
    for (i, t) in r.hourly.time.iter().enumerate() {
        if t.as_str() < current_hour.as_str() {
            continue;
        }
        let (Some(time), Some(temp)) = (local(tz, t), r.hourly.temperature_2m[i]) else {
            continue;
        };
        hours.push(Hour {
            time,
            temp,
            precip_prob: r.hourly.precipitation_probability[i].unwrap_or(0),
            sky: Sky::from_wmo(r.hourly.weather_code[i].unwrap_or(3)),
            is_day: r.hourly.is_day[i].unwrap_or(1) == 1,
        });
        if hours.len() >= 36 {
            break;
        }
    }

    let d = &r.daily;
    Ok(Weather {
        location: cfg.location_name.clone(),
        temp: r.current.temperature_2m,
        feels_like: r.current.apparent_temperature,
        sky: Sky::from_wmo(r.current.weather_code),
        is_day: r.current.is_day == 1,
        today_max: d
            .temperature_2m_max
            .first()
            .copied()
            .flatten()
            .unwrap_or(r.current.temperature_2m),
        today_min: d
            .temperature_2m_min
            .first()
            .copied()
            .flatten()
            .unwrap_or(r.current.temperature_2m),
        today_precip_prob: d
            .precipitation_probability_max
            .first()
            .copied()
            .flatten()
            .unwrap_or(0),
        today_precip_mm: d
            .precipitation_sum
            .first()
            .copied()
            .flatten()
            .unwrap_or(0.0),
        hours,
    })
}

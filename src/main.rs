mod app;
mod calendar;
mod claude;
mod config;
mod demo;
mod epd;
mod render;
mod weather;

use std::path::PathBuf;

use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use clap::{Parser, Subcommand};

use app::App;
use config::Config;
use render::canvas::{Canvas, Fonts};
use render::{ClaudePanel, Screen};

/// A calm little e-paper dashboard: your day's calendar, the weather, and your Claude usage.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Config file (default: /etc/inkday/config.toml, then ./config.toml).
    #[arg(short, long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Keep the display up to date (what the system service runs).
    Run,
    /// Fetch everything once and draw it on the display.
    Show {
        /// Use made-up data instead of fetching anything.
        #[arg(long)]
        demo: bool,
    },
    /// Fetch everything once and save the picture as a PNG instead of drawing it.
    Render {
        #[arg(short, long, default_value = "inkday.png")]
        out: PathBuf,
        /// Use made-up data instead of fetching anything (no config needed).
        #[arg(long)]
        demo: bool,
        /// Pretend it is this local time, e.g. "2026-12-04 11:20" (with --demo).
        #[arg(long)]
        at: Option<String>,
    },
    /// Check the config and every data source, and print what was found.
    Check,
    /// Wipe the display to white (e.g. before storing it away).
    Clear,
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .format_target(false)
        .init();
    if let Err(e) = real_main() {
        log::error!("{e:#}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Render {
            out,
            demo: true,
            at,
        } => {
            let canvas = demo_canvas(at.as_deref())?;
            canvas.save_png(&out)?;
            println!("wrote {}", out.display());
        }
        Command::Render {
            out, demo: false, ..
        } => {
            let mut app = App::new(load(&cli.config)?)?;
            app.refresh_data();
            app.render().save_png(&out)?;
            println!("wrote {}", out.display());
        }
        Command::Show { demo } => {
            let canvas = if demo {
                demo_canvas(None)?
            } else {
                let mut app = App::new(load(&cli.config)?)?;
                app.refresh_data();
                app.render()
            };
            epd::Epd::open()?.show(&canvas)?;
        }
        Command::Run => {
            let cfg = load(&cli.config)?;
            let mut display = epd::Epd::open()?;
            let mut app = App::new(cfg)?;
            log::info!("inkday {} started", env!("CARGO_PKG_VERSION"));
            app.run(|canvas| display.show(canvas));
        }
        Command::Check => check(&cli.config)?,
        Command::Clear => epd::Epd::open()?.clear()?,
    }
    Ok(())
}

fn load(path: &Option<PathBuf>) -> Result<Config> {
    let (cfg, path) = Config::load(path.as_deref())?;
    log::info!("using config {}", path.display());
    Ok(cfg)
}

fn demo_canvas(at: Option<&str>) -> Result<Canvas> {
    let tz = chrono_tz::Europe::Berlin;
    let now = match at {
        Some(s) => {
            let n = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M")
                .context("--at expects \"YYYY-MM-DD HH:MM\"")?;
            tz.from_local_datetime(&n)
                .earliest()
                .context("invalid local time")?
        }
        None => Utc::now().with_timezone(&tz),
    };
    let events = demo::events(now);
    let weather = demo::weather(now);
    let usage = demo::claude(now);
    let screen = Screen {
        now,
        events: Some(&events),
        weather: Some(&weather),
        claude: ClaudePanel::Usage(&usage),
        notices: vec![],
    };
    Ok(render::render(&Fonts::load()?, &screen))
}

fn check(path: &Option<PathBuf>) -> Result<()> {
    let (cfg, p) = Config::load(path.as_deref())?;
    println!("Config      ok ({})", p.display());
    let tz = cfg.tz()?;
    let agent = calendar::agent();
    let now = Utc::now().with_timezone(&tz);

    match weather::fetch(&agent, &cfg.weather, tz, now) {
        Ok(w) => println!(
            "Weather     ok: {} {:.1}°, {}",
            w.location,
            w.temp,
            w.sky.describe()
        ),
        Err(e) => println!("Weather     FAILED: {e:#}"),
    }

    if cfg.calendar.ical_urls.is_empty() {
        println!("Calendar    not configured");
    } else {
        let from = tz
            .from_local_datetime(&now.date_naive().and_hms_opt(0, 0, 0).unwrap())
            .earliest()
            .unwrap();
        let to = from + chrono::TimeDelta::days(2);
        match calendar::fetch_events(&agent, &cfg.calendar.ical_urls, tz, from, to) {
            Ok(evs) => {
                println!("Calendar    ok: {} event(s) today and tomorrow", evs.len());
                for e in evs {
                    let when = if e.all_day {
                        "all day".to_string()
                    } else {
                        fmt(&e.start)
                    };
                    println!("              {when:>16}  {}", e.title);
                }
            }
            Err(e) => println!("Calendar    FAILED: {e:#}"),
        }
    }

    if cfg.claude.oauth_token.trim().is_empty() {
        println!("Claude      not configured");
    } else {
        match claude::fetch(&agent, &cfg.claude.oauth_token) {
            Ok(u) => {
                let show = |name: &str, l: &Option<claude::Limit>| match l {
                    Some(l) => println!(
                        "              {name}: {:.0}% used, resets {}",
                        l.used_pct,
                        l.resets_at
                            .map(|t| fmt(&t.with_timezone(&tz)))
                            .unwrap_or_else(|| "-".into())
                    ),
                    None => println!("              {name}: -"),
                };
                println!("Claude      ok");
                show("session", &u.session);
                show("weekly ", &u.weekly);
            }
            Err(e) => println!("Claude      FAILED: {e:#}"),
        }
    }
    Ok(())
}

fn fmt(t: &DateTime<chrono_tz::Tz>) -> String {
    t.format("%a %d %b %H:%M").to_string()
}

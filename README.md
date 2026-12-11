# inkday

![inkday on a desk, in its 3D-printed case](case/preview.jpg)

*Rendering of inkday in its optional [3D-printed case](case/).*

A calm little e-paper dashboard for your desk. It shows what is left of your day:

- **Your calendar**: today's appointments (tomorrow's once today is done), with the one happening right now highlighted
- **The weather**: the temperature and sky right now, today's high/low and the chance of rain
- **Your Claude usage**: how much of your Claude Pro/Max session and weekly limits is left, and when they reset

![The dashboard layout](docs/preview.png)

inkday is a single Rust binary for the Raspberry Pi. It refreshes every 15 minutes (configurable), and also when an
event starts or ends. It sleeps at night and leaves the display alone when nothing changed.

## What you need

- A Raspberry Pi with Wi-Fi (tested on a Pi 3 Model B; any model with the 40-pin header should work)
- A **Waveshare 7.5" e-Paper display V1** (640×384, black/white) with the **Waveshare e-Paper HAT**
- A microSD card and a power supply
- Optionally a 3D printer: [`case/`](case/) has a desk case for the panel and a Pi 3B

On the HAT, set **Display Config** to **B** and **Interface Config** to **0**.

## Setup

### 1. Prepare the Pi

Flash **Raspberry Pi OS Lite (64-bit)** with [Raspberry Pi Imager](https://www.raspberrypi.com/software/). In the
Imager's settings, set a user name and password, your **Wi-Fi network** and **enable SSH**. Plug the HAT onto the Pi,
connect the display, boot and log in with `ssh <user>@<hostname>.local`.

### 2. Install inkday

```sh
curl -fsSL https://raw.githubusercontent.com/YOUR-GITHUB-USER/inkday/main/install.sh | sudo bash
```

This installs the binary, turns on SPI, creates a system service and writes an example config to
`/etc/inkday/config.toml`. If it asks you to reboot, do so. Run the same command again later to update.

### 3. Add your settings

```sh
sudo nano /etc/inkday/config.toml
```

Each setting is explained in the file. You need:

| What | Where to get it |
| --- | --- |
| Time zone and location | Coordinates from [OpenStreetMap](https://www.openstreetmap.org) or Google Maps (right-click a place) |
| Calendar address | [Google Calendar](https://calendar.google.com) → Settings → *your calendar* → **Integrate calendar** → **Secret address in iCal format**. One line per calendar. Any other iCal feed works too. |
| Claude token (optional) | On any computer with [Claude Code](https://claude.com/claude-code): run `claude setup-token` and paste the token |

For the Claude panel the install script also installs Claude Code on the Pi (skip that with
`INKDAY_SKIP_CLAUDE=1`). Claude subscriptions have no usage API, so on every refresh inkday asks Claude Code for a
one-word reply with Claude Haiku and reads your limits from it. Each check uses a few hundred tokens of your plan, and
when no 5-hour session is running it starts one.

Treat the calendar address and the token like passwords. The config file is only readable by root and the service.

### 4. Check and start

```sh
sudo inkday check                 # tests every data source and lists today's events
sudo systemctl restart inkday     # shows the dashboard
```

That's it. The display updates by itself from now on, also after a power cut.

## Everyday use

| Task | Command |
| --- | --- |
| See what it is doing | `journalctl -u inkday -f` |
| Apply config changes | `sudo systemctl restart inkday` |
| Wipe the display (e.g. before storing it) | `sudo systemctl stop inkday && sudo inkday clear` |
| Update to the latest version (also updates Claude Code) | run the install command again |

### Wi-Fi

Raspberry Pi OS reconnects to known networks automatically whenever they are in range, so the dashboard also works
with a phone hotspot that is only on sometimes. While offline, inkday keeps showing the last data it had and adds a
small "offline" note. To add another network:

```sh
sudo nmcli device wifi connect "Network name" password "the password"
```

For a network that is often out of range (like a hotspot), tell the Pi never to give up retrying:

```sh
sudo nmcli connection modify "Network name" connection.autoconnect-retries 0
```

## Building from source

inkday needs [Rust](https://rustup.rs). To try the layout on any computer, without a Pi or display:

```sh
cargo run -- render --demo --out preview.png
```

To build for the Pi on another machine, use [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild):

```sh
rustup target add aarch64-unknown-linux-musl      # armv7-unknown-linux-musleabihf for 32-bit Raspberry Pi OS
cargo zigbuild --release --target aarch64-unknown-linux-musl
scp target/aarch64-unknown-linux-musl/release/inkday install.sh config.example.toml <user>@<pi>:
ssh <user>@<pi> 'sudo INKDAY_BINARY=./inkday ./install.sh'
```

Pushing a tag like `v0.1.0` makes GitHub Actions build binaries for all Raspberry Pi models and publish a release,
which is what the install script downloads.

## Troubleshooting

- **The display stays blank or the service logs "display stayed busy"**: check that the HAT switches are set as
  above and that both ribbon-cable connectors are closed firmly.
- **Thin white lines across black areas**: usually a weak connection or the wrong *Display Config* setting.
  Reseat the ribbon cable on both ends of the small adapter board.
- **"Calendar offline"**: run `sudo inkday check` to see the error. A secret iCal address stops working if you reset
  it in Google Calendar.
- **"Token expired" in the Claude panel**: run `claude setup-token` again and replace the token in the config.
  Tokens are valid for one year.
- **"Claude Code is not installed"**: run the install command again (without `INKDAY_SKIP_CLAUDE`).

## Credits

- Weather data by [Open-Meteo.com](https://open-meteo.com/) (CC BY 4.0)
- Typeface [Inter](https://rsms.me/inter/) by Rasmus Andersson (SIL Open Font License, see `assets/fonts/OFL.txt`)

## License

MIT, see [LICENSE](LICENSE).

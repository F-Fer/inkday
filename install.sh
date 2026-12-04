#!/usr/bin/env bash
# Installs or updates inkday on a Raspberry Pi running Raspberry Pi OS.
#
#   curl -fsSL https://raw.githubusercontent.com/YOUR-GITHUB-USER/inkday/main/install.sh | sudo bash
#
# Options (environment variables):
#   INKDAY_VERSION=v0.1.0   install a specific release instead of the latest one
#   INKDAY_BINARY=/path     install a binary you built yourself instead of downloading one
#   INKDAY_SKIP_CLAUDE=1    do not install Claude Code (only needed for the Claude usage panel)
set -euo pipefail

REPO="${INKDAY_REPO:-YOUR-GITHUB-USER/inkday}"
BIN=/usr/local/bin/inkday
CONF_DIR=/etc/inkday
CONF="$CONF_DIR/config.toml"
SERVICE_USER=inkday
STATE_DIR=/var/lib/inkday

say() { printf '\033[1m==> %s\033[0m\n' "$*"; }
die() { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }

[ "$(id -u)" -eq 0 ] || die "please run as root, e.g. with sudo"
command -v systemctl >/dev/null || die "systemd is required"

case "$(uname -m)" in
  aarch64) target=aarch64-unknown-linux-musl ;;
  armv7l) target=armv7-unknown-linux-musleabihf ;;
  armv6l) target=arm-unknown-linux-musleabihf ;;
  *) die "unsupported CPU $(uname -m); inkday runs on Raspberry Pis" ;;
esac

# --- binary -------------------------------------------------------------------------------------
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
if [ -n "${INKDAY_BINARY:-}" ]; then
  say "Installing $INKDAY_BINARY"
  cp "$INKDAY_BINARY" "$tmp/inkday"
else
  if [ -n "${INKDAY_VERSION:-}" ]; then
    url="https://github.com/$REPO/releases/download/$INKDAY_VERSION/inkday-$target"
  else
    url="https://github.com/$REPO/releases/latest/download/inkday-$target"
  fi
  say "Downloading $url"
  curl -fsSL --retry 3 -o "$tmp/inkday" "$url" || die "download failed"
fi
chmod 755 "$tmp/inkday"
"$tmp/inkday" --version >/dev/null || die "the binary does not run on this system"
was_running=false
systemctl is-active --quiet inkday 2>/dev/null && was_running=true
install -m 755 "$tmp/inkday" "$BIN"

# --- SPI ----------------------------------------------------------------------------------------
reboot_needed=false
if [ ! -e /dev/spidev0.0 ]; then
  say "Enabling SPI"
  if command -v raspi-config >/dev/null; then
    raspi-config nonint do_spi 0
  else
    cfg=/boot/firmware/config.txt
    [ -f "$cfg" ] || cfg=/boot/config.txt
    grep -q '^dtparam=spi=on' "$cfg" || echo 'dtparam=spi=on' >>"$cfg"
  fi
  [ -e /dev/spidev0.0 ] || reboot_needed=true
fi

# --- service user and config --------------------------------------------------------------------
if ! id "$SERVICE_USER" >/dev/null 2>&1; then
  say "Creating system user $SERVICE_USER"
  useradd --system --home-dir "$STATE_DIR" --no-create-home --shell /usr/sbin/nologin "$SERVICE_USER"
else
  usermod -d "$STATE_DIR" "$SERVICE_USER" 2>/dev/null || true
fi
install -d -m 750 -o "$SERVICE_USER" -g "$SERVICE_USER" "$STATE_DIR"
for g in spi gpio; do
  getent group "$g" >/dev/null && usermod -aG "$g" "$SERVICE_USER"
done

mkdir -p "$CONF_DIR"
if [ ! -f "$CONF" ]; then
  say "Writing example config to $CONF"
  if [ -f "$(dirname "$0")/config.example.toml" ]; then
    cp "$(dirname "$0")/config.example.toml" "$CONF"
  else
    curl -fsSL "https://raw.githubusercontent.com/$REPO/main/config.example.toml" -o "$CONF" \
      || die "could not download the example config"
  fi
  new_config=true
else
  new_config=false
fi
# The config holds tokens: readable only by root and the service.
chown root:"$SERVICE_USER" "$CONF"
chmod 640 "$CONF"

# --- Claude Code (reports the Claude usage limits) ----------------------------------------------
if [ "${INKDAY_SKIP_CLAUDE:-0}" != 1 ]; then
  say "Installing Claude Code for the Claude usage panel (skip with INKDAY_SKIP_CLAUDE=1)"
  (cd "$STATE_DIR" && runuser -u "$SERVICE_USER" -- env HOME="$STATE_DIR" \
    bash -c 'curl -fsSL https://claude.ai/install.sh | bash' >/dev/null) \
    || echo "    Could not install Claude Code; the Claude panel will stay empty."
fi

# --- systemd ------------------------------------------------------------------------------------
cat >/etc/systemd/system/inkday.service <<EOF
[Unit]
Description=inkday e-paper dashboard
Wants=network-online.target
After=network-online.target time-sync.target

[Service]
User=$SERVICE_USER
WorkingDirectory=$STATE_DIR
Environment=HOME=$STATE_DIR
ExecStart=$BIN run --config $CONF
Restart=always
RestartSec=30
Environment=RUST_LOG=info

[Install]
WantedBy=multi-user.target
EOF
systemctl daemon-reload
systemctl enable --quiet inkday

# --- done ---------------------------------------------------------------------------------------
echo
if $reboot_needed; then
  say "Installed. SPI was just enabled, so please reboot once: sudo reboot"
elif $new_config; then
  say "Installed. Now edit your settings:  sudo nano $CONF"
  echo "    then check them:  sudo inkday check"
  echo "    and start:        sudo systemctl restart inkday"
else
  systemctl restart inkday
  if $was_running; then say "Updated and restarted."; else say "Installed and started."; fi
fi
echo "    Logs: journalctl -u inkday -f"

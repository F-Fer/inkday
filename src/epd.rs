//! Driver for the Waveshare 7.5" e-Paper V1 (640x384, black/white) on the Waveshare e-Paper HAT,
//! using the Raspberry Pi's SPI0 (CE0) and GPIO pins.

use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use rppal::gpio::{Gpio, InputPin, OutputPin};
use rppal::spi::{Bus, Mode, SlaveSelect, Spi};

use crate::render::canvas::Canvas;

// BCM pin numbers used by the Waveshare e-Paper HAT.
const RST_PIN: u8 = 17;
const DC_PIN: u8 = 25;
const BUSY_PIN: u8 = 24;
const PWR_PIN: u8 = 18;

pub const WIDTH: u32 = 640;
pub const HEIGHT: u32 = 384;

/// SPI clock. The panel often sits on a long ribbon cable, so stay conservative.
const SPI_HZ: u32 = 2_000_000;

/// spidev transfers are limited to 4096 bytes by default.
const SPI_CHUNK: usize = 4096;

pub struct Epd {
    spi: Spi,
    rst: OutputPin,
    dc: OutputPin,
    busy: InputPin,
    pwr: OutputPin,
}

impl Epd {
    pub fn open() -> Result<Epd> {
        let gpio = Gpio::new().context("opening GPIO (is this a Raspberry Pi?)")?;
        let hz = std::env::var("INKDAY_SPI_HZ")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(SPI_HZ);
        let spi = Spi::new(Bus::Spi0, SlaveSelect::Ss0, hz, Mode::Mode0).context(
            "opening SPI0 (enable it with `sudo raspi-config nonint do_spi 0` and reboot)",
        )?;
        let mut pwr = gpio.get(PWR_PIN)?.into_output_low();
        pwr.set_reset_on_drop(false);
        let mut rst = gpio.get(RST_PIN)?.into_output_high();
        rst.set_reset_on_drop(false);
        Ok(Epd {
            spi,
            rst,
            dc: gpio.get(DC_PIN)?.into_output_low(),
            busy: gpio.get(BUSY_PIN)?.into_input_pulldown(),
            pwr,
        })
    }

    fn command(&mut self, cmd: u8) -> Result<()> {
        self.dc.set_low();
        self.spi.write(&[cmd])?;
        Ok(())
    }

    fn data(&mut self, data: &[u8]) -> Result<()> {
        self.dc.set_high();
        for chunk in data.chunks(SPI_CHUNK) {
            self.spi.write(chunk)?;
        }
        Ok(())
    }

    /// The controller pulls BUSY low while it is working.
    fn wait_idle(&mut self, what: &str, timeout: Duration) -> Result<()> {
        let start = Instant::now();
        while self.busy.is_low() {
            if start.elapsed() > timeout {
                bail!(
                    "display stayed busy during {what} for {timeout:?}; check the cable and the HAT switches"
                );
            }
            sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    fn reset(&mut self) {
        self.rst.set_high();
        sleep(Duration::from_millis(200));
        self.rst.set_low();
        sleep(Duration::from_millis(5));
        self.rst.set_high();
        sleep(Duration::from_millis(200));
    }

    fn init(&mut self) -> Result<()> {
        self.pwr.set_high();
        sleep(Duration::from_millis(10));
        self.reset();
        self.command(0x01)?; // power setting
        self.data(&[0x37, 0x00])?;
        self.command(0x00)?; // panel setting
        self.data(&[0xCF, 0x08])?;
        // Booster soft start (UC8159c R06h): 10 ms soft start, driving strength 3 of 6, minimum
        // off time 6.77 us, for all three phases. Waveshare's V1 demo sends 0xC7, 0xCC, 0x28,
        // whose phase A/B strength codes (000b, 001b) are reserved in the datasheet; with them,
        // black areas and thin strokes come out with light horizontal streaks. Strength 5 draws
        // thin strokes best but puts dark streaks into white areas below large black ones, and
        // strength 6 breaks the image, so stay at 3.
        self.command(0x06)?;
        self.data(&[0x27, 0x27, 0x27])?;
        self.command(0x04)?; // power on
        self.wait_idle("power on", Duration::from_secs(5))?;
        // PLL: 33 Hz (M=7, N=6) instead of Waveshare's 50 Hz (0x3C). The longer line time drives
        // thin strokes more reliably; a full refresh takes ~6.3 s instead of ~4.2 s.
        self.command(0x30)?;
        self.data(&[0x3E])?;
        self.command(0x41)?; // temperature sensor: internal
        self.data(&[0x00])?;
        self.command(0x50)?; // VCOM and data interval
        self.data(&[0x77])?;
        self.command(0x60)?; // TCON
        self.data(&[0x22])?;
        self.command(0x61)?; // resolution
        self.data(&[
            (WIDTH >> 8) as u8,
            WIDTH as u8,
            (HEIGHT >> 8) as u8,
            HEIGHT as u8,
        ])?;
        self.command(0x82)?; // VCOM DC
        self.data(&[0x1E])?;
        self.command(0xE5)?; // flash mode: load the waveform from the SPI flash on the panel's FPC
        self.data(&[0x03])?;
        // Source power saving (R E3h): SD_W = 7.5 us whenever a source output flips polarity,
        // which evens out thin strokes a little further.
        self.command(0xE3)?;
        self.data(&[0x0F])?;
        Ok(())
    }

    fn sleep_panel(&mut self) -> Result<()> {
        self.command(0x02)?; // power off
        self.wait_idle("power off", Duration::from_secs(5))?;
        self.command(0x07)?; // deep sleep
        self.data(&[0xA5])?;
        sleep(Duration::from_millis(100));
        self.pwr.set_low();
        Ok(())
    }

    /// Shows a full frame: wakes the panel, draws, and puts it back into deep sleep.
    pub fn show(&mut self, canvas: &Canvas) -> Result<()> {
        if canvas.width != WIDTH || canvas.height != HEIGHT {
            bail!(
                "frame is {}x{}, panel is {WIDTH}x{HEIGHT}",
                canvas.width,
                canvas.height
            );
        }
        let frame = pack(canvas);
        self.init()?;
        self.command(0x10)?;
        self.data(&frame)?;
        self.command(0x12)?; // refresh
        sleep(Duration::from_millis(100));
        let result = self.wait_idle("refresh", Duration::from_secs(30));
        // Always try to power down, even if the refresh timed out.
        let slept = self.sleep_panel();
        result.and(slept)
    }

    pub fn clear(&mut self) -> Result<()> {
        self.show(&Canvas::new(WIDTH, HEIGHT))
    }
}

/// Packs the canvas into the V1 frame format: 4 bits per pixel, 0x0 = black, 0x3 = white.
fn pack(c: &Canvas) -> Vec<u8> {
    let mut out = Vec::with_capacity((WIDTH * HEIGHT / 2) as usize);
    for y in 0..HEIGHT {
        for x in (0..WIDTH).step_by(2) {
            let nib = |x| if c.is_black(x, y) { 0x0 } else { 0x3 };
            out.push((nib(x) << 4) | nib(x + 1));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::canvas::Ink;

    #[test]
    fn packs_pixels() {
        let mut c = Canvas::new(WIDTH, HEIGHT);
        c.set(1, 0, Ink::Black);
        c.set(2, 0, Ink::Black);
        let p = pack(&c);
        assert_eq!(p.len(), 640 * 384 / 2);
        assert_eq!(p[0], 0x30);
        assert_eq!(p[1], 0x03);
        assert_eq!(p[2], 0x33);
    }
}

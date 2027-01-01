/***************************************************************************
 *
 * Hi Happy Garden
 * Copyright (C) 2023/2027 Antonio Salsi <passy.linux@zresa.it>
 *
 * This program is free software; you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation; either version 2 of the License, or
 * any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU General Public License for more details.
 *
 * You should have received a copy of the GNU General Public License along
 * with this program; if not, see <https://www.gnu.org/licenses/>.
 *
 ***************************************************************************/

//! Control channel: the hands and eyes of whoever sits in front of the
//! emulated board.
//!
//! A Unix socket taking one text command per line and answering each with
//! one or more lines: press the buttons, turn the encoder, look at the
//! display, the relays and the LEDs, take the access point away. The
//! terminal stays the board UART, so the firmware log and the AT commands
//! are not mixed with these.
//!
//! ```text
//! scripts/hhg-emulator-cli.sh enc cw 3
//! echo display | socat - UNIX-CONNECT:/tmp/hhg-emulator.sock
//! ```

use alloc::format;
use alloc::string::{String, ToString};
use core::fmt::Write as _;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

use super::board;
use super::cyw43;
use super::gpio::{self, drive_input};
use super::sh1106;
use super::shield::{self, Fault, Load};

/// Held long enough to get past the 50 ms debounce of the button drivers
const PRESS_TIME: Duration = Duration::from_millis(100);

/// Past the 300 ms long press of the display input handling
const LONG_PRESS_TIME: Duration = Duration::from_millis(800);

/// Between two encoder edges: past the 6 ms debounce, and long enough for
/// the encoder task to read the pins of each step
const ENCODER_EDGE_TIME: Duration = Duration::from_millis(20);

/// Upper bound of the steps a single `enc` command takes
const MAX_ENCODER_STEPS: u32 = 100;

pub(super) const HELP: &str = "\
commands:
  help                         this text
  status                       relays, feedback, RGB LED, CYW43 LED, valve current,
                               supply, overcurrent, relay feedback logic (GPIO 5),
                               shield faults, loads and bus, WiFi
                               (forced marks a manual override, ! a forced feedback)
  display                      the screen, drawn with half blocks
  display pbm <file>           the screen saved as a PBM image
  btn click|press|release|long front panel button
  enc cw|ccw [steps]           turn the encoder, 1 step by default
  enc click|press|release|long encoder push button
  wifi up|down                 access point in or out of range
  gpio <pin> high|low|float    drive an input pin by hand
  adc <pin> <0-4095>|float     put a voltage on an ADC pin (26-29)
shield model (the valves react to the relays, see hardware_shield.md §7):
  fault <load> <kind>          inject a fault, <load> is master (K5 and MV) or a zone 1-4:
                                 short    output shorted once fed: OcFault low, feedback
                                          dead on every zone, current over 1 A
                                 open     valve disconnected: feedback live, no current
                                 noclose  relay never closes: feedback dead, no current
                                 welded   relay never opens: live and drawing with K5 on
                                 none     repaired
  fault clear                  repair every load
  load <load> <mA>             holding current of a valve (default 300, inrush 2.5x
                               for 150 ms), 0-5000
  supply on|off                24 V on the DC bus (3200 on GPIO 28) or none (0)
  shield reset                 repair every load, default loads, release fb, valve,
                               supply, oc and the relay feedback logic pin (GPIO 5)
manual overrides, over the shield model:
  fb <zone> live|dead|float    force a zone feedback (1-4), float follows the shield again
  valve <0-4095>|float         valve current sense reading (adc on GPIO 26), float
                               gives the 50 Hz current of the loads back
  supply <0-4095>|float        24 V presence reading (adc on GPIO 28), under 1880 the
                               valve bus is unpowered
  oc fault|clear               overcurrent comparator (GPIO 27): short or back to the
                               shield";

/// Starts serving the control channel on the Unix socket at `path`.
///
/// A stale socket file left by an emulator that did not exit cleanly is
/// replaced; one still answered by a running emulator is an error.
pub(super) fn start(path: &Path) -> std::io::Result<()> {
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(std::io::Error::new(ErrorKind::AddrInUse, "another emulator is serving this control socket"));
        }
        std::fs::remove_file(path)?;
    }

    let listener = UnixListener::bind(path)?;
    std::thread::Builder::new()
        .name("emu_control".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = std::thread::Builder::new()
                    .name("emu_control_client".into())
                    .spawn(move || serve(stream));
            }
        })?;
    Ok(())
}

fn serve(stream: UnixStream) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else {
            return;
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let reply = match execute(line) {
            Ok(reply) => reply,
            Err(e) => format!("ERR {e}"),
        };
        if writeln!(writer, "{reply}").is_err() {
            return;
        }
    }
}

/// Runs one control command, returning its output.
pub(super) fn execute(line: &str) -> Result<String, String> {
    let mut words = line.split_whitespace();
    let command = words.next().unwrap_or("");
    let args: alloc::vec::Vec<&str> = words.collect();

    match (command, args.as_slice()) {
        ("help", []) => Ok(HELP.to_string()),
        ("status", []) => Ok(status()),
        ("display", []) => Ok(sh1106::render_text()),
        ("display", ["pbm", file]) => {
            std::fs::write(file, sh1106::render_pbm()).map_err(|e| format!("{file}: {e}"))?;
            Ok(format!("OK {file}"))
        }
        ("btn", [action]) => button(board::BTN, action),
        ("enc", ["cw" | "ccw"]) => rotate(args[0] == "cw", 1),
        ("enc", [direction @ ("cw" | "ccw"), steps]) => {
            let steps = steps.parse::<u32>().map_err(|_| format!("bad step count: {steps}"))?;
            if steps == 0 || steps > MAX_ENCODER_STEPS {
                return Err(format!("steps must be 1..={MAX_ENCODER_STEPS}"));
            }
            rotate(*direction == "cw", steps)
        }
        ("enc", [action]) => button(board::ENCODER_BTN, action),
        ("wifi", ["up"]) => {
            cyw43::set_ap_in_range(true);
            Ok("OK".to_string())
        }
        ("wifi", ["down"]) => {
            cyw43::set_ap_in_range(false);
            Ok("OK".to_string())
        }
        ("gpio", [pin, level]) => {
            let pin = pin.parse::<u32>().map_err(|_| format!("bad pin: {pin}"))?;
            let level = match *level {
                "high" => Some(true),
                "low" => Some(false),
                "float" => None,
                other => return Err(format!("bad level: {other}")),
            };
            drive_input(pin, level);
            Ok("OK".to_string())
        }
        ("adc", [pin, value]) => {
            let pin = pin.parse::<u32>().map_err(|_| format!("bad pin: {pin}"))?;
            let raw = match *value {
                "float" => None,
                raw => match raw.parse::<u16>() {
                    Ok(raw) if raw <= gpio::ADC_MAX => Some(raw),
                    _ => return Err(format!("bad ADC value: {raw} (0-{})", gpio::ADC_MAX)),
                },
            };
            if !gpio::drive_adc(pin, raw) {
                return Err(format!("GPIO {pin} has no ADC input"));
            }
            Ok("OK".to_string())
        }
        ("fb", [zone, state]) => {
            let pin = zone
                .parse::<usize>()
                .ok()
                .and_then(|zone| zone.checked_sub(1))
                .and_then(|zone| board::RELAY_FEEDBACK.get(zone))
                .ok_or_else(|| format!("bad zone: {zone} (1-{})", board::RELAY_FEEDBACK.len()))?;
            // Active low: a live zone pulls its feedback down
            let level = match *state {
                "live" => Some(false),
                "dead" => Some(true),
                "float" => None,
                other => return Err(format!("bad feedback state: {other} (live|dead|float)")),
            };
            drive_input(*pin, level);
            Ok("OK".to_string())
        }
        ("valve", [value]) => execute(&format!("adc {} {value}", board::VALVE_CURRENT)),
        ("supply", ["on"]) => execute(&format!("adc {} float", board::SUPPLY_SENSE)),
        ("supply", ["off"]) => execute(&format!("adc {} 0", board::SUPPLY_SENSE)),
        ("supply", [value]) => execute(&format!("adc {} {value}", board::SUPPLY_SENSE)),
        ("fault", ["clear"]) => {
            shield::reset_faults();
            gpio::rewire();
            Ok("OK".to_string())
        }
        ("fault", [load, kind]) => {
            let load = parse_load(load)?;
            let fault = Fault::parse(kind).ok_or_else(|| format!("bad fault: {kind} (short|open|noclose|welded|none)"))?;
            shield::set_fault(load, fault);
            gpio::rewire();
            Ok("OK".to_string())
        }
        ("load", [load, ma]) => {
            let load = parse_load(load)?;
            let ma = ma
                .parse::<u32>()
                .ok()
                .filter(|&ma| ma <= shield::MAX_LOAD_MA)
                .ok_or_else(|| format!("bad load: {ma} (0-{} mA)", shield::MAX_LOAD_MA))?;
            shield::set_load(load, ma);
            gpio::rewire();
            Ok("OK".to_string())
        }
        ("shield", ["reset"]) => {
            shield::reset();
            for &pin in &board::RELAY_FEEDBACK {
                drive_input(pin, None);
            }
            drive_input(board::OC_FAULT, None);
            drive_input(board::FAULT_BACK_ENABLED, None);
            gpio::drive_adc(board::VALVE_CURRENT, None);
            // Rewires the shield too
            gpio::drive_adc(board::SUPPLY_SENSE, None);
            Ok("OK".to_string())
        }
        ("oc", [state]) => {
            // Active low: a short pulls the comparator output down, clear
            // leaves it to the pull-up
            let level = match *state {
                "fault" => Some(false),
                "clear" => None,
                other => return Err(format!("bad overcurrent state: {other} (fault|clear)")),
            };
            drive_input(board::OC_FAULT, level);
            Ok("OK".to_string())
        }
        _ => Err(format!("unknown command: {line} (try help)")),
    }
}

/// `master` or a zone 1-4
fn parse_load(word: &str) -> Result<Load, String> {
    Load::parse(word).ok_or_else(|| format!("bad load: {word} (master|1-{})", shield::ZONES))
}

/// The front panel and encoder buttons are pull-up inputs, active low.
fn button(pin: u32, action: &str) -> Result<String, String> {
    let press = || drive_input(pin, Some(false));
    // Released means nothing drives the pin: the pull-up takes it high
    let release = || drive_input(pin, None);

    match action {
        "press" => press(),
        "release" => release(),
        "click" => {
            press();
            std::thread::sleep(PRESS_TIME);
            release();
        }
        "long" => {
            press();
            std::thread::sleep(LONG_PRESS_TIME);
            release();
        }
        other => return Err(format!("bad button action: {other} (click|press|release|long)")),
    }
    // Leaves the release past the debounce window before the next command
    std::thread::sleep(PRESS_TIME);
    Ok("OK".to_string())
}

/// Turns the encoder one detent at a time: two quadrature edges per detent,
/// the sequence the encoder driver decodes.
fn rotate(clockwise: bool, steps: u32) -> Result<String, String> {
    for _ in 0..steps * 2 {
        let ccw = gpio::level(board::ENCODER_CCW);
        let cw = gpio::level(board::ENCODER_CW);

        // Clockwise:          00 -> 01 -> 11 -> 10 -> 00 (bit 1 CCW, bit 0 CW)
        // Counter-clockwise:  00 -> 10 -> 11 -> 01 -> 00
        // Exactly one phase changes per edge: which one depends on the state
        let toggle_cw = (ccw == cw) == clockwise;
        if toggle_cw {
            drive_input(board::ENCODER_CW, Some(!cw));
        } else {
            drive_input(board::ENCODER_CCW, Some(!ccw));
        }
        std::thread::sleep(ENCODER_EDGE_TIME);
    }
    Ok("OK".to_string())
}

fn status() -> String {
    let mut out = String::new();

    let relays = board::RELAYS
        .iter()
        .enumerate()
        .map(|(zone, &pin)| format!("{}:{}", zone + 1, if gpio::output_level(pin) == Some(true) { "ON" } else { "off" }))
        .collect::<alloc::vec::Vec<_>>()
        .join(" ");
    let _ = writeln!(out, "relays     {relays}");
    let _ = writeln!(out, "master     {}", if gpio::output_level(board::RELAY_MASTER) == Some(true) { "ON" } else { "off" });

    let feedback = board::RELAY_FEEDBACK
        .iter()
        .enumerate()
        // Active low: a low feedback is a live zone output
        .map(|(zone, &pin)| {
            format!("{}:{}{}", zone + 1, if gpio::level(pin) { "off" } else { "LIVE" }, if gpio::input_driven(pin) { "!" } else { "" })
        })
        .collect::<alloc::vec::Vec<_>>()
        .join(" ");
    // ! marks a feedback forced with fb
    let _ = writeln!(out, "feedback   {feedback}");

    let _ = writeln!(
        out,
        "rgb led    r:{} g:{} b:{} (PWM level, 0-255)",
        gpio::pwm_level(board::LED_RED),
        gpio::pwm_level(board::LED_GREEN),
        gpio::pwm_level(board::LED_BLUE)
    );
    let _ = writeln!(out, "cyw43 led  {}", if gpio::wl_gpio(board::CYW43_LED) { "ON" } else { "off" });
    let _ = writeln!(out, "valve adc  {} (raw, 0-{}){}", gpio::adc_level(board::VALVE_CURRENT).unwrap_or(0), gpio::ADC_MAX,
        if gpio::adc_driven(board::VALVE_CURRENT) { " forced" } else { "" });
    let _ = writeln!(out, "valve rms  {} mA (shield model)", shield::current_rms_ma());
    let _ = writeln!(out, "supply adc {} (raw, 0-{}){}", gpio::adc_level(board::SUPPLY_SENSE).unwrap_or(0), gpio::ADC_MAX,
        if gpio::adc_driven(board::SUPPLY_SENSE) { " forced" } else { "" });
    // Active low: a low comparator output is a short
    let _ = writeln!(out, "overcurrent {}{}", if gpio::level(board::OC_FAULT) { "off" } else { "FAULT" },
        if gpio::input_driven(board::OC_FAULT) { " forced" } else { "" });
    // High: shield without the relay feedback logic, the §7 checks are skipped
    let _ = writeln!(out, "relay fb   {}{}", if gpio::level(board::FAULT_BACK_ENABLED) { "DISABLED (GPIO 5 high)" } else { "enabled" },
        if gpio::input_driven(board::FAULT_BACK_ENABLED) { " forced" } else { "" });
    let _ = writeln!(out, "{}", shield::describe());
    let _ = writeln!(out, "wifi       {}", cyw43::describe());
    let _ = write!(out, "display    {} lit pixels", sh1106::lit_pixels());
    out
}

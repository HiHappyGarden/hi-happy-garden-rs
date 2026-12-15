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

//! Hi Happy Garden firmware on the emulated Pico 2 W board.
//!
//! The host counterpart of `src/main.c`: prints the banner and hands control
//! to the firmware `start()`. The terminal is UART0, so the log shows up
//! here and AT commands are typed in; buttons, encoder, display and relays
//! are on the control socket, driven by `scripts/hhg-emulator-cli.sh`. Built
//! with the `tests` feature it runs the firmware test suite instead and exits
//! with 0 only if every test passed.
//!
//! ```text
//! cargo run --no-default-features --features emulator,encryption --bin hhg-emulator -- --flash hhg-flash.bin
//! cargo run --no-default-features --features emulator,encryption,tests --bin hhg-emulator
//! cargo run --no-default-features --features emulator,encryption,tests --bin hhg-emulator -- --only RelaysTests
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
Usage: hhg-emulator [--flash <image>] [--control <socket> | --no-control] [--offline]
                    [--only <patterns>]

Options:
  --flash <image>     keep the flash partition in <image>, created blank if missing,
                      so configuration and data survive a restart (default: RAM only)
  --control <socket>  control socket path (default: $XDG_RUNTIME_DIR/hhg-emulator.sock,
                      or /tmp/hhg-emulator.sock)
  --no-control        do not serve the control socket
  --offline           no WiFi access point in range (default: online, traffic goes
                      out through the host network)
  --only <patterns>   tests build only: run just the tests whose Group::test_name
                      contains one of the comma-separated patterns, case ignored
                      (e.g. RelaysTests, shield, RelaysTests,EmulatorTests::test_oc)
  -h, --help          print this help";

fn default_control_socket() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("hhg-emulator.sock")
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut flash_image = None;
    let mut control = Some(default_control_socket());
    let mut online = true;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--flash" | "--control" => {
                let Some(value) = args.next() else {
                    eprintln!("{arg} needs a value\n\n{USAGE}");
                    return ExitCode::FAILURE;
                };
                if arg == "--flash" {
                    flash_image = Some(value);
                } else {
                    control = Some(PathBuf::from(value));
                }
            }
            "--only" => {
                let Some(patterns) = args.next() else {
                    eprintln!("--only needs a value\n\n{USAGE}");
                    return ExitCode::FAILURE;
                };
                #[cfg(feature = "tests")]
                ::main::emulator::set_test_filter(&patterns);
                #[cfg(not(feature = "tests"))]
                {
                    eprintln!("--only {patterns}: this build has no tests, add the tests feature");
                    return ExitCode::FAILURE;
                }
            }
            "--no-control" => control = None,
            "--offline" => online = false,
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument: {other}\n\n{USAGE}");
                return ExitCode::FAILURE;
            }
        }
    }

    if let Some(path) = flash_image
        && let Err(e) = ::main::emulator::set_flash_image(&path)
    {
        eprintln!("cannot use {path} as flash image: {e:?}");
        return ExitCode::FAILURE;
    }

    ::main::emulator::set_online(online);

    // Not fatal: the firmware runs the same, only without remote hands
    let served = control.filter(|socket| match ::main::emulator::start_control(socket) {
        Ok(()) => {
            eprintln!("emulator: control socket {}", socket.display());
            true
        }
        Err(e) => {
            eprintln!("emulator: control socket {} not available: {e}", socket.display());
            false
        }
    });

    println!("===================================\r");
    println!("=== Hi Happy Garden RS {} ======\r", env!("CARGO_PKG_VERSION"));
    println!("===     emulated Pico 2 W     =====\r");
    println!("===================================\r\n\r");

    // Returns when the scheduler stops, on SIGINT or SIGTERM
    unsafe { ::main::start() };

    // Only the socket this emulator created: another one may own the path
    if let Some(socket) = served {
        let _ = std::fs::remove_file(socket);
    }

    ExitCode::SUCCESS
}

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


//! `AppMain` tests. The FSM thread itself is not started (it would take
//! over the display, the UART and the relays); its steps are tested where
//! they are plain functions.

use osal_rs::os::types::EventBits;
use osal_rs::utils::{Bytes, Result};

use super::{AppMain, MainState};
use crate::apps::signals::error::ErrorSignal;
use crate::apps::signals::status::{StatusFlag, StatusSignal};
use crate::drivers::platform::GpioPeripheral::{self, Relay0, Relay1, Relay2, Relay3, RelayMaster};
use crate::drivers::relays::Relays;
use crate::drivers::signals::relay::tests as relay_signal;
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::relays::ZoneFault;
use crate::traits::signal::Signal;
use crate::apps::config::config_shared;

const TAG: &str = "AppMainTests";

/// Runs `check_config` from `CheckConfig` with `serial`, restoring the serial
/// and the status bits it touches.
fn check_config_with(serial: &str) -> Result<(MainState, MainState, EventBits)> {
    let backup = config_shared!().get_serial();
    config_shared!().set_serial(&Bytes::from(serial));

    let mut current = MainState::CheckConfig;
    let mut old = MainState::EnableDisplay;
    StatusSignal::set(StatusFlag::CheckConfig.into());
    AppMain::check_config(&mut current, &mut old);
    let status = StatusSignal::get();

    StatusSignal::clear(EventBits::from(StatusFlag::CheckConfig) | EventBits::from(StatusFlag::EnableWifi));
    config_shared!().set_serial(&backup);
    Ok((current, old, status))
}

fn test_check_config_with_serial() -> Result<()> {
    let (current, old, status) = check_config_with("HHG-TEST")?;
    test_assert_eq!(current, MainState::EnableWifi);
    test_assert_eq!(old, MainState::CheckConfig);
    test_assert!(StatusFlag::EnableWifi.check_signal(status));
    test_assert!(!StatusFlag::CheckConfig.check_signal(status));
    Ok(())
}

fn test_check_config_without_serial() -> Result<()> {
    // No serial yet: the FSM waits in CheckConfig (the wizard sets it)
    let (current, old, _) = check_config_with("")?;
    test_assert_eq!(current, MainState::CheckConfig);
    test_assert_eq!(old, MainState::EnableDisplay);
    Ok(())
}

fn test_main_state_to_status_flag() -> Result<()> {
    // The start-up states are private to the FSM: no bit on StatusSignal
    for state in [MainState::None, MainState::Startup, MainState::EnableSystemHandler, MainState::EnableSession,
                  MainState::EnableParser, MainState::EnableDisplay] {
        test_assert_eq!(EventBits::from(StatusFlag::from(state)), 0, "{state:?}");
    }
    for (state, flag) in [
        (MainState::CheckConfig, StatusFlag::CheckConfig),
        (MainState::EnableWifi, StatusFlag::EnableWifi),
        (MainState::Ready, StatusFlag::Ready),
        (MainState::Error, StatusFlag::Error),
        (MainState::Reset, StatusFlag::Reset),
    ] {
        test_assert_eq!(StatusFlag::from(state), flag);
    }
    Ok(())
}

/// Where a fault can be detected, with the bit of a [`ZoneFault::ZONE`] one
const FAULT_SOURCES: [(Option<GpioPeripheral>, StatusFlag); 6] = [
    (Some(Relay0), StatusFlag::ErrorZoneRelay0),
    (Some(Relay1), StatusFlag::ErrorZoneRelay1),
    (Some(Relay2), StatusFlag::ErrorZoneRelay2),
    (Some(Relay3), StatusFlag::ErrorZoneRelay3),
    (Some(RelayMaster), StatusFlag::ErrorZoneMaster),
    // No relay to blame: it concerns the whole system
    (None, StatusFlag::ErrorZoneSystem),
];

fn test_fault_flag() -> Result<()> {
    for fault in ZoneFault::faults(usize::MAX).into_iter().flatten() {
        for (relay, zone_flag) in FAULT_SOURCES {
            let expected = match fault.level() {
                ZoneFault::WARNING => StatusFlag::None,
                ZoneFault::ZONE => zone_flag,
                _ => StatusFlag::ErrorZoneSystem,
            };
            test_assert_eq!(AppMain::fault_flag(relay, fault), expected, "{fault:?} on {relay:?}");
        }
    }
    Ok(())
}

/// Sets and clears relay faults with `signal`, and checks what the callbacks
/// of `AppMain` publish.
fn check_relay_callbacks(signal: fn(Option<GpioPeripheral>, Option<ZoneFault>, bool) -> Result<()>) -> Result<()> {
    AppMain::set_relay_callbacks();
    let before = (ErrorSignal::get(), StatusSignal::get());

    for (fault, flag) in [
        (ZoneFault::OpenCircuit, StatusFlag::None),
        (ZoneFault::Short, StatusFlag::ErrorZoneRelay1),
        (ZoneFault::ZoneWelded, StatusFlag::ErrorZoneSystem),
    ] {
        signal(Some(Relay1), Some(fault), true)?;
        let set = (ErrorSignal::get(), StatusSignal::get());
        // The relay opens: its fault stays
        signal(Some(Relay1), None, false)?;
        let opened = (ErrorSignal::get(), StatusSignal::get());
        signal(Some(Relay1), Some(fault), false)?;
        let cleared = (ErrorSignal::get(), StatusSignal::get());

        test_assert_eq!(set, (before.0 | fault as EventBits, before.1 | EventBits::from(flag)), "{fault:?} set");
        test_assert_eq!(opened, set, "{fault:?} relay opened");
        test_assert_eq!(cleared, before, "{fault:?} cleared");
    }
    Ok(())
}

/// Two zones with the same fault, reset one at a time: each reset clears the
/// flag of its zone, `ErrorSignal` keeps the fault until the last one.
fn test_zone_reset_flags() -> Result<()> {
    AppMain::set_relay_callbacks();
    let relays = Relays::shared();
    relays.reset_faults();
    let before = (ErrorSignal::get(), StatusSignal::get());
    let short = ZoneFault::Short as EventBits;
    let (zone0, zone1) = (EventBits::from(StatusFlag::ErrorZoneRelay0), EventBits::from(StatusFlag::ErrorZoneRelay1));

    relay_signal::signal_shared(Some(Relay0), Some(ZoneFault::Short), true)?;
    relay_signal::signal_shared(Some(Relay1), Some(ZoneFault::Short), true)?;
    let both = (ErrorSignal::get(), StatusSignal::get());
    relays.reset_zone(Relay1);
    let first = (ErrorSignal::get(), StatusSignal::get());
    relays.reset_zone(Relay0);
    let last = (ErrorSignal::get(), StatusSignal::get());
    relays.reset_faults();

    test_assert_eq!(both, (before.0 | short, before.1 | zone0 | zone1));
    test_assert_eq!(first, (before.0 | short, before.1 | zone0));
    test_assert_eq!(last, before);
    Ok(())
}

fn test_relay_callbacks() -> Result<()> {
    check_relay_callbacks(relay_signal::signal_shared)
}

#[cfg(feature = "emulator")]
fn test_relay_callbacks_from_isr() -> Result<()> {
    check_relay_callbacks(relay_signal::signal_shared_from_isr)
}

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_check_config_with_serial,
        test_check_config_without_serial,
        test_main_state_to_status_flag,
        test_fault_flag,
        test_relay_callbacks,
        test_zone_reset_flags,
    );
    #[cfg(feature = "emulator")]
    run_tests!(TAG, stats; test_relay_callbacks_from_isr);
}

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
use crate::apps::signals::status::{StatusFlag, StatusSignal};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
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

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_check_config_with_serial,
        test_check_config_without_serial,
        test_main_state_to_status_flag,
    );
}

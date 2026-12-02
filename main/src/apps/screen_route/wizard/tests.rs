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

//! Wizard screen tests: the whole first boot flow, WiFi off, driven frame
//! by frame with the encoder flags the display task would pass.

use alloc::sync::Arc;

use osal_rs::os::{Mutex, MutexFn, System, SystemFn};
use osal_rs::os::types::{EventBits, TickType};
use osal_rs::utils::{Error, Result};

use super::{FSMState, ScreenWizard};
use crate::apps::config::config_shared;
use crate::apps::signals::display::DisplayFlag::{
    self, EncoderButtonPressed, EncoderButtonReleased, EncoderRotatedClockwise,
};
use crate::apps::test_helpers::{MockLcd, mock_rtc, with_draw_restored, with_test_user};
use crate::apps::utils::serial_from_uid;
use crate::drivers::platform::Hardware;
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::hardware::HardwareFn;
use crate::traits::rtc::RTC;
use crate::traits::screen::{Nav, ScreenRoute, ScreenRouteCtx};

const TAG: &str = "WizardTests";

/// Longer than the long press threshold of `Input` (300 ticks).
const LONG_PRESS: TickType = 350;

/// 2026-10-14 00:00:00 UTC: the date and time the editors start from.
const NOW: i64 = 1_791_936_000;

/// One frame of the wizard with the input `flag`.
fn frame(wizard: &mut ScreenWizard, lcd: &mut MockLcd, rtc: &Arc<Mutex<dyn RTC + 'static>>, flag: DisplayFlag) -> Result<Nav> {
    let mut display_signal = flag as EventBits;
    let mut status_signal: EventBits = 0;
    wizard.renderize(&mut ScreenRouteCtx { lcd, display_signal: &mut display_signal, status_signal: &mut status_signal, rtc })
}

/// Confirms the input of the current step with a long encoder press.
fn confirm_input(wizard: &mut ScreenWizard, lcd: &mut MockLcd, rtc: &Arc<Mutex<dyn RTC + 'static>>) -> Result<()> {
    frame(wizard, lcd, rtc, DisplayFlag::None)?;
    frame(wizard, lcd, rtc, EncoderButtonPressed)?;
    System::delay(LONG_PRESS);
    frame(wizard, lcd, rtc, EncoderButtonReleased)?;
    Ok(())
}

/// Confirms each field of the date or time editor of the current step.
fn confirm_editor(wizard: &mut ScreenWizard, lcd: &mut MockLcd, rtc: &Arc<Mutex<dyn RTC + 'static>>) -> Result<()> {
    frame(wizard, lcd, rtc, DisplayFlag::None)?;
    for _ in 0..3 {
        frame(wizard, lcd, rtc, EncoderButtonReleased)?;
    }
    Ok(())
}

fn expect_state(wizard: &ScreenWizard, state: FSMState, step: &str) -> Result<()> {
    test_assert!(wizard.fsm_state == state, "wizard not on the expected step after {step}");
    Ok(())
}

/// Runs the wizard with WiFi off and answers `dst` to the last question,
/// starting from the opposite DST setting so the answer is a real change.
/// The live configuration (and its file) is restored afterwards.
fn run_wizard(dst: bool) -> Result<()> {
    with_test_user(|| with_draw_restored(|| {
        let backup = {
            let mut config = config_shared!();
            let backup = *config;
            config.get_wifi_config().set_enabled(false);
            config.get_daylight_saving_time().set_enabled(!dst);
            backup
        };

        let ret = (|| {
            let mut lcd = MockLcd::new();
            let rtc = mock_rtc(NOW);
            let mut wizard = ScreenWizard::new();

            confirm_input(&mut wizard, &mut lcd, &rtc)?;
            expect_state(&wizard, FSMState::Email, "serial")?;
            confirm_input(&mut wizard, &mut lcd, &rtc)?;
            expect_state(&wizard, FSMState::EmailPasswd, "email")?;
            confirm_input(&mut wizard, &mut lcd, &rtc)?;
            expect_state(&wizard, FSMState::EnableWifi, "password")?;

            frame(&mut wizard, &mut lcd, &rtc, DisplayFlag::None)?;
            frame(&mut wizard, &mut lcd, &rtc, EncoderButtonReleased)?;
            expect_state(&wizard, FSMState::Date, "WiFi off")?;

            confirm_editor(&mut wizard, &mut lcd, &rtc)?;
            expect_state(&wizard, FSMState::Time, "date")?;
            confirm_editor(&mut wizard, &mut lcd, &rtc)?;
            expect_state(&wizard, FSMState::EnableDst, "time")?;

            // The check starts on the current setting (!dst): one rotation toggles it
            frame(&mut wizard, &mut lcd, &rtc, DisplayFlag::None)?;
            frame(&mut wizard, &mut lcd, &rtc, EncoderRotatedClockwise)?;
            let nav = frame(&mut wizard, &mut lcd, &rtc, EncoderButtonReleased)?;

            match nav {
                Nav::Replace { id, .. } => test_assert_eq!(id, "ScreenMenu", "menu pushed with the wrong id"),
                _ => return Err(Error::UnhandledOwned(alloc::format!("DST={dst}: wizard did not end on the menu"))),
            }

            let mut config = config_shared!();
            test_assert_eq!(config.get_daylight_saving_time().is_enabled(), dst, "DST answer not saved");
            test_assert!(!config.get_wifi_config().is_enabled(), "WiFi left enabled");
            let serial = serial_from_uid(&Hardware::get_unique_id());
            test_assert_eq!(config.get_serial().as_raw_bytes(), &serial[..], "serial not saved");
            test_assert_eq!(rtc.lock()?.get_timestamp()?, NOW, "RTC not set to the confirmed date and time");
            Ok(())
        })();

        {
            let mut config = config_shared!();
            *config = backup;
            config.apply_locale();
            config.apply_daylight_saving_time();
            config.apply_ntp();
            config.apply_wifi();
            config.apply_session();
            config.save()?;
        }
        ret
    }))
}

/// Answering "no" to DST must end the wizard as "yes" does.
fn test_wizard_dst_off() -> Result<()> {
    run_wizard(false)
}

fn test_wizard_dst_on() -> Result<()> {
    run_wizard(true)
}

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_wizard_dst_off,
        test_wizard_dst_on,
    );
}

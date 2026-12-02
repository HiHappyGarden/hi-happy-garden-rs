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

use osal_rs::os::MutexFn;
use osal_rs::utils::{Error, Result};

use super::{FSMState, ScreenWizard};
use crate::apps::config::config_shared;
use crate::apps::signals::display::DisplayFlag::{self, EncoderButtonReleased, EncoderRotatedClockwise};
use crate::apps::test_helpers::{
    MockLcd, confirm_editor, confirm_input, frame, mock_rtc, with_config_restored, with_draw_restored, with_test_user,
};
use crate::apps::utils::serial_from_uid;
use crate::drivers::platform::Hardware;
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::hardware::HardwareFn;
use crate::traits::screen::Nav;

const TAG: &str = "WizardTests";

/// 2026-10-14 00:00:00 UTC: the date and time the editors start from.
const NOW: i64 = 1_791_936_000;

fn expect_state(wizard: &ScreenWizard, state: FSMState, step: &str) -> Result<()> {
    test_assert!(wizard.fsm_state == state, "wizard not on the expected step after {step}");
    Ok(())
}

/// Runs the wizard with WiFi off and answers `dst` to the last question,
/// starting from the opposite DST setting so the answer is a real change.
/// The live configuration (and its file) is restored afterwards.
fn run_wizard(dst: bool) -> Result<()> {
    with_config_restored(|| with_test_user(|| with_draw_restored(|| {
        {
            let mut config = config_shared!();
            config.get_wifi_config().set_enabled(false);
            config.get_daylight_saving_time().set_enabled(!dst);
        }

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
    })))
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

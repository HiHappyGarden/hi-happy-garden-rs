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

//! Daylight saving time screen tests: the answer saved in the config.

use osal_rs::utils::Result;

use super::ScreenDaylightSavingTime;
use crate::apps::config::config_shared;
use crate::apps::signals::display::DisplayFlag::{self, ButtonReleased, EncoderButtonReleased, EncoderRotatedClockwise};
use crate::apps::test_helpers::{MockLcd, frame, mock_rtc, with_config_restored, with_draw_restored};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::screen::Nav;

const TAG: &str = "DstScreenTests";

fn set_dst(enabled: bool) {
    config_shared!().get_daylight_saving_time().set_enabled(enabled);
}

fn is_dst() -> bool {
    config_shared!().get_daylight_saving_time().is_enabled()
}

/// The check starts on the saved setting: one rotation and confirm flips it.
fn test_dst_toggle_saved() -> Result<()> {
    with_config_restored(|| with_draw_restored(|| {
        for start in [false, true] {
            set_dst(start);
            let mut lcd = MockLcd::new();
            let rtc = mock_rtc(0);
            let mut screen = ScreenDaylightSavingTime::new();
            frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
            frame(&mut screen, &mut lcd, &rtc, EncoderRotatedClockwise)?;
            let nav = frame(&mut screen, &mut lcd, &rtc, EncoderButtonReleased)?;
            test_assert!(matches!(nav, Nav::Pop(false)), "confirm did not close the screen");
            test_assert_eq!(is_dst(), !start, "DST answer not saved");
        }
        Ok(())
    }))
}

fn test_dst_cancel() -> Result<()> {
    with_config_restored(|| with_draw_restored(|| {
        set_dst(false);
        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(0);
        let mut screen = ScreenDaylightSavingTime::new();
        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        frame(&mut screen, &mut lcd, &rtc, EncoderRotatedClockwise)?;
        let nav = frame(&mut screen, &mut lcd, &rtc, ButtonReleased)?;
        test_assert!(matches!(nav, Nav::Pop(false)), "back did not close the screen");
        test_assert!(!is_dst(), "DST saved on back");
        Ok(())
    }))
}

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_dst_toggle_saved,
        test_dst_cancel,
    );
}

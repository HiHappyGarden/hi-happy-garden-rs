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

//! Manual screen tests: zone and minutes, driven frame by frame.

use osal_rs::utils::Result;

use super::{FSMState, ScreenManual};
use crate::apps::signals::display::DisplayFlag::{self, ButtonReleased, EncoderButtonReleased, EncoderRotatedClockwise};
use crate::apps::test_helpers::{MockLcd, frame, mock_rtc, with_draw_restored};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::screen::{Nav, Screen};

const TAG: &str = "ManualTests";

fn test_manual_flow() -> Result<()> {
    with_draw_restored(|| {
        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(0);
        let mut screen = ScreenManual::new();

        // No zone selected: the cursor starts on the first one
        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        frame(&mut screen, &mut lcd, &rtc, EncoderRotatedClockwise)?;
        let nav = frame(&mut screen, &mut lcd, &rtc, EncoderButtonReleased)?;
        test_assert!(matches!(nav, Nav::Stay));
        test_assert!(matches!(screen.fsm_state, FSMState::Minutes), "zone confirmed, minutes not asked");
        let zones = screen.zone.get_value()?.map(|(_, selected)| selected);
        test_assert_eq!(zones, [false, true, false, false], "wrong zone selected");

        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        for _ in 0..3 {
            frame(&mut screen, &mut lcd, &rtc, EncoderRotatedClockwise)?;
        }
        let nav = frame(&mut screen, &mut lcd, &rtc, EncoderButtonReleased)?;
        test_assert!(matches!(nav, Nav::Pop(false)), "minutes confirmed, screen not closed");
        test_assert_eq!(screen.minutes.get_value()?, 3);
        Ok(())
    })
}

/// Back on the minutes returns to the zone, back on the zone leaves.
fn test_manual_back() -> Result<()> {
    with_draw_restored(|| {
        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(0);
        let mut screen = ScreenManual::new();

        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        frame(&mut screen, &mut lcd, &rtc, EncoderButtonReleased)?;
        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        let nav = frame(&mut screen, &mut lcd, &rtc, ButtonReleased)?;
        test_assert!(matches!(nav, Nav::Stay));
        test_assert!(matches!(screen.fsm_state, FSMState::Zone), "back on minutes did not return to the zone");

        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        let nav = frame(&mut screen, &mut lcd, &rtc, ButtonReleased)?;
        test_assert!(matches!(nav, Nav::Pop(false)), "back on the zone did not leave the screen");
        Ok(())
    })
}

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_manual_flow,
        test_manual_back,
    );
}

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

//! Date and time screen tests: the RTC set from the two editors.

use osal_rs::os::MutexFn;
use osal_rs::utils::Result;

use super::{FSMState, ScreenDateTime};
use crate::apps::signals::display::DisplayFlag::{self, ButtonReleased, EncoderRotatedClockwise};
use crate::apps::test_helpers::{MockLcd, confirm_editor, frame, mock_rtc, with_draw_restored};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::screen::Nav;

const TAG: &str = "DateTimeScreenTests";

/// 2026-10-14 00:00:00 UTC: the date and time the editors start from.
const NOW: i64 = 1_791_936_000;

/// One hour more on the time editor: the RTC moves by one hour, whatever
/// the local offset (none of the EU DST changes falls on NOW).
fn test_date_time_saved() -> Result<()> {
    with_draw_restored(|| {
        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(NOW);
        let mut screen = ScreenDateTime::new();

        let nav = confirm_editor(&mut screen, &mut lcd, &rtc)?;
        test_assert!(matches!(nav, Nav::Stay));
        test_assert!(screen.fsm_state == FSMState::Time, "date confirmed, time not asked");

        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        frame(&mut screen, &mut lcd, &rtc, EncoderRotatedClockwise)?;
        let nav = confirm_editor(&mut screen, &mut lcd, &rtc)?;
        test_assert!(matches!(nav, Nav::Pop(false)), "time confirmed, screen not closed");
        test_assert_eq!(rtc.lock()?.get_timestamp()?, NOW + 3_600, "RTC not set to the confirmed date and time");
        Ok(())
    })
}

/// Back on the time returns to the date, back on the date leaves; the RTC
/// is never touched.
fn test_date_time_back() -> Result<()> {
    with_draw_restored(|| {
        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(NOW);
        let mut screen = ScreenDateTime::new();

        confirm_editor(&mut screen, &mut lcd, &rtc)?;
        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        let nav = frame(&mut screen, &mut lcd, &rtc, ButtonReleased)?;
        test_assert!(matches!(nav, Nav::Stay));
        test_assert!(screen.fsm_state == FSMState::Date, "back on the time did not return to the date");

        let mut screen = ScreenDateTime::new();
        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        let nav = frame(&mut screen, &mut lcd, &rtc, ButtonReleased)?;
        test_assert!(matches!(nav, Nav::Pop(false)), "back on the date did not leave the screen");
        test_assert_eq!(rtc.lock()?.get_timestamp()?, NOW, "RTC changed without confirm");
        Ok(())
    })
}

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_date_time_saved,
        test_date_time_back,
    );
}

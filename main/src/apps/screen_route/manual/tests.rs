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

use core::time::Duration;

use osal_rs::os::types::EventBits;
use osal_rs::utils::Result;

use super::{FSMState, ScreenManual};
use crate::apps::signals::display::DisplayFlag::{self, ButtonReleased, EncoderButtonReleased, EncoderRotatedClockwise};
use crate::apps::signals::status::StatusSignal;
use crate::apps::sprinkler::DISBURSEMENT_MASK;
use crate::apps::sprinkler::commons::Status;
use crate::apps::sprinkler::tests::{relay_flag, wait_until, with_shared_restored};
use crate::apps::sprinkler::zone::{ZoneController, ZoneRelay};
use crate::traits::signal::Signal;
use crate::apps::test_helpers::{MockLcd, frame, mock_rtc, with_draw_restored};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::screen::{Nav, Screen};

const TAG: &str = "ManualTests";

/// Zone 2 (Relay1) for 3 minutes: the screen closes and the zone is watered.
/// The disbursement is stopped by with_shared_restored.
fn test_manual_flow() -> Result<()> {
    with_shared_restored(|| with_draw_restored(|| {
        for zone in ZoneController::shared().iter_mut() {
            zone.status = Status::UNACTIVE;
        }
        ZoneController::shared()[1].status = Status::ACTIVE;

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

        let flag: EventBits = relay_flag(ZoneRelay::Relay1);
        test_assert!(wait_until(Duration::from_millis(1_500), || StatusSignal::get() & flag != 0),
            "manual zone never started");
        test_assert!(StatusSignal::get() & DISBURSEMENT_MASK == flag, "another zone started");
        Ok(())
    }))
}

/// An inactive zone is refused, as the schedules skip it: nothing is watered.
fn test_manual_inactive_zone() -> Result<()> {
    with_shared_restored(|| with_draw_restored(|| {
        for zone in ZoneController::shared().iter_mut() {
            zone.status = Status::UNACTIVE;
        }

        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(0);
        let mut screen = ScreenManual::new();

        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        frame(&mut screen, &mut lcd, &rtc, EncoderButtonReleased)?;
        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        frame(&mut screen, &mut lcd, &rtc, EncoderRotatedClockwise)?;
        test_assert!(frame(&mut screen, &mut lcd, &rtc, EncoderButtonReleased).is_err(),
            "inactive zone accepted");

        test_assert!(!wait_until(Duration::from_millis(500), || StatusSignal::get() & DISBURSEMENT_MASK != 0),
            "inactive zone watered");
        Ok(())
    }))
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
        test_manual_inactive_zone,
        test_manual_back,
    );
}

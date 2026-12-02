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

//! Schedule detail screen tests: every field of a schedule edited on the
//! display, down to the saved schedule.

use osal_rs::utils::{Bytes, Error, Result};

use super::{FSMState, ScreenScheduleDetail};
use crate::apps::signals::display::DisplayFlag::{self, ButtonReleased, EncoderButtonReleased, EncoderRotatedClockwise};
use crate::apps::sprinkler::commons::Status;
use crate::apps::sprinkler::schedule::{Day, Month, Schedule, ScheduleController, ScheduleZone};
use crate::apps::sprinkler::zone::ZoneRelay::{Relay0, Relay1, Relay2, Relay3};
use crate::apps::test_helpers::{MockLcd, cancel_input, confirm_input, frame, mock_rtc, with_draw_restored};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::lcd_display::LCDDisplayFn;
use crate::traits::rtc::RTC;
use crate::traits::screen::{Nav, ScreenRoute};

use alloc::sync::Arc;
use osal_rs::os::Mutex;

const TAG: &str = "ScheduleDetailTests";

const IDX: usize = 1;

const DAYS: [Day; 7] = [Day::Monday, Day::Tuesday, Day::Wednesday, Day::Thursday, Day::Friday, Day::Saturday, Day::Sunday];

const MONTHS: [Month; 12] = [
    Month::January, Month::February, Month::March, Month::April, Month::May, Month::June,
    Month::July, Month::August, Month::September, Month::October, Month::November, Month::December,
];

/// Runs `test`, then puts the shared schedules back, saved.
fn with_schedules_restored(test: impl FnOnce() -> Result<()>) -> Result<()> {
    let backup = *ScheduleController::shared();
    let ret = test();
    *ScheduleController::shared() = backup;
    ScheduleController::shared().save()?;
    ret
}

/// Schedule `IDX` before the edit: 06:30 on Monday and Wednesday, every
/// month, no zone, not active.
fn start_schedule() -> Schedule {
    Schedule {
        minute: 31,
        hour: 7,
        days: Day::Monday as u8 | Day::Wednesday as u8,
        months: Schedule::NOT_SET as u16,
        description: Bytes::from("garden"),
        zones: [ScheduleZone::new(Relay0), ScheduleZone::new(Relay1), ScheduleZone::new(Relay2), ScheduleZone::new(Relay3)],
        status: Status::UNACTIVE,
    }
}

/// Answers the check of the current step: `toggle` flips it first.
fn answer_check<S: ScreenRoute>(screen: &mut S, lcd: &mut MockLcd, rtc: &Arc<Mutex<dyn RTC + 'static>>, toggle: bool) -> Result<Nav> {
    frame(screen, lcd, rtc, DisplayFlag::None)?;
    if toggle {
        frame(screen, lcd, rtc, EncoderRotatedClockwise)?;
    }
    frame(screen, lcd, rtc, EncoderButtonReleased)
}

/// Rotates the widget of the current step `steps` times, then confirms.
fn answer_rotated<S: ScreenRoute>(screen: &mut S, lcd: &mut MockLcd, rtc: &Arc<Mutex<dyn RTC + 'static>>, steps: usize) -> Result<Nav> {
    frame(screen, lcd, rtc, DisplayFlag::None)?;
    for _ in 0..steps {
        frame(screen, lcd, rtc, EncoderRotatedClockwise)?;
    }
    frame(screen, lcd, rtc, EncoderButtonReleased)
}

fn test_new_out_of_range() -> Result<()> {
    for index in [ScheduleController::SIZE, usize::MAX] {
        test_assert!(matches!(ScreenScheduleDetail::new(index), Err(Error::OutOfIndex)), "schedule {index} accepted");
    }
    Ok(())
}

/// The whole edit: minute +1, Monday off and Sunday on, January only,
/// zone 1 for 5 minutes, active.
fn test_schedule_edit_saved() -> Result<()> {
    with_schedules_restored(|| with_draw_restored(|| {
        ScheduleController::shared()[IDX] = start_schedule();
        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(0);
        let mut screen = ScreenScheduleDetail::new(IDX)?;

        confirm_input(&mut screen, &mut lcd, &rtc)?;
        test_assert!(matches!(screen.fsm_state, FSMState::Minute), "description confirmed, minute not asked");
        answer_rotated(&mut screen, &mut lcd, &rtc, 1)?;
        test_assert!(matches!(screen.fsm_state, FSMState::Hour), "minute confirmed, hour not asked");
        answer_rotated(&mut screen, &mut lcd, &rtc, 0)?;
        test_assert!(matches!(screen.fsm_state, FSMState::DaysLabel), "hour confirmed, days not announced");
        answer_rotated(&mut screen, &mut lcd, &rtc, 0)?;

        for day in DAYS {
            test_assert!(matches!(screen.fsm_state, FSMState::Days), "{day:?} not asked");
            test_assert_eq!(screen.fsm_day, day);
            answer_check(&mut screen, &mut lcd, &rtc, matches!(day, Day::Monday | Day::Sunday))?;
        }
        test_assert!(matches!(screen.fsm_state, FSMState::MonthLabel), "days confirmed, months not announced");
        answer_rotated(&mut screen, &mut lcd, &rtc, 0)?;

        for month in MONTHS {
            test_assert!(matches!(screen.fsm_state, FSMState::Month), "{month:?} not asked");
            test_assert_eq!(screen.fsm_month, month);
            answer_check(&mut screen, &mut lcd, &rtc, month == Month::January)?;
        }
        test_assert!(matches!(screen.fsm_state, FSMState::ZoneLabel), "months confirmed, zones not announced");
        answer_rotated(&mut screen, &mut lcd, &rtc, 0)?;

        for zone in [Relay0, Relay1, Relay2, Relay3] {
            test_assert!(matches!(screen.fsm_state, FSMState::Zone), "{zone:?} not asked");
            test_assert!(screen.fsm_zone == zone, "zone {zone:?} out of order");
            answer_rotated(&mut screen, &mut lcd, &rtc, if zone == Relay0 { 5 } else { 0 })?;
        }
        test_assert!(matches!(screen.fsm_state, FSMState::Status), "zones confirmed, status not asked");

        // Starts on "Unactive", the saved status: one step on is "Active"
        let nav = answer_rotated(&mut screen, &mut lcd, &rtc, 1)?;
        test_assert!(matches!(nav, Nav::Pop(true)), "status confirmed, screen not closed");

        let saved = ScheduleController::shared()[IDX];
        test_assert_eq!(saved.description.as_str(), "garden");
        test_assert_eq!(saved.minute, 32, "minute 30 + 1, stored + 1");
        test_assert_eq!(saved.hour, 7, "hour 6, stored + 1");
        test_assert_eq!(saved.days, Day::Wednesday as u8 | Day::Sunday as u8);
        test_assert_eq!(saved.months, Month::January as u16);
        test_assert_eq!(saved.zones, [
            ScheduleZone { relay: Relay0, minutes: 5 },
            ScheduleZone::new(Relay1), ScheduleZone::new(Relay2), ScheduleZone::new(Relay3),
        ]);
        test_assert!(saved.status == Status::ACTIVE, "status not saved");
        Ok(())
    }))
}

/// Back on the first field leaves without saving; back on the status
/// returns to the zones.
fn test_schedule_back() -> Result<()> {
    with_schedules_restored(|| with_draw_restored(|| {
        ScheduleController::shared()[IDX] = start_schedule();
        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(0);

        let mut screen = ScreenScheduleDetail::new(IDX)?;
        let nav = cancel_input(&mut screen, &mut lcd, &rtc)?;
        test_assert!(matches!(nav, Nav::Pop(false)), "back on the description did not leave the screen");
        test_assert!(ScheduleController::shared()[IDX] == start_schedule(), "schedule changed without confirm");

        let mut screen = ScreenScheduleDetail::new(IDX)?;
        screen.fsm_state = FSMState::Status;
        lcd.clear();
        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        let nav = frame(&mut screen, &mut lcd, &rtc, ButtonReleased)?;
        test_assert!(matches!(nav, Nav::Stay));
        test_assert!(matches!(screen.fsm_state, FSMState::Zone), "back on the status did not return to the zones");
        test_assert!(ScheduleController::shared()[IDX] == start_schedule(), "schedule changed without confirm");
        Ok(())
    }))
}

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_new_out_of_range,
        test_schedule_edit_saved,
        test_schedule_back,
    );
}

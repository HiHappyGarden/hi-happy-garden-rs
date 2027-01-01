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


//! Sprinkler tests: the scheduling rule (`Schedule::executable`) and the
//! `Sprinkler::check` tick of the main FSM. The zone and schedule AT
//! handlers live in `zone::tests` and `schedule::tests`.
//!
//! `check` works on the shared schedules: they are restored at the end of
//! each test, and the disbursement thread is reset with a forced stop.
//!
//! The disbursement thread is already running (started by
//! `test_helpers::setup`): it is driven through `QUEUE_ZONES` and observed
//! through the `Disbursement*` status flags, since outputs cannot be read
//! back from the GPIO driver.

use core::time::Duration;

use alloc::format;
use at_parser_rs::Args;
use at_parser_rs::context::AtContext;
use osal_rs::os::types::EventBits;
use osal_rs::os::{BytesHasLen, QueueStreamed, QueueStreamedFn, System, ToTick};
use osal_rs::utils::Result;

use super::commons::Status;
use super::schedule::{Schedule, ScheduleController, ScheduleZone};
use super::zone::{Zone, ZoneController, ZoneRelay};
use super::{QUEUE_ZONES, Sprinkler, SprinklerController, SprinklerTriggerData, DISBURSEMENT_MASK};
use crate::apps::DISPLAY_INPUT_MAX_SIZE;
use crate::apps::parser::Parser;
use crate::apps::test_helpers::{at_body, at_error, logged};
use crate::apps::signals::status::{StatusFlag, StatusSignal};
use crate::drivers::date_time::DateTime;
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::signal::Signal;

const TAG: &str = "SprinklerTests";

/// Longest forced stop: up to one `SLEEP_PERIOD` before the thread sees the
/// request, then about 300 ms per relay (feedback debounce, K5 debounce and
/// current window of `Relays`), with margin. Shorter, a test would post its
/// zones while the thread is still dropping the queued ones.
const FORCED_STOP_TIMEOUT: Duration = Duration::from_millis(5_000);

/// A valid local time, with the weekday computed from the date.
fn at(year: i32, month: u8, mday: u8, hour: u8, minute: u8) -> Result<DateTime> {
    DateTime::from_timestamp(DateTime::new(year, month, 0, mday, hour, minute, 0)?.to_timestamp())
}

fn disbursement_in_progress() -> bool {
    StatusSignal::get() & DISBURSEMENT_MASK != 0
}

/// Resets the disbursement thread through a forced stop: closes the relays
/// and drops the running and queued zones left by a test.
fn clear_disbursement() {
    StatusSignal::set(StatusFlag::DisbursementForcedStop as EventBits);
    let stop = StatusFlag::DisbursementForcedStop as EventBits;
    if !wait_until(FORCED_STOP_TIMEOUT, || StatusSignal::get() & stop == 0) {
        // thread not answering: at least leave the flags clean
        StatusSignal::clear(stop | DISBURSEMENT_MASK);
    }
}

fn post(relay: ZoneRelay, duration: u16) -> Result<()> {
    let mut zone = Zone::new(relay);
    zone.status = Status::ACTIVE;
    QUEUE_ZONES.get().ok_or(osal_rs::utils::Error::Unhandled("queue not initialized"))?
        .post(&SprinklerTriggerData {
            zone,
            start: at(2024, 6, 17, 12, 0)?,
            duration,
            weight: 0,
            status: Status::ACTIVE,
        }, Duration::from_millis(100).to_ticks())
}

fn statuses() -> [Status; ScheduleController::SIZE] {
    let mut statuses = [Status::UNACTIVE; ScheduleController::SIZE];
    for (schedule, status) in ScheduleController::shared().into_iter().zip(statuses.iter_mut()) {
        *status = schedule.status;
    }
    statuses
}

fn active() -> Schedule {
    let mut schedule = Schedule::new();
    schedule.status = Status::ACTIVE;
    schedule.zones[0] = ScheduleZone { relay: ZoneRelay::Relay0, minutes: 10 };
    schedule
}

/// Polls `cond` every 50 ms for at most `timeout`.
pub(in crate::apps) fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    const STEP: Duration = Duration::from_millis(50);
    let mut waited = Duration::ZERO;
    while !cond() {
        if waited >= timeout {
            return false;
        }
        System::delay_with_to_tick(STEP);
        waited += STEP;
    }
    true
}

pub(in crate::apps) fn relay_flag(relay: ZoneRelay) -> EventBits {
    (match relay {
        ZoneRelay::Relay0 => StatusFlag::DisbursementZoneRelay0,
        ZoneRelay::Relay1 => StatusFlag::DisbursementZoneRelay1,
        ZoneRelay::Relay2 => StatusFlag::DisbursementZoneRelay2,
        ZoneRelay::Relay3 => StatusFlag::DisbursementZoneRelay3,
    }) as EventBits
}

/// Runs `test` on the shared schedules and zones, then restores them and
/// clears the disbursement flags.
pub(in crate::apps) fn with_shared_restored(test: impl FnOnce() -> Result<()>) -> Result<()> {
    let schedules = *ScheduleController::shared();
    let zones = *ZoneController::shared();
    clear_disbursement();
    let ret = test();
    *ScheduleController::shared() = schedules;
    *ZoneController::shared() = zones;
    clear_disbursement();
    ret
}

fn test_status_conversion() -> Result<()> {
    for status in [Status::UNACTIVE, Status::ACTIVE, Status::RUN] {
        test_assert_eq!(Status::from(u8::from(status)), status);
    }
    test_assert_eq!(Status::from(3), Status::UNACTIVE);
    test_assert_eq!(Status::from(255), Status::UNACTIVE);
    Ok(())
}

fn test_status_from_str() -> Result<()> {
    // The display shows `as_str`, the zone detail screen parses it back
    for status in [Status::UNACTIVE, Status::ACTIVE, Status::RUN] {
        test_assert_eq!(Status::from(status.as_str()), status);
    }
    for text in ["", "active", "ACTIVE", "Active ", "Running"] {
        test_assert_eq!(Status::from(text), Status::UNACTIVE, "{text:?}");
    }
    Ok(())
}

fn test_every_minute() -> Result<()> {
    // All fields NOT_SET: runs at any time
    let schedule = active();
    test_assert!(schedule.executable(&at(2024, 6, 17, 0, 0)?));
    test_assert!(schedule.executable(&at(2024, 12, 31, 23, 59)?));
    Ok(())
}

fn test_time_of_day() -> Result<()> {
    // Stored 1-based: hour 9 / minute 31 mean 08:30
    let mut schedule = active();
    schedule.hour = 9;
    schedule.minute = 31;
    test_assert!(schedule.executable(&at(2024, 6, 17, 8, 30)?));
    test_assert!(!schedule.executable(&at(2024, 6, 17, 8, 31)?));
    test_assert!(!schedule.executable(&at(2024, 6, 17, 9, 30)?));

    schedule.hour = 1;
    schedule.minute = 1;
    test_assert!(schedule.executable(&at(2024, 6, 17, 0, 0)?), "midnight not matched");

    schedule.hour = 24;
    schedule.minute = 60;
    test_assert!(schedule.executable(&at(2024, 6, 17, 23, 59)?));

    // Hour only: every minute of that hour
    schedule.minute = Schedule::NOT_SET;
    schedule.hour = 7;
    test_assert!(schedule.executable(&at(2024, 6, 17, 6, 0)?));
    test_assert!(schedule.executable(&at(2024, 6, 17, 6, 59)?));
    test_assert!(!schedule.executable(&at(2024, 6, 17, 7, 0)?));
    Ok(())
}

fn test_days_of_week() -> Result<()> {
    let mut schedule = active();
    schedule.days = 0x02 | 0x08; // Monday | Wednesday
    test_assert!(schedule.executable(&at(2024, 6, 17, 10, 0)?), "Monday not matched");
    test_assert!(!schedule.executable(&at(2024, 6, 18, 10, 0)?), "Tuesday matched");
    test_assert!(schedule.executable(&at(2024, 6, 19, 10, 0)?), "Wednesday not matched");

    schedule.days = 0x01; // Sunday
    test_assert!(schedule.executable(&at(2024, 6, 16, 10, 0)?), "Sunday not matched");
    schedule.days = 0x40; // Saturday
    test_assert!(schedule.executable(&at(2024, 6, 15, 10, 0)?), "Saturday not matched");
    Ok(())
}

fn test_months() -> Result<()> {
    let mut schedule = active();
    schedule.months = 0x0001; // January
    test_assert!(schedule.executable(&at(2024, 1, 15, 10, 0)?), "January schedule skipped in January");
    test_assert!(!schedule.executable(&at(2024, 2, 15, 10, 0)?), "January schedule ran in February");

    schedule.months = 0x0800; // December
    test_assert!(schedule.executable(&at(2024, 12, 1, 10, 0)?), "December schedule skipped in December");

    schedule.months = 0x0020 | 0x0040 | 0x0080; // June..August
    test_assert!(schedule.executable(&at(2024, 7, 1, 10, 0)?), "summer schedule skipped in July");
    test_assert!(!schedule.executable(&at(2024, 9, 1, 10, 0)?), "summer schedule ran in September");
    Ok(())
}

fn test_running_not_executable() -> Result<()> {
    let mut schedule = active();
    schedule.status = Status::RUN;
    test_assert!(!schedule.executable(&at(2024, 6, 17, 10, 0)?));
    Ok(())
}

fn test_inactive_not_executable() -> Result<()> {
    // A disabled (or never configured) schedule must never water
    let mut schedule = active();
    schedule.status = Status::UNACTIVE;
    test_assert!(!schedule.executable(&at(2024, 6, 17, 10, 0)?), "UNACTIVE schedule is executable");
    test_assert!(!Schedule::new().executable(&at(2024, 6, 17, 10, 0)?), "factory schedule is executable");
    Ok(())
}

fn test_check_starts_matching_schedule() -> Result<()> {
    with_shared_restored(|| {
        // Zone 0 ACTIVE so that the thread really waters (1 minute)
        ZoneController::shared()[0].status = Status::ACTIVE;
        for (idx, schedule) in ScheduleController::shared().into_iter().enumerate() {
            *schedule = active();
            schedule.zones[0].minutes = 1;
            // Only index 2 matches 12:00, index 3 would match too but comes later
            schedule.hour = match idx { 2 | 3 => 13, _ => 1 };
        }

        let mut sprinkler = Sprinkler::new();
        sprinkler.check(at(2024, 6, 17, 12, 0)?);
        test_assert_eq!(statuses(), [Status::ACTIVE, Status::ACTIVE, Status::RUN, Status::ACTIVE]);

        // The flag is raised by the thread, asynchronously
        test_assert!(wait_until(Duration::from_millis(1_500), disbursement_in_progress),
            "disbursement never started");

        // One disbursement at a time: nothing else starts meanwhile
        sprinkler.check(at(2024, 6, 17, 12, 0)?);
        test_assert_eq!(statuses(), [Status::ACTIVE, Status::ACTIVE, Status::RUN, Status::ACTIVE]);
        Ok(())
    })
}

fn test_check_idle() -> Result<()> {
    let backup = *ScheduleController::shared();
    clear_disbursement();

    let ret = (|| {
        for schedule in ScheduleController::shared().into_iter() {
            *schedule = active();
            schedule.hour = 1;
        }
        Sprinkler::new().check(at(2024, 6, 17, 12, 0)?);
        test_assert!(!disbursement_in_progress());
        test_assert!(ScheduleController::shared().into_iter().all(|s| s.status == Status::ACTIVE));
        Ok(())
    })();

    *ScheduleController::shared() = backup;
    clear_disbursement();
    ret
}

fn test_trigger_data_default() -> Result<()> {
    let data = SprinklerTriggerData::default();
    test_assert_eq!(data.zone, Zone::new(ZoneRelay::Relay0));
    test_assert_eq!(data.duration, 0);
    test_assert_eq!(data.weight, 0);
    test_assert_eq!(data.status, Status::UNACTIVE);
    Ok(())
}

fn test_trigger_data_queue_roundtrip() -> Result<()> {
    // A worst-case item (full description) must fit the queue message
    // size and come back unchanged
    let description = "x".repeat(DISPLAY_INPUT_MAX_SIZE + 4);
    let mut zone = Zone::new_with_description(&description, ZoneRelay::Relay2);
    zone.weight = 7;
    zone.status = Status::ACTIVE;
    let sent = SprinklerTriggerData {
        zone,
        start: at(2024, 6, 17, 8, 30)?,
        duration: 45 * 60,
        weight: 7,
        status: Status::RUN,
    };
    // Exact match: catches a field added without updating SERIALIZED_SIZE
    let mut wire = alloc::vec::Vec::new();
    test_assert_eq!(osal_rs_serde::to_dyn_bytes(&sent, &mut wire)
        .map_err(|_| osal_rs::utils::Error::Unhandled("serialization failed"))?, SprinklerTriggerData::SERIALIZED_SIZE);
    test_assert_eq!(sent.len(), SprinklerTriggerData::SERIALIZED_SIZE);

    let queue = QueueStreamed::<SprinklerTriggerData>::new(2, SprinklerTriggerData::SERIALIZED_SIZE as osal_rs::os::types::UBaseType)?;
    queue.post(&sent, Duration::from_millis(100).to_ticks())?;
    let mut received = SprinklerTriggerData::default();
    queue.fetch(&mut received, Duration::from_millis(100).to_ticks())?;

    test_assert_eq!(received.zone, sent.zone);
    test_assert!(received.start == sent.start, "start changed on the wire");
    test_assert_eq!(received.duration, sent.duration);
    test_assert_eq!(received.weight, sent.weight);
    test_assert_eq!(received.status, sent.status);
    Ok(())
}

fn test_schedule_zones_iteration() -> Result<()> {
    // `handle_schedule_not_running` walks `&Schedule`: it must
    // yield each zone once, in order, and then stop
    let mut schedule = Schedule::new();
    for (idx, zone) in schedule.zones.iter_mut().enumerate() {
        zone.minutes = idx as u8 + 1;
    }
    let expected = schedule.zones;
    let mut yielded = [ScheduleZone::new(ZoneRelay::Relay0); ZoneController::SIZE + 1];
    let mut count = 0;
    for (slot, zone) in yielded.iter_mut().zip((&schedule).into_iter().take(ZoneController::SIZE + 1)) {
        *slot = zone;
        count += 1;
    }
    test_assert_eq!(count, ZoneController::SIZE, "iterator does not stop after the last zone");
    test_assert_eq!(&yielded[..ZoneController::SIZE], &expected[..]);
    Ok(())
}

fn test_handle_marks_running() -> Result<()> {
    with_shared_restored(|| {
        // Zones left UNACTIVE: nothing to water, the schedule still runs
        for zone in ZoneController::shared().iter_mut() {
            zone.status = Status::UNACTIVE;
        }
        let mut schedule = active();
        test_assert!(Sprinkler::handle_schedule_not_running(&mut schedule, at(2024, 6, 17, 12, 0)?));
        test_assert_eq!(schedule.status, Status::RUN);
        Ok(())
    })
}

fn test_handle_relay_mismatch() -> Result<()> {
    with_shared_restored(|| {
        // Schedule zones out of the zone controller order: refused untouched
        let mut schedule = active();
        schedule.zones.swap(0, 1);
        test_assert!(!Sprinkler::handle_schedule_not_running(&mut schedule, at(2024, 6, 17, 12, 0)?));
        test_assert_eq!(schedule.status, Status::ACTIVE);
        Ok(())
    })
}

fn test_disbursement_cycle() -> Result<()> {
    // Thread side: an ACTIVE item opens its relay, counts down its
    // duration (seconds) and then closes it again
    with_shared_restored(|| {
        let flag = relay_flag(ZoneRelay::Relay3);
        let mut zone = Zone::new(ZoneRelay::Relay3);
        zone.status = Status::ACTIVE;
        let data = SprinklerTriggerData {
            zone,
            start: at(2024, 6, 17, 12, 0)?,
            duration: 2,
            weight: 0,
            status: Status::ACTIVE,
        };
        QUEUE_ZONES.get().ok_or(osal_rs::utils::Error::Unhandled("queue not initialized"))?
            .post(&data, Duration::from_millis(100).to_ticks())?;

        test_assert!(wait_until(Duration::from_millis(1_500), || StatusSignal::get() & flag != 0),
            "relay 3 disbursement never started");
        test_assert!(StatusSignal::get() & DISBURSEMENT_MASK == flag, "other relays started");
        test_assert!(wait_until(Duration::from_millis(6_000), || StatusSignal::get() & flag == 0),
            "relay 3 disbursement never stopped");
        Ok(())
    })
}

fn test_zones_in_sequence() -> Result<()> {
    // Thread side: queued zones are watered one at a time, in queue order,
    // with no gap in DISBURSEMENT_MASK between them
    with_shared_restored(|| {
        post(ZoneRelay::Relay1, 2)?;
        post(ZoneRelay::Relay2, 2)?;

        let first = relay_flag(ZoneRelay::Relay1);
        let second = relay_flag(ZoneRelay::Relay2);
        test_assert!(wait_until(Duration::from_millis(1_500), || StatusSignal::get() & first != 0),
            "first zone never started");
        test_assert!(StatusSignal::get() & DISBURSEMENT_MASK == first, "zones started together");

        // poll the handover: the mask must never be empty or hold both relays
        let mut gap = false;
        let mut overlap = false;
        test_assert!(wait_until(Duration::from_millis(5_000), || {
            let mask = StatusSignal::get() & DISBURSEMENT_MASK;
            gap |= mask == 0;
            overlap |= mask == first | second;
            mask == second
        }), "second zone never started");
        test_assert!(!gap, "DISBURSEMENT_MASK dropped to zero between zones");
        test_assert!(!overlap, "both zones open together");

        test_assert!(wait_until(Duration::from_millis(5_000), || !disbursement_in_progress()),
            "second zone never stopped");
        Ok(())
    })
}

fn test_forced_stop() -> Result<()> {
    // Thread side: DisbursementForcedStop closes the running relay, drops
    // the zones waiting behind it and is acknowledged by clearing the flag
    with_shared_restored(|| {
        post(ZoneRelay::Relay0, 60)?;
        post(ZoneRelay::Relay2, 2)?;

        let flag = relay_flag(ZoneRelay::Relay0);
        test_assert!(wait_until(Duration::from_millis(1_500), || StatusSignal::get() & flag != 0),
            "disbursement never started");

        StatusSignal::set(StatusFlag::DisbursementForcedStop as EventBits);

        let stop = StatusFlag::DisbursementForcedStop as EventBits;
        test_assert!(wait_until(FORCED_STOP_TIMEOUT, || StatusSignal::get() & stop == 0),
            "forced stop never acknowledged");
        test_assert!(!disbursement_in_progress(), "relays still open after forced stop");

        // the pending Relay2 zone must not start
        System::delay_with_to_tick(Duration::from_millis(2_500));
        test_assert!(!disbursement_in_progress(), "a zone restarted after forced stop");
        Ok(())
    })
}

fn test_check_rearms_schedule() -> Result<()> {
    // A RUN schedule goes back to ACTIVE only when nothing is watering and
    // its time window is over, so it can run again next time
    with_shared_restored(|| {
        for schedule in ScheduleController::shared().into_iter() {
            *schedule = Schedule::new();
        }
        let schedule = ScheduleController::shared().into_iter().next()
            .ok_or(osal_rs::utils::Error::Unhandled("no schedules"))?;
        *schedule = active();
        schedule.hour = 13; // 12:xx
        schedule.status = Status::RUN;

        let mut sprinkler = Sprinkler::new();

        // still inside the window: no re-arm, no second run
        sprinkler.check(at(2024, 6, 17, 12, 30)?);
        test_assert_eq!(statuses()[0], Status::RUN);

        // window over but a zone is watering: no re-arm
        StatusSignal::set(relay_flag(ZoneRelay::Relay0));
        sprinkler.check(at(2024, 6, 17, 13, 0)?);
        StatusSignal::clear(DISBURSEMENT_MASK);
        test_assert_eq!(statuses()[0], Status::RUN);

        // window over and idle: re-armed
        sprinkler.check(at(2024, 6, 17, 13, 0)?);
        test_assert_eq!(statuses()[0], Status::ACTIVE);
        test_assert!(!disbursement_in_progress(), "re-arm started a disbursement");
        Ok(())
    })
}

fn test_check_waters_active_zone() -> Result<()> {
    // End to end: a matching schedule on an ACTIVE zone reaches the thread,
    // which opens that zone's relay. The item stays queued in the thread for
    // its whole minute until the final forced stop of with_shared_restored.
    with_shared_restored(|| {
        for zone in ZoneController::shared().iter_mut() {
            zone.status = Status::UNACTIVE;
        }
        ZoneController::shared()[1].status = Status::ACTIVE;
        for schedule in ScheduleController::shared().into_iter() {
            *schedule = Schedule::new();
        }
        let schedule = ScheduleController::shared().into_iter().next()
            .ok_or(osal_rs::utils::Error::Unhandled("no schedules"))?;
        schedule.status = Status::ACTIVE;
        schedule.zones[0].minutes = 1; // zone 0 is UNACTIVE: skipped
        schedule.zones[1].minutes = 1;

        Sprinkler::new().check(at(2024, 6, 17, 12, 0)?);

        let flag = relay_flag(ZoneRelay::Relay1);
        test_assert!(wait_until(Duration::from_millis(1_500), || StatusSignal::get() & flag != 0),
            "scheduled zone never started");
        test_assert!(StatusSignal::get() & DISBURSEMENT_MASK == flag, "an unactive zone started");
        Ok(())
    })
}

const RELAYS: [ZoneRelay; 4] = [ZoneRelay::Relay0, ZoneRelay::Relay1, ZoneRelay::Relay2, ZoneRelay::Relay3];

fn spk_set(raw: &str) -> Result<alloc::string::String> {
    at_body(SprinklerController::shared().set(SprinklerController::AT_RESP, Args { raw }))
}

fn spk_set_error(raw: &str) -> Result<alloc::string::String> {
    at_error(SprinklerController::shared().set(SprinklerController::AT_RESP, Args { raw }))
}

fn spk_query() -> Result<alloc::string::String> {
    at_body(SprinklerController::shared().query(SprinklerController::AT_RESP))
}

/// Only zone `idx` ACTIVE, the others UNACTIVE.
fn only_zone_active(idx: usize) {
    for zone in ZoneController::shared().iter_mut() {
        zone.status = Status::UNACTIVE;
    }
    ZoneController::shared()[idx].status = Status::ACTIVE;
}

fn test_spk_test_form() -> Result<()> {
    let body = at_body(SprinklerController::shared().test(SprinklerController::AT_RESP))?;
    test_assert!(body.contains("st") && body.contains("sp"), "test form {body:?}");
    Ok(())
}

fn test_spk_exec_not_supported() -> Result<()> {
    test_assert_eq!(at_error(SprinklerController::shared().exec(SprinklerController::AT_RESP))?, "NotSupported");
    Ok(())
}

fn test_spk_set_requires_login() -> Result<()> {
    with_shared_restored(|| {
        test_assert_eq!(spk_set_error("st,0,1")?, Parser::NOT_LOGGED_RESPONSE);
        test_assert_eq!(spk_set_error("sp")?, Parser::NOT_LOGGED_RESPONSE);
        test_assert!(!wait_until(Duration::from_millis(500), disbursement_in_progress),
            "a zone started without login");
        Ok(())
    })
}

fn test_spk_set_invalid() -> Result<()> {
    with_shared_restored(|| logged(|| {
        for zone in ZoneController::shared().iter_mut() {
            zone.status = Status::ACTIVE;
        }
        let out_of_range = format!("st,{},1", ZoneController::SIZE);
        for raw in ["", "xx", "st", "st,0", "st,a,1", "st,0,a", "st,-1,1", "st,0,-1", "st,0,256", "st,256,1", out_of_range.as_str()] {
            test_assert_eq!(spk_set_error(raw)?, "InvalidArgs", "{raw:?} accepted");
        }
        test_assert!(!wait_until(Duration::from_millis(500), disbursement_in_progress),
            "an invalid command started a zone");
        Ok(())
    }))
}

fn test_spk_start_inactive_zone() -> Result<()> {
    // As the manual screen: an inactive zone is refused, nothing is watered
    with_shared_restored(|| logged(|| {
        for zone in ZoneController::shared().iter_mut() {
            zone.status = Status::UNACTIVE;
        }
        test_assert_eq!(spk_set_error("st,1,1")?, "InvalidArgs");
        test_assert!(!wait_until(Duration::from_millis(500), disbursement_in_progress),
            "inactive zone watered");
        Ok(())
    }))
}

fn test_spk_start_zero_minutes() -> Result<()> {
    // Zero minutes is accepted and does nothing
    with_shared_restored(|| logged(|| {
        only_zone_active(1);
        test_assert!(spk_set("st,1,0")?.is_empty());
        test_assert!(!wait_until(Duration::from_millis(500), disbursement_in_progress),
            "zero minutes started a zone");
        Ok(())
    }))
}

fn test_spk_start_query_stop() -> Result<()> {
    // AT+SPK=st opens the zone, AT+SPK? reports it, AT+SPK=sp closes it
    with_shared_restored(|| logged(|| {
        only_zone_active(1);

        test_assert_eq!(spk_query()?, "-1\r\n", "idle query");
        test_assert!(spk_set("st,1,1")?.is_empty());

        let flag = relay_flag(ZoneRelay::Relay1);
        test_assert!(wait_until(Duration::from_millis(1_500), || StatusSignal::get() & flag != 0),
            "AT+SPK zone never started");
        // let Relays finish switching (see test_spk_start_after_stop)
        System::delay_with_to_tick(Duration::from_millis(1_500));
        test_assert!(StatusSignal::get() & DISBURSEMENT_MASK == flag, "zone not kept open or another zone started");
        test_assert_eq!(spk_query()?, "1\r\n");

        test_assert!(spk_set("sp")?.is_empty());
        test_assert!(StatusSignal::get() & StatusFlag::DisbursementForcedStop as EventBits == 0,
            "forced stop not acknowledged");
        test_assert!(!disbursement_in_progress(), "relays still open after AT+SPK=sp");
        test_assert_eq!(spk_query()?, "-1\r\n", "query after stop");
        Ok(())
    }))
}

fn test_spk_start_after_stop() -> Result<()> {
    // After AT+SPK=sp the stopped zone must not hold the FIFO: a new
    // start opens its zone right away
    with_shared_restored(|| logged(|| {
        for zone in ZoneController::shared().iter_mut() {
            zone.status = Status::ACTIVE;
        }
        test_assert!(spk_set("st,1,1")?.is_empty());
        let flag = relay_flag(ZoneRelay::Relay1);
        test_assert!(wait_until(Duration::from_millis(1_500), || StatusSignal::get() & flag != 0),
            "first zone never started");
        // the flag goes up before Relays has switched: let the start finish,
        // or the stop races it and the zone is simply skipped
        System::delay_with_to_tick(Duration::from_millis(1_500));
        test_assert!(StatusSignal::get() & flag != 0, "first zone not kept open");

        spk_set("sp")?;

        test_assert!(spk_set("st,2,1")?.is_empty());
        let flag = relay_flag(ZoneRelay::Relay2);
        test_assert!(wait_until(Duration::from_millis(2_500), || StatusSignal::get() & flag != 0),
            "zone started after AT+SPK=sp never opened");
        Ok(())
    }))
}

fn test_spk_query_relays() -> Result<()> {
    // One flag up: its index; none or more than one: -1. Flags are set
    // directly, the thread is idle and leaves them alone
    with_shared_restored(|| {
        for (idx, relay) in RELAYS.into_iter().enumerate() {
            StatusSignal::set(relay_flag(relay));
            let body = spk_query();
            StatusSignal::clear(DISBURSEMENT_MASK);
            test_assert_eq!(body?, format!("{idx}\r\n"), "{relay:?}");
        }

        for (a, b) in [(ZoneRelay::Relay0, ZoneRelay::Relay1), (ZoneRelay::Relay0, ZoneRelay::Relay3), (ZoneRelay::Relay2, ZoneRelay::Relay3)] {
            StatusSignal::set(relay_flag(a) | relay_flag(b));
            let body = spk_query();
            StatusSignal::clear(DISBURSEMENT_MASK);
            test_assert_eq!(body?, "-1\r\n", "{a:?} + {b:?}");
        }
        Ok(())
    })
}

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_status_conversion,
        test_status_from_str,
        test_every_minute,
        test_time_of_day,
        test_days_of_week,
        test_months,
        test_running_not_executable,
        test_inactive_not_executable,
        test_check_idle,
        test_check_starts_matching_schedule,
        test_trigger_data_default,
        test_trigger_data_queue_roundtrip,
        test_schedule_zones_iteration,
        test_handle_marks_running,
        test_handle_relay_mismatch,
        test_disbursement_cycle,
        test_zones_in_sequence,
        test_forced_stop,
        test_check_rearms_schedule,
        test_check_waters_active_zone,
        test_spk_test_form,
        test_spk_exec_not_supported,
        test_spk_set_requires_login,
        test_spk_set_invalid,
        test_spk_start_inactive_zone,
        test_spk_start_zero_minutes,
        test_spk_start_query_stop,
        test_spk_start_after_stop,
        test_spk_query_relays,
    );

    super::zone::tests::run_all_tests(stats);
    super::schedule::tests::run_all_tests(stats);
}

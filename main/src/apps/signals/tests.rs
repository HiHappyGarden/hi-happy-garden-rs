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


//! Signal tests: flag encodings and the FreeRTOS event groups behind
//! `StatusSignal` / `ErrorSignal`.
//!
//! Only bits no running task owns during the tests are toggled, and each
//! test puts them back.

use core::time::Duration;

use alloc::collections::BTreeSet;
use alloc::format;

use osal_rs::os::ToTick;
use osal_rs::os::{EventGroup, System, SystemFn};
use osal_rs::os::types::EventBits;
use osal_rs::utils::{Error, Result};

use super::display::DisplayFlag;
use super::error::{ErrorFlag, ErrorSignal};
use super::status::{StatusFlag, StatusSignal};
use crate::set_app_error;
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::relays::ZoneFault;
use crate::traits::rx_tx::Source;
use crate::traits::signal::Signal;

const TAG: &str = "SignalsTests";

fn test_status_flags() -> Result<()> {
    let mut names = BTreeSet::new();
    let mut mask: EventBits = 0;
    for flag in StatusFlag::ALL {
        let bits = EventBits::from(flag);
        test_assert_eq!(StatusFlag::from(bits), flag);
        test_assert!(mask & bits == 0, "{flag:?} overlaps another flag");
        mask |= bits;
        test_assert!(names.insert(format!("{}", flag.as_str().as_str())), "duplicated name {flag:?}");
    }
    // The top 8 bits of an event group are reserved to the kernel
    test_assert!(mask & !EventGroup::MAX_MASK == 0, "0x{mask:x} exceeds the event group");
    test_assert_eq!(StatusFlag::from(0x8000_0000), StatusFlag::None);
    test_assert_eq!(StatusFlag::from(&Source::Uart), StatusFlag::UartCmd);
    test_assert_eq!(StatusFlag::from(&Source::Mqtt), StatusFlag::MqttCmd);
    Ok(())
}

fn test_status_check_signal() -> Result<()> {
    let signal = EventBits::from(StatusFlag::Ready) | EventBits::from(StatusFlag::UserLogged);
    test_assert!(StatusFlag::Ready.check_signal(signal));
    test_assert!(StatusFlag::UserLogged.check_signal(signal));
    test_assert!(!StatusFlag::WifiReady.check_signal(signal));
    Ok(())
}

fn test_error_flags() -> Result<()> {
    let mut mask: EventBits = 0;
    for flag in ErrorFlag::ALL {
        let bits = EventBits::from(flag);
        test_assert_eq!(ErrorFlag::from(bits), flag);
        test_assert!(mask & bits == 0, "{flag:?} overlaps another flag");
        mask |= bits;
        test_assert!(!format!("{flag}").is_empty());
    }
    test_assert_eq!(ErrorFlag::from(0x8000_0000), ErrorFlag::None);
    Ok(())
}

fn test_error_flags_match_zone_faults() -> Result<()> {
    // The relay faults are reported on the error signal with their own value
    let pairs = [
        (ErrorFlag::UnhandledError, ZoneFault::UnhandledError),
        (ErrorFlag::NotZoneRelay, ZoneFault::NotZoneRelay),
        (ErrorFlag::GPIOFail, ZoneFault::GPIOFail),
        (ErrorFlag::NoSupply, ZoneFault::NoSupply),
        (ErrorFlag::NotAllZonesAreOff, ZoneFault::NotAllZonesAreOff),
        (ErrorFlag::OpenCircuit, ZoneFault::OpenCircuit),
        (ErrorFlag::Short, ZoneFault::Short),
        (ErrorFlag::NoClose, ZoneFault::NoClose),
        (ErrorFlag::RestCurrent, ZoneFault::RestCurrent),
        (ErrorFlag::ZoneWelded, ZoneFault::ZoneWelded),
        (ErrorFlag::MasterShort, ZoneFault::MasterShort),
        (ErrorFlag::Overcurrent, ZoneFault::Overcurrent),
        (ErrorFlag::MasterWelded, ZoneFault::MasterWelded),
    ];
    for (flag, fault) in pairs {
        test_assert_eq!(EventBits::from(flag), fault as EventBits);
        test_assert_eq!(ErrorFlag::from(fault as EventBits), flag);
        test_assert_eq!(ZoneFault::decode(fault as usize), Some(fault));
    }
    // 0 is no fault, and a value is never truncated to a shorter one
    test_assert_eq!(ZoneFault::decode(0), None);
    test_assert_eq!(ZoneFault::decode(0x8000_0000), None);
    Ok(())
}

fn test_display_flags() -> Result<()> {
    // The wifi quality values share bits on purpose (a 3-bit field), they
    // only have to decode back to themselves
    for flag in DisplayFlag::ALL {
        test_assert_eq!(DisplayFlag::from(EventBits::from(flag)), flag);
    }
    test_assert_eq!(DisplayFlag::from(0x8000_0000), DisplayFlag::None);
    Ok(())
}

fn test_display_flag_check_signal() -> Result<()> {
    let sleep = EventBits::from(DisplayFlag::Sleep);
    let draw = EventBits::from(DisplayFlag::Draw);
    let draw_internal = EventBits::from(DisplayFlag::DrawInternal);

    test_assert!(DisplayFlag::Sleep.check_signal(sleep));
    test_assert!(DisplayFlag::Sleep.check_signal(sleep | draw));
    test_assert!(!DisplayFlag::Sleep.check_signal(0));
    test_assert!(!DisplayFlag::Sleep.check_signal(draw | draw_internal));

    // Draw and DrawInternal are distinct bits: one never implies the other
    test_assert!(draw & draw_internal == 0);
    test_assert!(!DisplayFlag::Draw.check_signal(draw_internal));
    test_assert!(!DisplayFlag::DrawInternal.check_signal(draw));
    Ok(())
}

fn test_status_signal_set_clear() -> Result<()> {
    let bit = EventBits::from(StatusFlag::Reset);
    let before = StatusSignal::get();
    test_assert!(before & bit == 0);

    StatusSignal::set(bit);
    let set = StatusSignal::get();
    StatusSignal::clear(bit);
    let cleared = StatusSignal::get();

    test_assert_eq!(set, before | bit);
    test_assert_eq!(cleared, before);
    Ok(())
}

fn test_status_signal_wait() -> Result<()> {
    let bit = EventBits::from(StatusFlag::Reset);

    StatusSignal::set(bit);
    let start = System::get_tick_count();
    let bits = StatusSignal::wait(bit, Duration::from_millis(500).to_ticks());
    let elapsed = System::get_tick_count() - start;
    StatusSignal::clear(bit);
    test_assert!(bits & bit != 0);
    test_assert!(elapsed < Duration::from_millis(50).to_ticks(), "wait on a set bit blocked {elapsed} ticks");

    let start = System::get_tick_count();
    let bits = StatusSignal::wait(bit, Duration::from_millis(100).to_ticks());
    let elapsed = System::get_tick_count() - start;
    test_assert!(bits & bit == 0);
    test_assert!(elapsed >= Duration::from_millis(100).to_ticks(), "wait timed out after {elapsed} ticks");
    Ok(())
}

fn test_set_app_error() -> Result<()> {
    let bit = EventBits::from(ErrorFlag::DisplayHeader);
    let before = ErrorSignal::get();

    let ok: Result<()> = Ok(());
    set_app_error!(ok, ErrorFlag::DisplayHeader);
    test_assert_eq!(ErrorSignal::get(), before);

    let err: Result<()> = Err(Error::Unhandled("test error"));
    set_app_error!(err, ErrorFlag::DisplayHeader);
    let after = ErrorSignal::get();
    ErrorSignal::clear(bit);

    test_assert_eq!(after, before | bit);
    test_assert_eq!(ErrorSignal::get(), before & !bit);
    Ok(())
}

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_status_flags,
        test_status_check_signal,
        test_error_flags,
        test_error_flags_match_zone_faults,
        test_display_flags,
        test_display_flag_check_signal,
        test_status_signal_set_clear,
        test_status_signal_wait,
        test_set_app_error,
    );
}

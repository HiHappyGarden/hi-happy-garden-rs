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

//! WiFi driver tests: what runs without the radio. The FSM states that
//! drive the CYW43 are left to the board (`AppWifiTests` cover the
//! application side of each status).

use core::sync::atomic::{AtomicU32, Ordering};

use osal_rs::utils::{Bytes, Result};

use super::{AUTH, Auth, ENABLED, FSM_STATUS_CURRENT, FSM_STATUS_OLD, MAX_ERROR, PASSWORD, SSID, Wifi, WifiFsmControl, credentials_lock};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::wifi::{OnWifiChangeStatus, RSSIStatus, WifiStatus};

const TAG: &str = "WifiTests";

/// Counts the status changes, keeps the last one as `old << 8 | new`.
struct Recorder {
    calls: AtomicU32,
    last: AtomicU32,
}

impl Recorder {
    const fn new() -> Self {
        Self { calls: AtomicU32::new(0), last: AtomicU32::new(0) }
    }
}

impl OnWifiChangeStatus for Recorder {
    fn on_status_change(&self, old_status: WifiStatus, status: WifiStatus) -> Result<()> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.last.store((old_status as u32) << 8 | status as u32, Ordering::Relaxed);
        Ok(())
    }

    fn on_rssi_change(&self, _: RSSIStatus) {}
}

fn test_auth_roundtrip() -> Result<()> {
    for value in 0..=6u8 {
        test_assert_eq!(Auth::from(value) as u8, value);
        test_assert_eq!(<Auth as Into<u8>>::into(Auth::from(value)), value);
    }
    for value in [7u8, 0xFF] {
        test_assert_eq!(Auth::from(value), Auth::Open, "unknown auth {value} not open");
    }
    Ok(())
}

/// `set_config` hands the credentials to the WiFi thread.
fn test_set_config() -> Result<()> {
    let backup = {
        let _lock = credentials_lock();
        unsafe { (*&raw const SSID, *&raw const PASSWORD, AUTH) }
    };
    let enabled = ENABLED.load(Ordering::Acquire);

    Wifi::set_config(Bytes::from("home"), Bytes::from("secret"), Auth::Wpa3, !enabled);
    let stored = {
        let _lock = credentials_lock();
        unsafe { (*&raw const SSID, *&raw const PASSWORD, AUTH) }
    };
    let stored_enabled = ENABLED.load(Ordering::Acquire);

    Wifi::set_config(backup.0, backup.1, backup.2, enabled);

    test_assert_eq!(stored.0.as_str(), "home");
    test_assert_eq!(stored.1.as_str(), "secret");
    test_assert_eq!(stored.2, Auth::Wpa3);
    test_assert_eq!(stored_enabled, !enabled);
    Ok(())
}

/// Below `MAX_ERROR` an error retries the state it came from; at
/// `MAX_ERROR` it resets the radio and says so.
fn test_handle_error() -> Result<()> {
    let current = FSM_STATUS_CURRENT.load(Ordering::Acquire);
    let old = FSM_STATUS_OLD.load(Ordering::Acquire);

    let ret = (|| {
        let recorder = Recorder::new();

        FSM_STATUS_CURRENT.store(WifiStatus::Error as u8, Ordering::Release);
        FSM_STATUS_OLD.store(WifiStatus::Connecting as u8, Ordering::Release);
        let mut count = MAX_ERROR - 1;
        let ctrl = Wifi::handle_error(super::LinkStatus::Down, &mut count, &recorder);
        test_assert!(matches!(ctrl, WifiFsmControl::Next));
        test_assert_eq!(count, MAX_ERROR);
        test_assert_eq!(WifiStatus::from(FSM_STATUS_CURRENT.load(Ordering::Acquire)), WifiStatus::Connecting, "error not retried");
        test_assert_eq!(WifiStatus::from(FSM_STATUS_OLD.load(Ordering::Acquire)), WifiStatus::Error);
        test_assert_eq!(recorder.calls.load(Ordering::Relaxed), 0, "retry reported as a status change");

        FSM_STATUS_CURRENT.store(WifiStatus::Error as u8, Ordering::Release);
        let ctrl = Wifi::handle_error(super::LinkStatus::Down, &mut count, &recorder);
        test_assert!(matches!(ctrl, WifiFsmControl::Next));
        test_assert_eq!(WifiStatus::from(FSM_STATUS_CURRENT.load(Ordering::Acquire)), WifiStatus::Resetting, "no reset after {MAX_ERROR} errors");
        test_assert_eq!(recorder.calls.load(Ordering::Relaxed), 1);
        test_assert_eq!(recorder.last.load(Ordering::Relaxed), (WifiStatus::Error as u32) << 8 | WifiStatus::Resetting as u32);
        Ok(())
    })();

    FSM_STATUS_CURRENT.store(current, Ordering::Release);
    FSM_STATUS_OLD.store(old, Ordering::Release);
    ret
}

pub(in crate::drivers) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_auth_roundtrip,
        test_set_config,
        test_handle_error,
    );
}

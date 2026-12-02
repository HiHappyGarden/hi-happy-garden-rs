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

//! WiFi application tests: the status flags raised on each change of the
//! driver status. `Connected` needs the network (DHCP, NTP) and is left to
//! the board.

use core::sync::atomic::Ordering;

use osal_rs::os::types::EventBits;
use osal_rs::utils::Result;

use super::{STATUS, Wifi};
use crate::apps::signals::status::{StatusFlag, StatusSignal};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::signal::Signal;
use crate::traits::wifi::{OnWifiChangeStatus, WifiStatus::{self, *}};

const TAG: &str = "AppWifiTests";

const WIFI_READY: EventBits = StatusFlag::WifiReady as EventBits;

/// Runs `test`, then puts back the `WifiReady` flag and the stored status.
fn with_status_restored(test: impl FnOnce() -> Result<()>) -> Result<()> {
    let ready = StatusSignal::get() & WIFI_READY != 0;
    let status = STATUS.load(Ordering::Acquire);
    let ret = test();
    if ready {
        StatusSignal::set(StatusFlag::WifiReady.into());
    } else {
        StatusSignal::clear(StatusFlag::WifiReady.into());
    }
    STATUS.store(status, Ordering::Release);
    ret
}

/// Every status but `Connected` means no network: `WifiReady` must drop,
/// or the system LED and the header keep showing a link that is gone.
fn test_not_connected_clears_ready() -> Result<()> {
    with_status_restored(|| {
        let wifi = Wifi::shared();
        for status in [Disabled, Enabled, Connecting, WaitForIp, Disconnected, Resetting, Error] {
            StatusSignal::set(StatusFlag::WifiReady.into());
            wifi.on_status_change(Connected, status)?;
            test_assert!(StatusSignal::get() & WIFI_READY == 0, "WifiReady kept on {status:?}");
            test_assert!(wifi.get_status() == status, "status {status:?} not stored");
        }
        Ok(())
    })
}

fn test_status_roundtrip() -> Result<()> {
    for status in [Disabled, Enabled, Connecting, WaitForIp, Connected, Disconnected, Error, Resetting] {
        test_assert_eq!(WifiStatus::from(status as u8) as u8, status as u8);
    }
    Ok(())
}

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_not_connected_clears_ready,
        test_status_roundtrip,
    );
}

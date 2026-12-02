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

//! Network tests: the address types, pure logic.

use alloc::format;

use osal_rs::utils::{Bytes, Error, Result};

use super::{IP4Addr, IP6Addr};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::network::IPV6_ADDR_LEN;

const TAG: &str = "NetworkTests";

fn text(value: &str) -> Bytes<IPV6_ADDR_LEN> {
    Bytes::from(value)
}

fn test_ip4_from_bytes() -> Result<()> {
    for value in ["c0:a8:01:0a", "c0a8010a", "C0:A8:01:0A"] {
        let addr = IP4Addr::from_bytes(&mut text(value))?;
        test_assert_eq!(format!("{addr}").as_str(), "192.168.1.10", "{value}");
        // Network order in memory, as lwIP expects
        test_assert_eq!(addr.addr, u32::from_ne_bytes([192, 168, 1, 10]), "{value}");
    }
    test_assert_eq!(IP4Addr::from_bytes(&mut text("00:00:00:00"))?.addr, 0);
    test_assert_eq!(format!("{}", IP4Addr::from_bytes(&mut text("ff:ff:ff:ff"))?).as_str(), "255.255.255.255");
    Ok(())
}

fn test_ip4_from_bytes_invalid() -> Result<()> {
    for value in ["", "c0:a8:01", "c0:a8:01:0a:00", "c0a8010"] {
        test_assert!(matches!(IP4Addr::from_bytes(&mut text(value)), Err(Error::InvalidQueueSize)), "{value:?} accepted");
    }
    for value in ["g0:a8:01:0a", "c0:a8:01:0 ", "192.168."] {
        test_assert!(IP4Addr::from_bytes(&mut text(value)).is_err(), "{value:?} accepted");
    }
    test_assert!(matches!(IP4Addr::from_bytes(&mut text("zz:a8:01:0a")), Err(Error::InvalidType)));
    Ok(())
}

fn test_ip6_from_bytes() -> Result<()> {
    const ADDR: &str = "2001:0DB8:0000:0000:0000:FF00:0042:8329";
    let addr = IP6Addr::from_bytes(&mut text(ADDR))?;
    test_assert_eq!(addr.addr, 0x2001_0db8_0000_0000_0000_ff00_0042_8329);
    // Display writes the same text back
    test_assert_eq!(format!("{addr}").as_str(), ADDR);

    test_assert!(matches!(IP6Addr::from_bytes(&mut text("2001:0db8")), Err(Error::InvalidQueueSize)));
    test_assert!(matches!(
        IP6Addr::from_bytes(&mut text("2001:0DB8:0000:0000:0000:FF00:0042:832x")),
        Err(Error::InvalidType)
    ));
    Ok(())
}

pub(in crate::drivers) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_ip4_from_bytes,
        test_ip4_from_bytes_invalid,
        test_ip6_from_bytes,
    );
}

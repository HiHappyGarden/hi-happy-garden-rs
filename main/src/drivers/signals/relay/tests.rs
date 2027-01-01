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

//! `RelaySignal` tests: the relay and fault bits, and the callbacks.
//!
//! They run on instances of their own: the shared one belongs to `Relays`.
//! The `_from_isr` calls are tested on the emulator only, on the board they
//! may not be made from a thread.

use core::sync::atomic::{AtomicU32, Ordering};
use core::time::Duration;

use osal_rs::os::ToTick;
use osal_rs::os::types::EventBits;
use osal_rs::utils::Result;

use super::{RelaySignal, shared_relay_signal};
use crate::drivers::platform::GpioPeripheral::{self, LedRed, OcFault, Relay0, Relay1, Relay2, Relay3, RelayMaster};
use crate::drivers::relays::RelayIndex;
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::relays::ZoneFault;

const TAG: &str = "RelaySignalTests";

const RELAYS: [GpioPeripheral; 5] = [Relay0, Relay1, Relay2, Relay3, RelayMaster];

const SHORT: EventBits = ZoneFault::Short as EventBits;
const WELDED: EventBits = ZoneFault::ZoneWelded as EventBits;

/// Raises or clears on the shared signal, for the tests of the callbacks
/// registered by the application: `RelaySignal::set` is private to the drivers.
pub(crate) fn signal_shared(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>, set: bool) -> Result<()> {
    let signal = shared_relay_signal();
    if set { signal.set(relay, fault) } else { signal.clear(relay, fault) }.map(|_| ())
}

/// As [`signal_shared`], through the interrupt side.
#[cfg(feature = "emulator")]
pub(crate) fn signal_shared_from_isr(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>, set: bool) -> Result<()> {
    let signal = shared_relay_signal();
    if set { signal.set_from_isr(relay, fault) } else { signal.clear_from_isr(relay, fault) }
}

fn bit(relay: GpioPeripheral) -> Result<EventBits> {
    let index: RelayIndex = relay.try_into()?;
    Ok(index as EventBits)
}

fn test_relay_bits() -> Result<()> {
    // One bit each, the master included: with 0 it could not be signalled
    let mut mask = 0;
    for relay in RELAYS {
        let bit = bit(relay)?;
        test_assert_eq!(bit.count_ones(), 1, "{relay:?}");
        test_assert!(mask & bit == 0, "{relay:?} overlaps another relay");
        mask |= bit;
    }
    Ok(())
}

fn test_set_clear_relay() -> Result<()> {
    let signal = RelaySignal::new()?;
    test_assert_eq!(signal.get(), (0, 0));

    let mut expected = 0;
    for relay in RELAYS {
        signal.set(Some(relay), None)?;
        expected |= bit(relay)?;
        test_assert_eq!(signal.get(), (expected, 0), "set {relay:?}");
    }
    for relay in RELAYS {
        signal.clear(Some(relay), None)?;
        expected &= !bit(relay)?;
        test_assert_eq!(signal.get(), (expected, 0), "clear {relay:?}");
    }
    Ok(())
}

fn test_set_clear_fault() -> Result<()> {
    let signal = RelaySignal::new()?;
    signal.set(Some(Relay1), Some(ZoneFault::Short))?;
    signal.set(None, Some(ZoneFault::ZoneWelded))?;
    // A fault does not close its relay
    test_assert_eq!(signal.get(), (0, SHORT | WELDED));

    // A relay that opens does not reset its fault
    signal.set(Some(Relay1), None)?;
    test_assert_eq!(signal.get(), (bit(Relay1)?, SHORT | WELDED));
    signal.clear(Some(Relay1), None)?;
    test_assert_eq!(signal.get(), (0, SHORT | WELDED));

    // One fault at a time, the relay bits are left alone
    signal.set(Some(Relay2), None)?;
    signal.clear(Some(Relay2), Some(ZoneFault::NoClose))?;
    test_assert_eq!(signal.get(), (bit(Relay2)?, SHORT | WELDED));
    signal.clear(None, Some(ZoneFault::Short))?;
    test_assert_eq!(signal.get(), (bit(Relay2)?, WELDED));

    signal.clear(None, None)?;
    test_assert_eq!(signal.get(), (bit(Relay2)?, WELDED));
    Ok(())
}

fn test_zone_faults() -> Result<()> {
    let open = ZoneFault::OpenCircuit as EventBits;
    let signal = RelaySignal::new()?;
    signal.set(Some(Relay0), Some(ZoneFault::OpenCircuit))?;
    signal.set(Some(Relay1), Some(ZoneFault::Short))?;
    signal.set(Some(Relay2), Some(ZoneFault::Short))?;
    // No zone to blame: no zone has it, the whole mask does
    signal.set(None, Some(ZoneFault::ZoneWelded))?;
    signal.set(Some(RelayMaster), Some(ZoneFault::ZoneWelded))?;
    let zones = || [Relay0, Relay1, Relay2, Relay3, RelayMaster, LedRed].map(|zone| signal.zone_faults(zone));
    test_assert_eq!(zones(), [open, SHORT, SHORT, 0, 0, 0]);

    // The fault leaves the whole mask with the last zone that has it
    signal.clear(Some(Relay1), Some(ZoneFault::Short))?;
    test_assert_eq!(zones(), [open, 0, SHORT, 0, 0, 0]);
    test_assert_eq!(signal.get().1, open | SHORT | WELDED);
    signal.clear(Some(Relay2), Some(ZoneFault::Short))?;
    test_assert!(!signal.has_fault(ZoneFault::Short));
    test_assert_eq!(signal.get().1, open | WELDED);

    // Without a relay the fault is dropped from every zone
    signal.set(Some(Relay3), Some(ZoneFault::OpenCircuit))?;
    signal.clear(None, Some(ZoneFault::OpenCircuit))?;
    test_assert_eq!(zones(), [0; 6]);
    test_assert_eq!(signal.get().1, WELDED);

    signal.set(Some(Relay3), Some(ZoneFault::Short))?;
    signal.clear_all(true, false)?;
    test_assert_eq!(signal.zone_faults(Relay3), SHORT);
    signal.clear_all(false, true)?;
    test_assert_eq!(zones(), [0; 6]);
    Ok(())
}

/// The faults with no zone to blame: raised without a relay or on the master.
fn test_faults_without_zone() -> Result<()> {
    let signal = RelaySignal::new()?;
    for source in [None, Some(RelayMaster)] {
        // Without the fault, or with another one, it stays
        signal.set(source, Some(ZoneFault::Short))?;
        signal.clear(source, None)?;
        signal.clear(Some(Relay0), Some(ZoneFault::NoClose))?;
        test_assert!(signal.has_fault(ZoneFault::Short), "{source:?}");

        // The reset of any zone takes it away
        signal.clear(Some(Relay0), Some(ZoneFault::Short))?;
        test_assert_eq!(signal.get().1, 0, "{source:?}");

        // The one of a zone outlives it
        signal.set(source, Some(ZoneFault::Short))?;
        signal.set(Some(Relay1), Some(ZoneFault::Short))?;
        signal.clear(Some(RelayMaster), Some(ZoneFault::Short))?;
        test_assert_eq!(signal.zone_faults(Relay1), SHORT, "{source:?}");
        signal.clear(Some(Relay1), Some(ZoneFault::Short))?;
        test_assert_eq!(signal.get().1, 0, "{source:?}");
    }
    Ok(())
}

fn test_reject_non_relay() -> Result<()> {
    let signal = RelaySignal::new()?;
    signal.set(Some(Relay0), Some(ZoneFault::Short))?;
    let before = signal.get();
    for peripheral in [LedRed, OcFault] {
        test_assert!(signal.set(Some(peripheral), Some(ZoneFault::NoClose)).is_err(), "set {peripheral:?}");
        test_assert!(signal.clear(Some(peripheral), Some(ZoneFault::Short)).is_err(), "clear {peripheral:?}");
        test_assert_eq!(signal.get(), before, "{peripheral:?}");
    }
    Ok(())
}

fn test_wait() -> Result<()> {
    let signal = RelaySignal::new()?;
    let timeout = Duration::from_millis(50).to_ticks();
    let (relay0, master) = (bit(Relay0)?, bit(RelayMaster)?);

    // Any bit of the mask is enough, and it is left set
    signal.set(Some(RelayMaster), None)?;
    test_assert!(signal.wait(relay0 | master, timeout) & master != 0);
    test_assert_eq!(signal.get().0, master);

    // Neither another relay nor a fault ends the wait
    signal.set(None, Some(ZoneFault::Short))?;
    test_assert!(signal.wait(relay0, timeout) & relay0 == 0);
    Ok(())
}

/// Calls got by each callback: set, set_from_isr, clear, clear_from_isr,
/// clear_all
static CALLS: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];

/// Counts a call, only if it got the arguments the tests pass.
fn count(callback: usize, relay: Option<GpioPeripheral>, fault: Option<ZoneFault>) {
    if relay == Some(Relay3) && fault == Some(ZoneFault::NoClose) {
        CALLS[callback].fetch_add(1, Ordering::SeqCst);
    }
}

fn calls() -> [u32; 5] {
    core::array::from_fn(|i| CALLS[i].load(Ordering::SeqCst))
}

fn signal_with_callbacks() -> Result<RelaySignal> {
    CALLS.iter().for_each(|calls| calls.store(0, Ordering::SeqCst));
    let mut signal = RelaySignal::new()?;
    signal.set_callbacks(
        |relay, fault| count(0, relay, fault),
        |relay, fault| count(1, relay, fault),
        |relay, fault| count(2, relay, fault),
        |relay, fault| count(3, relay, fault),
        |relay, fault| if relay && fault { CALLS[4].fetch_add(1, Ordering::SeqCst); },
    );
    Ok(signal)
}

fn test_callbacks() -> Result<()> {
    let signal = signal_with_callbacks()?;
    signal.set(Some(Relay3), Some(ZoneFault::NoClose))?;
    test_assert_eq!(calls(), [1, 0, 0, 0, 0]);
    signal.clear(Some(Relay3), Some(ZoneFault::NoClose))?;
    test_assert_eq!(calls(), [1, 0, 1, 0, 0]);
    Ok(())
}

fn test_clear_all() -> Result<()> {
    let signal = signal_with_callbacks()?;
    signal.set(Some(Relay1), Some(ZoneFault::Short))?;
    signal.set(Some(RelayMaster), Some(ZoneFault::ZoneWelded))?;
    signal.set(Some(Relay1), None)?;
    signal.set(Some(RelayMaster), None)?;
    let relays = bit(Relay1)? | bit(RelayMaster)?;

    signal.clear_all(false, false)?;
    test_assert_eq!(signal.get(), (relays, SHORT | WELDED));
    signal.clear_all(false, true)?;
    test_assert_eq!(signal.get(), (relays, 0));

    signal.set(None, Some(ZoneFault::Short))?;
    signal.clear_all(true, true)?;
    test_assert_eq!(signal.get(), (0, 0));
    test_assert_eq!(calls(), [0, 0, 0, 0, 1]);
    Ok(())
}

#[cfg(feature = "emulator")]
fn test_from_isr() -> Result<()> {
    let signal = signal_with_callbacks()?;
    signal.set_from_isr(Some(Relay3), Some(ZoneFault::NoClose))?;
    test_assert_eq!(signal.get_from_isr(), (0, ZoneFault::NoClose as EventBits));
    test_assert_eq!(calls(), [0, 1, 0, 0, 0]);

    // Closed and opened: its fault stays
    signal.set_from_isr(Some(Relay3), None)?;
    test_assert_eq!(signal.get_from_isr(), (bit(Relay3)?, ZoneFault::NoClose as EventBits));
    signal.clear_from_isr(Some(Relay3), None)?;
    test_assert_eq!(signal.get_from_isr(), (0, ZoneFault::NoClose as EventBits));

    test_assert!(signal.set_from_isr(Some(LedRed), None).is_err());
    test_assert!(signal.clear_from_isr(Some(LedRed), None).is_err());

    // The trip of the overcurrent ISR: no relay to blame
    signal.set_from_isr(None, Some(ZoneFault::Overcurrent))?;
    test_assert!(signal.has_fault(ZoneFault::Overcurrent));
    signal.clear_from_isr(None, Some(ZoneFault::Overcurrent))?;
    test_assert!(!signal.has_fault(ZoneFault::Overcurrent));

    // Another zone with the same fault keeps it raised
    signal.set_from_isr(Some(Relay0), Some(ZoneFault::NoClose))?;
    signal.clear_from_isr(Some(Relay0), Some(ZoneFault::NoClose))?;
    test_assert_eq!(signal.zone_faults(Relay0), 0);
    test_assert_eq!(signal.get_from_isr().1, ZoneFault::NoClose as EventBits);

    signal.clear_from_isr(Some(Relay3), Some(ZoneFault::NoClose))?;
    test_assert_eq!(signal.get_from_isr(), (0, 0));
    test_assert_eq!(calls(), [0, 1, 0, 1, 0]);
    Ok(())
}

pub(crate) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_relay_bits,
        test_set_clear_relay,
        test_set_clear_fault,
        test_zone_faults,
        test_faults_without_zone,
        test_reject_non_relay,
        test_wait,
        test_callbacks,
        test_clear_all,
    );
    #[cfg(feature = "emulator")]
    run_tests!(TAG, stats; test_from_isr);
}

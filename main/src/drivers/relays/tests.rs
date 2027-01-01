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

//! Relay tests: every relay is really switched.
//!
//! Each relay is closed for [`PULSE_MS`] only, so with the valves connected
//! a few drops may come out; the click is the audible proof the output
//! works. All relays are always left open, pass or fail.

use core::time::Duration;

use osal_rs::os::System;
use osal_rs::utils::{OsalRsBool, Result};

use super::Relays;
use crate::drivers::platform::GpioPeripheral;
use crate::drivers::signals::relay::shared_relay_signal;
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::relays::{Relays as RelaysFn, ZoneFault};

const TAG: &str = "RelaysTests";

const PULSE_MS: u64 = 300;

const RELAYS: [GpioPeripheral; 4] = [
    GpioPeripheral::Relay0,
    GpioPeripheral::Relay1,
    GpioPeripheral::Relay2,
    GpioPeripheral::Relay3,
];

fn pulse(relays: &dyn RelaysFn, relay: GpioPeripheral) -> Result<()> {
    let on = relays.set_relay_state(relay, true);
    System::delay_with_to_tick(Duration::from_millis(PULSE_MS));
    let off = relays.set_relay_state(relay, false);
    test_assert_eq!(on, Ok(()));
    test_assert_eq!(off, Ok(()));
    Ok(())
}

fn test_pulse_each_relay() -> Result<()> {
    let relays = Relays::shared();
    let ret = RELAYS.iter().try_for_each(|relay| pulse(&relays, *relay));
    let off = relays.turn_off_all_relays();
    ret?;
    test_assert_eq!(off, Ok(()));
    Ok(())
}

fn test_reject_non_relay() -> Result<()> {
    let relays = Relays::shared();
    for peripheral in [GpioPeripheral::LedRed, GpioPeripheral::Btn, GpioPeripheral::InternalTemp, GpioPeripheral::NoUsed,
                       GpioPeripheral::RelayFb0, GpioPeripheral::OcFault, GpioPeripheral::SupplySense,
                       GpioPeripheral::FaultBackEnabled] {
        test_assert_eq!(relays.set_relay_state(peripheral, true), Err(ZoneFault::NotZoneRelay));
    }
    Ok(())
}

fn test_outputs_not_readable() -> Result<()> {
    // Gpio::read only serves inputs: a relay state cannot be read back
    let relays = Relays::shared();
    test_assert!(relays.0.read(&GpioPeripheral::Relay0).is_err());
    Ok(())
}

fn test_faults_empty_mask() -> Result<()> {
    test_assert!(ZoneFault::faults(0).iter().all(Option::is_none));
    // Bits of no fault are ignored, alone or next to a known one
    test_assert!(ZoneFault::faults(0x8000_000F).iter().all(Option::is_none));
    let faults = ZoneFault::faults(0x8000_000F | ZoneFault::Short as usize);
    test_assert!(faults.into_iter().flatten().eq([ZoneFault::Short]));
    Ok(())
}

fn test_faults_single() -> Result<()> {
    // Each fault alone sits in the first slot, whatever its place in the mask
    for fault in ZoneFault::faults(usize::MAX).into_iter().flatten() {
        let faults = ZoneFault::faults(fault as usize);
        test_assert_eq!(faults[0], Some(fault));
        test_assert!(faults[1..].iter().all(Option::is_none), "{fault:?}");
    }
    Ok(())
}

fn test_faults_multiple() -> Result<()> {
    // Packed from the first slot in declaration order, the rest is None
    let raised = [ZoneFault::GPIOFail, ZoneFault::Short, ZoneFault::MasterWelded];
    let mask = raised.iter().fold(0, |mask, fault| mask | *fault as usize);
    for (i, found) in ZoneFault::faults(mask).into_iter().enumerate() {
        test_assert_eq!(found, raised.get(i).copied(), "slot {i}");
    }
    Ok(())
}

fn test_faults_all() -> Result<()> {
    // Every slot is used, and the faults give back the whole mask
    let faults = ZoneFault::faults(usize::MAX);
    test_assert!(faults.iter().all(Option::is_some));
    let mask = faults.iter().flatten().fold(0, |mask, fault| mask | *fault as usize);
    test_assert_eq!(mask, 0x01_FF_F0);
    Ok(())
}

/// The relay bits follow the outputs, and neither a fault nor its reset
/// touches them.
fn test_closed_relays() -> Result<()> {
    let relays = Relays::shared();
    let ret = closed_relays(&relays);
    relays.write(RELAYS[0], false);
    relays.reset_faults();
    ret
}

fn closed_relays(relays: &Relays) -> Result<()> {
    let relay = RELAYS[0];
    test_assert!(relays.check_all_zones_are_off());
    test_assert_eq!(relays.write(GpioPeripheral::LedRed, true), OsalRsBool::False);
    test_assert!(relays.check_all_zones_are_off());

    test_assert_eq!(relays.write(relay, true), OsalRsBool::True);
    test_assert!(Relays::is_closed(relay) && !Relays::is_closed(RELAYS[1]));
    test_assert_eq!(relays.set_relay_state(RELAYS[1], true), Err(ZoneFault::NotAllZonesAreOff));

    shared_relay_signal().set(Some(relay), Some(ZoneFault::OpenCircuit))?;
    test_assert!(relays.reset_zone(relay));
    relays.reset_faults();
    test_assert!(Relays::is_closed(relay), "reset marked the relay open");

    test_assert_eq!(relays.write(relay, false), OsalRsBool::True);
    test_assert!(relays.check_all_zones_are_off());
    Ok(())
}

/// Two zones in fault, reset one at a time: neither takes the fault of the
/// other. Nothing is switched, the faults are raised on the signal.
fn test_fault_per_zone() -> Result<()> {
    let relays = Relays::shared();
    relays.reset_faults();
    let ret = fault_per_zone(&relays);
    relays.reset_faults();
    ret
}

fn fault_per_zone(relays: &Relays) -> Result<()> {
    let signal = shared_relay_signal();
    let faults = || RELAYS.map(|zone| relays.fault(zone));
    let [relay0, relay1, relay2, _] = RELAYS;
    let (open, short, noclose) = (Some(ZoneFault::OpenCircuit), Some(ZoneFault::Short), Some(ZoneFault::NoClose));
    test_assert_eq!(faults(), [None; 4]);

    signal.set(Some(relay0), open)?;
    signal.set(Some(relay1), short)?;
    signal.set(Some(relay2), noclose)?;
    test_assert_eq!(faults(), [open, short, noclose, None]);

    test_assert!(relays.reset_zone(relay1));
    test_assert_eq!(faults(), [open, None, noclose, None]);

    // The most severe of the zone
    signal.set(Some(relay0), short)?;
    test_assert_eq!(faults(), [short, None, noclose, None]);

    // A system fault concerns every zone and outlives the reset of one
    let welded = Some(ZoneFault::ZoneWelded);
    signal.set(Some(relay2), welded)?;
    test_assert!(relays.reset_zone(relay2));
    test_assert_eq!(faults(), [welded; 4]);

    relays.reset_faults();
    test_assert_eq!(faults(), [None; 4]);
    Ok(())
}

/// The fault cases of documents/hardware_shield.md §7, on the emulated shield.
///
/// Each case starts from a repaired shield with every relay open, injects
/// its faults through the control channel (the same commands as
/// `hhg-emulator-cli.sh scenario`), switches its zone on and then off, and
/// checks what `set_relay_state` answered, where it left K5 and the zone
/// relay, and the fault state `Relays` kept. The table is the
/// specification: add a row for each new case or bug.
#[cfg(feature = "emulator")]
mod scenarios {
    use alloc::format;
    use core::time::Duration;

    use osal_rs::log_error;
    use osal_rs::os::System;
    use osal_rs::os::types::EventBits;
    use osal_rs::utils::{Error, OsalRsBool, Result};

    use super::{Relays, RelaysFn, TAG};
    use crate::drivers::emulator::bench;
    use crate::drivers::gpio::InterruptType;
    use crate::drivers::platform::GpioPeripheral::{self, OcFault, Relay0, Relay1, Relay2, Relay3, RelayMaster};
    use crate::drivers::relays::oc_fault_callback;
    use crate::drivers::signals::relay::shared_relay_signal;
    use crate::traits::relays::ZoneFault;
    use crate::tests::{test_assert, test_assert_eq};

    /// `set_relay_state` accepted the command
    const DONE: bool = true;
    /// `set_relay_state` refused the command, whatever the [`ZoneFault`]
    const REFUSED: bool = false;

    /// What one `set_relay_state` call must leave behind: its answer and
    /// the K5 and zone outputs, `None` where §7 leaves the choice open.
    #[derive(Clone, Copy)]
    struct Expect {
        /// [`DONE`] or [`REFUSED`]
        ret: bool,
        master: Option<bool>,
        zone: Option<bool>,
    }

    const fn expect(ret: bool, master: Option<bool>, zone: Option<bool>) -> Expect {
        Expect { ret, master, zone }
    }

    struct Case {
        name: &'static str,
        /// Control commands, on top of `shield reset`
        faults: &'static [&'static str],
        zone: GpioPeripheral,
        on: Expect,
        off: Expect,
        /// Fault state left once the zone is off
        state: Fault,
    }

    /// The fault `Relays` must keep for the zone after a case
    type Fault = Option<ZoneFault>;

    /// No fault at all
    const NONE: Fault = None;
    const SHORT: Fault = Some(ZoneFault::Short);
    const NOCLOSE: Fault = Some(ZoneFault::NoClose);
    const OPEN: Fault = Some(ZoneFault::OpenCircuit);
    const WELDED: Fault = Some(ZoneFault::ZoneWelded);
    const REST: Fault = Some(ZoneFault::RestCurrent);
    const MV_SHORT: Fault = Some(ZoneFault::MasterShort);

    const ON: Option<bool> = Some(true);
    const OFF: Option<bool> = Some(false);
    /// Not checked: K5 after the zone is off depends on whether another
    /// zone follows (§7.1, switching off, steps 2a/2b)
    const ANY: Option<bool> = None;

    /// Refused and everything left open: the reaction of the blocking and
    /// critical faults, and of the missing supply
    const SAFE: Expect = expect(REFUSED, OFF, OFF);
    /// Switching off a zone that never went on
    const IDLE_OFF: Expect = expect(DONE, ANY, OFF);

    /// Drives FaultBackEnabled (GPIO 5) high: a shield without the relay
    /// feedback logic.
    /// Released by the `shield reset` of [`repair`]
    const NO_FEEDBACK: &str = "gpio 5 high";

    #[rustfmt::skip]
    const CASES: &[Case] = &[
        // No fault: the zone is fed through K5
        Case { name: "normal",         faults: &[],                                    zone: Relay0, on: expect(DONE, ON, ON),  off: expect(DONE, ANY, OFF), state: NONE },
        // Short: OcFault, zone and K5 off, blocking fault (§7.1 switching on, step 4)
        Case { name: "short",          faults: &["fault 2 short"],                     zone: Relay1, on: SAFE,                  off: IDLE_OFF,                state: SHORT },
        // Open circuit: a warning only, watering goes on
        Case { name: "open",           faults: &["fault 3 open"],                      zone: Relay2, on: expect(DONE, ON, ON),  off: expect(DONE, ANY, OFF), state: OPEN },
        // Relay not closing: zone off and in fault, K5 is the caller's (step 3)
        Case { name: "noclose",        faults: &["fault 4 noclose"],                   zone: Relay3, on: expect(REFUSED, ANY, OFF), off: IDLE_OFF,            state: NOCLOSE },
        // Zone relay welded: its feedback goes live as soon as K5 closes (step 2), critical
        Case { name: "welded",         faults: &["fault 1 welded"],                    zone: Relay0, on: SAFE,                  off: IDLE_OFF,                state: WELDED },
        // Zone relay and K5 welded: current at rest (step 0), critical. The
        // zone stays live whatever is commanded, so switching off fails too
        Case { name: "rest-current",   faults: &["fault 1 welded", "fault master welded"], zone: Relay0, on: SAFE,              off: SAFE,                    state: REST },
        // K5 welded: MV draws at rest (step 0), critical. Still drawing with K5
        // commanded open, so switching off reports it too (switching off, step 2b)
        Case { name: "master-welded",  faults: &["fault master welded"],               zone: Relay0, on: SAFE,                  off: expect(REFUSED, OFF, OFF), state: REST },
        // K5 not closing: no zone gets voltage, it looks like a relay not
        // closing and the zone takes the blame (documents/todo.md, relays #9)
        Case { name: "master-noclose", faults: &["fault master noclose"],              zone: Relay1, on: expect(REFUSED, ANY, OFF), off: IDLE_OFF,            state: NOCLOSE },
        // Master valve disconnected: §7 has no rule for it, the zone still waters
        Case { name: "mv-open",        faults: &["fault master open"],                 zone: Relay0, on: expect(DONE, ON, ON),  off: expect(DONE, ANY, OFF), state: NONE },
        // Master valve shorted: OcFault as K5 closes, every zone is concerned
        Case { name: "mv-short",       faults: &["fault master short"],                zone: Relay0, on: SAFE,                  off: IDLE_OFF,                state: MV_SHORT },
        // No 24 V: start suspended, no zone in fault (step 1)
        Case { name: "no24v",          faults: &["supply off"],                        zone: Relay0, on: SAFE,                  off: IDLE_OFF,                state: NONE },
        // DC bus at ~18 V, under the 20 V threshold
        Case { name: "low24v",         faults: &["supply 1700"],                       zone: Relay2, on: SAFE,                  off: IDLE_OFF,                state: NONE },

        // Shield without the relay feedback logic (FaultBackEnabled, GPIO 5
        // shorted high): the §7 checks are skipped. The zone relay follows
        // the command whatever the pins report, K5 is never driven and no
        // fault is ever recorded
        Case { name: "nofb-normal",    faults: &[NO_FEEDBACK],                         zone: Relay0, on: expect(DONE, OFF, ON), off: expect(DONE, OFF, OFF), state: NONE },
        Case { name: "nofb-short",     faults: &[NO_FEEDBACK, "fault 2 short"],        zone: Relay1, on: expect(DONE, OFF, ON), off: expect(DONE, OFF, OFF), state: NONE },
        Case { name: "nofb-noclose",   faults: &[NO_FEEDBACK, "fault 4 noclose"],      zone: Relay3, on: expect(DONE, OFF, ON), off: expect(DONE, OFF, OFF), state: NONE },
        Case { name: "nofb-welded",    faults: &[NO_FEEDBACK, "fault 1 welded"],       zone: Relay0, on: expect(DONE, OFF, ON), off: expect(DONE, OFF, OFF), state: NONE },
        Case { name: "nofb-fb-live",   faults: &[NO_FEEDBACK, "fb 3 live"],            zone: Relay2, on: expect(DONE, OFF, ON), off: expect(DONE, OFF, OFF), state: NONE },
        Case { name: "nofb-no24v",     faults: &[NO_FEEDBACK, "supply off"],           zone: Relay0, on: expect(DONE, OFF, ON), off: expect(DONE, OFF, OFF), state: NONE },
        Case { name: "nofb-oc",        faults: &[NO_FEEDBACK, "oc fault"],             zone: Relay1, on: expect(DONE, OFF, ON), off: expect(DONE, OFF, OFF), state: NONE },
    ];

    /// Every output open and the shield repaired, whatever `Relays` thinks
    fn repair() {
        // Through Relays::write, so its record of the outputs is reset too
        let relays = Relays::shared();
        for relay in [Relay0, Relay1, Relay2, Relay3, RelayMaster] {
            relays.write(relay, false);
        }
        let _ = bench::control("shield reset");
        // GPIO 5 released: back to the shield with the feedback logic
        let _ = relays.load_feedback_enabled();
        relays.reset_faults();
    }

    /// Applies control commands, failing on the first one refused.
    fn inject(commands: &[&str]) -> Result<()> {
        for command in commands {
            if let Err(e) = bench::control(command) {
                return Err(Error::UnhandledOwned(format!("{command}: {e}")));
            }
        }
        Ok(())
    }

    fn check(case: &Case, step: &str, ret: core::result::Result<(), ZoneFault>, expected: Expect) -> Result<()> {
        test_assert_eq!(ret.is_ok(), expected.ret, "{step}: set_relay_state {ret:?}");
        if let Some(master) = expected.master {
            test_assert_eq!(bench::relay_output(RelayMaster), Some(master), "{step}: K5");
        }
        if let Some(zone) = expected.zone {
            test_assert_eq!(bench::relay_output(case.zone), Some(zone), "{step}: {:?}", case.zone);
        }
        Ok(())
    }

    fn run(relays: &Relays, case: &Case) -> Result<()> {
        repair();
        for fault in case.faults {
            inject(&[fault])?;
            // GPIO 5 is read once at init: the NO_FEEDBACK cases drive it
            // later, and it must count before the faults that follow
            relays.load_feedback_enabled()?;
        }

        let on = relays.set_relay_state(case.zone, true);
        check(case, "on", on, case.on)?;

        let off = relays.set_relay_state(case.zone, false);
        check(case, "off", off, case.off)?;

        test_assert_eq!(relays.fault(case.zone), case.state, "fault");
        Ok(())
    }

    /// Longest wait for the interrupt, which the emulator raises on a thread
    const IRQ_TIMEOUT_MS: u32 = 500;

    /// The overcurrent trip latched by the ISR on the shared signal
    fn tripped() -> bool {
        shared_relay_signal().get().1 & ZoneFault::Overcurrent as EventBits != 0
    }

    /// Enables or disables the interrupt of `OcFault` on the real callback:
    /// other tests leave their own on the pin.
    fn oc_interrupt(enable: bool) -> OsalRsBool {
        Relays::shared().0.set_interrupt(&OcFault, InterruptType::FallingEdge, enable, oc_fault_callback)
    }

    /// Runs `test` on a repaired shield and leaves it repaired, `OcFault`
    /// released and its interrupt enabled as `Relays::init` does.
    fn with_oc_fault(test: fn(&Relays) -> Result<()>) -> Result<()> {
        let relays = Relays::shared();
        repair();
        let ret = test(&relays);
        let _ = bench::control("oc clear");
        oc_interrupt(true);
        repair();
        ret
    }

    /// `OcFault` low with no edge seen by the ISR, as when it is already low
    /// at power up: the pin alone tells the overcurrent.
    pub(super) fn test_overcurrent_pin() -> Result<()> {
        with_oc_fault(|relays| {
            test_assert_eq!(oc_interrupt(false), OsalRsBool::True);
            test_assert!(!relays.overcurrent(), "overcurrent at rest");

            inject(&["oc fault"])?;
            test_assert!(!tripped(), "tripped with the interrupt disabled");
            test_assert!(relays.overcurrent(), "OcFault low not seen");
            // No trip to settle: switching off is allowed as usual
            test_assert_eq!(relays.set_relay_state(Relay0, false), Ok(()));
            test_assert!(!tripped(), "the pin level latched a trip");

            inject(&["oc clear"])?;
            test_assert!(!relays.overcurrent(), "OcFault released but still in overcurrent");
            Ok(())
        })
    }

    /// The ISR opens K5 and latches the trip, which outlives the release of
    /// `OcFault` until the manual reset.
    pub(super) fn test_overcurrent_trip() -> Result<()> {
        with_oc_fault(|relays| {
            test_assert_eq!(oc_interrupt(true), OsalRsBool::True);
            test_assert_eq!(relays.write(RelayMaster, true), OsalRsBool::True);
            test_assert_eq!(bench::relay_output(RelayMaster), Some(true));

            inject(&["oc fault"])?;
            for _ in 0..IRQ_TIMEOUT_MS {
                if tripped() {
                    break;
                }
                System::delay_with_to_tick(Duration::from_millis(1));
            }
            test_assert!(tripped(), "trip not latched");
            // K5 first, then the signal: once tripped it is already open
            test_assert_eq!(bench::relay_output(RelayMaster), Some(false), "K5 left closed");

            inject(&["oc clear"])?;
            test_assert_eq!(relays.0.read(&OcFault)?, 1);
            test_assert!(relays.overcurrent(), "trip lost with OcFault released");

            relays.reset_faults();
            test_assert!(!tripped(), "trip not reset");
            test_assert!(!relays.overcurrent(), "overcurrent after the reset");
            Ok(())
        })
    }

    /// Closes the relays of `closed`, trips the ISR and waits for it.
    fn trip(relays: &Relays, closed: &[GpioPeripheral]) -> Result<()> {
        test_assert_eq!(oc_interrupt(true), OsalRsBool::True);
        for relay in closed {
            test_assert_eq!(relays.write(*relay, true), OsalRsBool::True);
        }
        inject(&["oc fault"])?;
        for _ in 0..IRQ_TIMEOUT_MS {
            if tripped() {
                break;
            }
            System::delay_with_to_tick(Duration::from_millis(1));
        }
        test_assert!(tripped(), "trip not latched");
        test_assert!(!Relays::is_closed(RelayMaster), "K5 still marked closed");
        inject(&["oc clear"])
    }

    /// A trip while a zone is on is a short of that zone alone.
    pub(super) fn test_settle_trip_on_zone() -> Result<()> {
        with_oc_fault(|relays| {
            trip(relays, &[RelayMaster, Relay1])?;
            relays.settle_trip();
            test_assert!(!tripped(), "trip still pending");
            test_assert_eq!(relays.fault(Relay1), SHORT);
            test_assert_eq!(relays.fault(Relay0), NONE);
            test_assert_eq!(bench::relay_output(Relay1), Some(false));
            test_assert!(relays.check_all_zones_are_off());
            Ok(())
        })
    }

    /// A trip with no zone on concerns all of them, until the manual reset.
    pub(super) fn test_settle_trip_without_zone() -> Result<()> {
        with_oc_fault(|relays| {
            trip(relays, &[RelayMaster])?;
            relays.settle_trip();
            for zone in [Relay0, Relay1, Relay2, Relay3] {
                test_assert_eq!(relays.fault(zone), Some(ZoneFault::Overcurrent), "{zone:?}");
            }
            Ok(())
        })
    }

    /// Switching off a zone already off leaves K5 to the one watering.
    pub(super) fn test_off_keeps_other_zone() -> Result<()> {
        with_oc_fault(|relays| {
            for relay in [RelayMaster, Relay0] {
                test_assert_eq!(relays.write(relay, true), OsalRsBool::True);
            }
            test_assert_eq!(relays.set_relay_state(Relay1, false), Ok(()));
            test_assert_eq!(bench::relay_output(RelayMaster), Some(true), "K5 opened");
            test_assert_eq!(relays.set_relay_state(Relay0, false), Ok(()));
            test_assert_eq!(bench::relay_output(RelayMaster), Some(false), "K5 left closed");
            test_assert!(relays.check_all_zones_are_off());
            Ok(())
        })
    }

    /// A blocking fault outlives the repair of the shield: only the manual
    /// reset of the zone lets it start again.
    pub(super) fn test_zone_reset() -> Result<()> {
        let relays = Relays::shared();
        repair();
        let ret = zone_reset(&relays);
        repair();
        ret
    }

    fn zone_reset(relays: &Relays) -> Result<()> {
        inject(&["fault 2 short"])?;
        test_assert_eq!(relays.set_relay_state(Relay1, true).is_ok(), REFUSED);
        test_assert_eq!(relays.fault(Relay1), SHORT);

        // Shield repaired, Relays not told: still refused, K5 left open
        inject(&["shield reset"])?;
        test_assert_eq!(relays.set_relay_state(Relay1, true).is_ok(), REFUSED);
        test_assert_eq!(bench::relay_output(RelayMaster), Some(false));
        // The other zones are not concerned
        test_assert_eq!(relays.set_relay_state(Relay0, true).is_ok(), DONE);
        test_assert_eq!(relays.set_relay_state(Relay0, false).is_ok(), DONE);

        test_assert!(relays.reset_zone(Relay1));
        test_assert_eq!(relays.fault(Relay1), NONE);
        test_assert_eq!(relays.set_relay_state(Relay1, true).is_ok(), DONE);
        test_assert_eq!(relays.set_relay_state(Relay1, false).is_ok(), DONE);
        Ok(())
    }

    /// After a critical fault every start is refused without closing K5.
    ///
    /// The emulated shield counts the K5 closings, however brief. The same
    /// start after the reset, with the master valve shorted, shows the probe
    /// works.
    pub(super) fn test_critical_latch() -> Result<()> {
        let relays = Relays::shared();
        repair();
        let ret = critical_latch(&relays);
        repair();
        ret
    }

    fn critical_latch(relays: &Relays) -> Result<()> {
        inject(&["fault 1 welded"])?;
        test_assert_eq!(relays.set_relay_state(Relay0, true).is_ok(), REFUSED);
        test_assert_eq!(relays.fault(Relay0), WELDED);

        inject(&["shield reset", "fault master short"])?;
        let closings = bench::master_closings();
        for zone in [Relay0, Relay1, Relay2, Relay3] {
            test_assert_eq!(relays.set_relay_state(zone, true).is_ok(), REFUSED, "{zone:?}");
            test_assert_eq!(bench::master_closings(), closings, "{zone:?}: K5 closed");
        }
        // Resetting one zone does not clear the critical fault
        test_assert!(relays.reset_zone(Relay1));
        test_assert_eq!(relays.set_relay_state(Relay1, true).is_ok(), REFUSED);
        test_assert_eq!(bench::master_closings(), closings, "K5 closed after reset_zone");

        relays.reset_faults();
        test_assert_eq!(relays.fault(Relay1), NONE);
        test_assert_eq!(relays.set_relay_state(Relay1, true).is_ok(), REFUSED);
        test_assert_eq!(relays.fault(Relay1), MV_SHORT);
        test_assert_eq!(bench::master_closings(), closings + 1, "probe: K5 not closed");
        Ok(())
    }

    /// Runs every case, all of them even after a failure: each failed case
    /// is logged on its own line, the test fails with their count.
    pub(super) fn test_fault_scenarios() -> Result<()> {

        let relays = Relays::shared();
        let mut failed = 0;
        for case in CASES {
            if let Err(e) = run(&relays, case) {
                log_error!(TAG, "  case {}: {e}", case.name);
                failed += 1;
            }
        }
        repair();

        if failed == 0 {
            Ok(())
        } else {
            Err(Error::UnhandledOwned(format!("{failed} of {} cases failed, see above", CASES.len())))
        }
    }
}

#[cfg(feature = "emulator")]
use scenarios::{
    test_critical_latch, test_fault_scenarios, test_off_keeps_other_zone, test_overcurrent_pin, test_overcurrent_trip,
    test_settle_trip_on_zone, test_settle_trip_without_zone, test_zone_reset,
};

pub(crate) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_faults_empty_mask,
        test_faults_single,
        test_faults_multiple,
        test_faults_all,
        test_closed_relays,
        test_fault_per_zone,
        test_reject_non_relay,
        test_outputs_not_readable,
        test_pulse_each_relay,
    );
    #[cfg(feature = "emulator")]
    run_tests!(TAG, stats;
        test_overcurrent_pin,
        test_overcurrent_trip,
        test_settle_trip_on_zone,
        test_settle_trip_without_zone,
        test_off_keeps_other_zone,
        test_fault_scenarios,
        test_zone_reset,
        test_critical_latch,
    );
}

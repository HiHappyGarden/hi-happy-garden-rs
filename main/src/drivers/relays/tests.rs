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
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::relays::Relays as RelaysFn;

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
    test_assert_eq!(on, OsalRsBool::True);
    test_assert_eq!(off, OsalRsBool::True);
    Ok(())
}

fn test_pulse_each_relay() -> Result<()> {
    let relays = Relays::shared();
    let ret = RELAYS.iter().try_for_each(|relay| pulse(&relays, *relay));
    relays.turn_off_all_relays();
    ret
}

fn test_reject_non_relay() -> Result<()> {
    let relays = Relays::shared();
    for peripheral in [GpioPeripheral::LedRed, GpioPeripheral::Btn, GpioPeripheral::InternalTemp, GpioPeripheral::NoUsed,
                       GpioPeripheral::RelayFb0, GpioPeripheral::OcFault, GpioPeripheral::SupplySense,
                       GpioPeripheral::FaultBackEnabled] {
        test_assert_eq!(relays.set_relay_state(peripheral, true), OsalRsBool::False);
    }
    Ok(())
}

fn test_outputs_not_readable() -> Result<()> {
    // Gpio::read only serves inputs: a relay state cannot be read back
    let relays = Relays::shared();
    test_assert!(relays.0.read(&GpioPeripheral::Relay0).is_err());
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

    use core::sync::atomic::Ordering;

    use osal_rs::log_error;
    use osal_rs::utils::{Error, OsalRsBool, Result};

    use super::{Relays, RelaysFn, TAG};
    use crate::drivers::emulator::bench;
    use crate::drivers::platform::GpioPeripheral::{self, Relay0, Relay1, Relay2, Relay3, RelayMaster};
    use crate::drivers::relays::{CriticalFault, OC_TRIPPED, ZoneFault, ZoneState, ZoneWarning};
    use crate::tests::{test_assert, test_assert_eq};

    use OsalRsBool::{False as Refused, True as Done};

    /// What one `set_relay_state` call must leave behind: its answer and
    /// the K5 and zone outputs, `None` where §7 leaves the choice open.
    #[derive(Clone, Copy)]
    struct Expect {
        ret: OsalRsBool,
        master: Option<bool>,
        zone: Option<bool>,
    }

    const fn expect(ret: OsalRsBool, master: Option<bool>, zone: Option<bool>) -> Expect {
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

    /// The fault state `Relays` must keep after a case: the zone's own and
    /// the critical latch.
    #[derive(Clone, Copy)]
    struct Fault {
        zone: ZoneState,
        critical: Option<CriticalFault>,
    }

    const fn zone(zone: ZoneState) -> Fault {
        Fault { zone, critical: None }
    }

    const fn critical(fault: CriticalFault) -> Fault {
        Fault { zone: ZoneState::Ok, critical: Some(fault) }
    }

    /// No fault at all
    const NONE: Fault = zone(ZoneState::Ok);
    const SHORT: Fault = zone(ZoneState::Blocking(ZoneFault::Short));
    const NOCLOSE: Fault = zone(ZoneState::Blocking(ZoneFault::NoClose));
    const OPEN: Fault = zone(ZoneState::Warning(ZoneWarning::OpenCircuit));

    const ON: Option<bool> = Some(true);
    const OFF: Option<bool> = Some(false);
    /// Not checked: K5 after the zone is off depends on whether another
    /// zone follows (§7.1, switching off, steps 2a/2b)
    const ANY: Option<bool> = None;

    /// Refused and everything left open: the reaction of the blocking and
    /// critical faults, and of the missing supply
    const SAFE: Expect = expect(Refused, OFF, OFF);
    /// Switching off a zone that never went on
    const IDLE_OFF: Expect = expect(Done, ANY, OFF);

    /// Drives FaultBackEnabled (GPIO 5) high: a shield without the relay
    /// feedback logic.
    /// Released by the `shield reset` of [`repair`]
    const NO_FEEDBACK: &str = "gpio 5 high";

    #[rustfmt::skip]
    const CASES: &[Case] = &[
        // No fault: the zone is fed through K5
        Case { name: "normal",         faults: &[],                                    zone: Relay0, on: expect(Done, ON, ON),  off: expect(Done, ANY, OFF), state: NONE },
        // Short: OcFault, zone and K5 off, blocking fault (§7.1 switching on, step 4)
        Case { name: "short",          faults: &["fault 2 short"],                     zone: Relay1, on: SAFE,                  off: IDLE_OFF,                state: SHORT },
        // Open circuit: a warning only, watering goes on
        Case { name: "open",           faults: &["fault 3 open"],                      zone: Relay2, on: expect(Done, ON, ON),  off: expect(Done, ANY, OFF), state: OPEN },
        // Relay not closing: zone off and in fault, K5 is the caller's (step 3)
        Case { name: "noclose",        faults: &["fault 4 noclose"],                   zone: Relay3, on: expect(Refused, ANY, OFF), off: IDLE_OFF,            state: NOCLOSE },
        // Zone relay welded: its feedback goes live as soon as K5 closes (step 2), critical
        Case { name: "welded",         faults: &["fault 1 welded"],                    zone: Relay0, on: SAFE,                  off: IDLE_OFF,                state: critical(CriticalFault::ZoneWelded(Relay0)) },
        // Zone relay and K5 welded: current at rest (step 0), critical. The
        // zone stays live whatever is commanded, so switching off fails too
        Case { name: "rest-current",   faults: &["fault 1 welded", "fault master welded"], zone: Relay0, on: SAFE,              off: SAFE,                    state: critical(CriticalFault::RestCurrent) },
        // K5 welded: MV draws at rest (step 0), critical
        Case { name: "master-welded",  faults: &["fault master welded"],               zone: Relay0, on: SAFE,                  off: IDLE_OFF,                state: critical(CriticalFault::RestCurrent) },
        // K5 not closing: no zone gets voltage, it looks like a relay not
        // closing and the zone takes the blame (documents/todo.md, relays #9)
        Case { name: "master-noclose", faults: &["fault master noclose"],              zone: Relay1, on: expect(Refused, ANY, OFF), off: IDLE_OFF,            state: NOCLOSE },
        // Master valve disconnected: §7 has no rule for it, the zone still waters
        Case { name: "mv-open",        faults: &["fault master open"],                 zone: Relay0, on: expect(Done, ON, ON),  off: expect(Done, ANY, OFF), state: NONE },
        // Master valve shorted: OcFault as K5 closes, every zone is concerned
        Case { name: "mv-short",       faults: &["fault master short"],                zone: Relay0, on: SAFE,                  off: IDLE_OFF,                state: critical(CriticalFault::MasterShort) },
        // No 24 V: start suspended, no zone in fault (step 1)
        Case { name: "no24v",          faults: &["supply off"],                        zone: Relay0, on: SAFE,                  off: IDLE_OFF,                state: NONE },
        // DC bus at ~18 V, under the 20 V threshold
        Case { name: "low24v",         faults: &["supply 1700"],                       zone: Relay2, on: SAFE,                  off: IDLE_OFF,                state: NONE },

        // Shield without the relay feedback logic (FaultBackEnabled, GPIO 5
        // shorted high): the §7 checks are skipped. The zone relay follows
        // the command whatever the pins report, K5 is never driven and no
        // fault is ever recorded
        Case { name: "nofb-normal",    faults: &[NO_FEEDBACK],                         zone: Relay0, on: expect(Done, OFF, ON), off: expect(Done, OFF, OFF), state: NONE },
        Case { name: "nofb-short",     faults: &[NO_FEEDBACK, "fault 2 short"],        zone: Relay1, on: expect(Done, OFF, ON), off: expect(Done, OFF, OFF), state: NONE },
        Case { name: "nofb-noclose",   faults: &[NO_FEEDBACK, "fault 4 noclose"],      zone: Relay3, on: expect(Done, OFF, ON), off: expect(Done, OFF, OFF), state: NONE },
        Case { name: "nofb-welded",    faults: &[NO_FEEDBACK, "fault 1 welded"],       zone: Relay0, on: expect(Done, OFF, ON), off: expect(Done, OFF, OFF), state: NONE },
        Case { name: "nofb-fb-live",   faults: &[NO_FEEDBACK, "fb 3 live"],            zone: Relay2, on: expect(Done, OFF, ON), off: expect(Done, OFF, OFF), state: NONE },
        Case { name: "nofb-no24v",     faults: &[NO_FEEDBACK, "supply off"],           zone: Relay0, on: expect(Done, OFF, ON), off: expect(Done, OFF, OFF), state: NONE },
        Case { name: "nofb-oc",        faults: &[NO_FEEDBACK, "oc fault"],             zone: Relay1, on: expect(Done, OFF, ON), off: expect(Done, OFF, OFF), state: NONE },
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
        let _ = relays.load_feedback_mode();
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

    fn check(case: &Case, step: &str, ret: OsalRsBool, expected: Expect) -> Result<()> {
        test_assert_eq!(ret, expected.ret, "{step}: set_relay_state");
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
        inject(case.faults)?;
        // GPIO 5 is read once at init: the NO_FEEDBACK cases drive it later
        relays.load_feedback_mode()?;

        let on = relays.set_relay_state(case.zone, true);
        check(case, "on", on, case.on)?;

        let off = relays.set_relay_state(case.zone, false);
        check(case, "off", off, case.off)?;

        test_assert_eq!(relays.zone_state(case.zone), Some(case.state.zone), "zone state");
        test_assert_eq!(relays.critical_fault(), case.state.critical, "critical fault");
        Ok(())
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
        test_assert_eq!(relays.set_relay_state(Relay1, true), Refused);
        test_assert_eq!(relays.zone_state(Relay1), Some(ZoneState::Blocking(ZoneFault::Short)));

        // Shield repaired, Relays not told: still refused, K5 left open
        inject(&["shield reset"])?;
        test_assert_eq!(relays.set_relay_state(Relay1, true), Refused);
        test_assert_eq!(bench::relay_output(RelayMaster), Some(false));
        // The other zones are not concerned
        test_assert_eq!(relays.set_relay_state(Relay0, true), Done);
        test_assert_eq!(relays.set_relay_state(Relay0, false), Done);

        test_assert!(relays.reset_zone(Relay1));
        test_assert_eq!(relays.zone_state(Relay1), Some(ZoneState::Ok));
        test_assert_eq!(relays.set_relay_state(Relay1, true), Done);
        test_assert_eq!(relays.set_relay_state(Relay1, false), Done);
        Ok(())
    }

    /// After a critical fault every start is refused without closing K5.
    ///
    /// K5 closing is made visible with the master valve shorted: it would
    /// trip `OcFault` at once. The same start after the reset shows the
    /// probe works.
    pub(super) fn test_critical_latch() -> Result<()> {
        let relays = Relays::shared();
        repair();
        let ret = critical_latch(&relays);
        repair();
        ret
    }

    fn critical_latch(relays: &Relays) -> Result<()> {
        inject(&["fault 1 welded"])?;
        test_assert_eq!(relays.set_relay_state(Relay0, true), Refused);
        test_assert_eq!(relays.critical_fault(), Some(CriticalFault::ZoneWelded(Relay0)));

        inject(&["shield reset", "fault master short"])?;
        for zone in [Relay0, Relay1, Relay2, Relay3] {
            test_assert_eq!(relays.set_relay_state(zone, true), Refused, "{zone:?}");
            test_assert!(!OC_TRIPPED.load(Ordering::Acquire), "{zone:?}: K5 closed");
        }
        // Resetting one zone does not clear the critical fault
        test_assert!(relays.reset_zone(Relay1));
        test_assert_eq!(relays.set_relay_state(Relay1, true), Refused);
        test_assert!(!OC_TRIPPED.load(Ordering::Acquire), "K5 closed after reset_zone");

        relays.reset_faults();
        test_assert_eq!(relays.critical_fault(), None);
        test_assert_eq!(relays.set_relay_state(Relay1, true), Refused);
        test_assert_eq!(relays.critical_fault(), Some(CriticalFault::MasterShort), "probe: K5 closed");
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
use scenarios::{test_critical_latch, test_fault_scenarios, test_zone_reset};

pub(crate) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_reject_non_relay,
        test_outputs_not_readable,
        test_pulse_each_relay,
    );
    #[cfg(feature = "emulator")]
    run_tests!(TAG, stats; test_fault_scenarios, test_zone_reset, test_critical_latch);
}

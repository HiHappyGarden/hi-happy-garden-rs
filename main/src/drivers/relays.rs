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

#[cfg(feature = "tests")]
pub(super) mod tests;

use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use core::time::Duration;

use osal_rs::{log_error, log_info, log_warning};
use osal_rs::os::{System};
use osal_rs::utils::OsalRsBool;

use crate::drivers::gpio::{Gpio, InterruptType};
use crate::drivers::platform::{GPIO_CONFIG_SIZE, GpioPeripheral};
use crate::traits::relays::Relays as RaleayFn;
use crate::traits::state::Initializable;

const APP_TAG: &str = "Relays";

// Thresholds of documents/hardware_shield.md §7.1, from the nominal values:
// to be calibrated on the bench

/// Feedback debounce, the RC filter settles in about 10 ms
const FEEDBACK_SETTLE: Duration = Duration::from_millis(100);
/// From switch-on to the end of the valve inrush (150-300 ms window)
const INRUSH_END: Duration = Duration::from_millis(200);
/// Valve current sampling window, 5 periods at 50 Hz
const CURRENT_WINDOW: Duration = Duration::from_millis(100);
/// RMS counts of 50 mA: below it a zone is an open circuit, above it at
/// rest a relay is welded
const MIN_CURRENT_COUNTS: u32 = 16;
/// RMS counts of 1 A: above it a zone is shorted
const SHORT_CURRENT_COUNTS: u32 = 328;
/// `SupplySense` counts of a 20 V DC bus, the buck minimum input
const MIN_SUPPLY_COUNTS: u32 = 1_880;

const ZONES: [GpioPeripheral; 4] = [
    GpioPeripheral::Relay0,
    GpioPeripheral::Relay1,
    GpioPeripheral::Relay2,
    GpioPeripheral::Relay3,
];

pub struct Relays(Gpio<{GPIO_CONFIG_SIZE}>);

/// Why a zone is out of service (documents/hardware_shield.md §7). It does
/// not clear by itself: see [`Relays::reset_zone`] and [`Relays::reset_faults`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneFault {
    /// `OcFault` or current over the short threshold
    Short,
    /// Switched on, its output never went live
    NoClose,
}

/// A zone fault that lets the zone water on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneWarning {
    /// Current under the open circuit threshold at the last switch-on
    OpenCircuit,
}

/// Fault state of a zone, as left by its last switch-on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneState {
    Ok,
    /// The zone is refused until a manual reset
    Blocking(ZoneFault),
    /// The zone still waters, refreshed at every switch-on
    Warning(ZoneWarning),
}

/// A fault that suspends every zone until [`Relays::reset_faults`]: the
/// valves could not be cut off, or the shield cannot tell which zone is at
/// fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CriticalFault {
    /// Valve current with every relay open (§7.1 switching on, step 0)
    RestCurrent,
    /// Zone output live while not commanded: its relay is welded
    ZoneWelded(GpioPeripheral),
    /// `OcFault` with K5 alone: the master valve is shorted
    MasterShort,
    /// `OcFault` tripped with no closed zone to blame it on
    Overcurrent,
}

impl ZoneState {
    const fn encode(self) -> u8 {
        match self {
            ZoneState::Ok => 0,
            ZoneState::Blocking(ZoneFault::Short) => 1,
            ZoneState::Blocking(ZoneFault::NoClose) => 2,
            ZoneState::Warning(ZoneWarning::OpenCircuit) => 3,
        }
    }

    const fn decode(code: u8) -> Self {
        match code {
            1 => ZoneState::Blocking(ZoneFault::Short),
            2 => ZoneState::Blocking(ZoneFault::NoClose),
            3 => ZoneState::Warning(ZoneWarning::OpenCircuit),
            _ => ZoneState::Ok,
        }
    }
}

impl CriticalFault {
    /// 0 is kept for no fault in [`CRITICAL`]
    fn encode(self) -> u8 {
        match self {
            CriticalFault::RestCurrent => 1,
            CriticalFault::MasterShort => 2,
            CriticalFault::Overcurrent => 3,
            CriticalFault::ZoneWelded(zone) => 0x10 | Relays::zone_index(zone).unwrap_or(0) as u8,
        }
    }

    fn decode(code: u8) -> Option<Self> {
        match code {
            0 => None,
            1 => Some(CriticalFault::RestCurrent),
            2 => Some(CriticalFault::MasterShort),
            3 => Some(CriticalFault::Overcurrent),
            _ => ZONES.get((code & 0x0F) as usize).map(|zone| CriticalFault::ZoneWelded(*zone)),
        }
    }
}

/// Outputs closed through [`Relays::write`], one bit per relay (see
/// [`Relays::output_bit`]). `Gpio::read` does not serve outputs, so this is
/// how `Relays` knows what it left on. Atomic: the overcurrent ISR writes it.
static CLOSED: AtomicU8 = AtomicU8::new(0);

/// Set by the overcurrent ISR: opening K5 releases `OcFault`, so by the
/// time the task looks the pin is high again and only this flag tells.
static OC_TRIPPED: AtomicBool = AtomicBool::new(false);

/// Shield with the relay feedback logic, read from `FaultBackEnabled` in
/// [`Relays::init`]: GPIO 5 is fixed by the hardware, low (left free,
/// pull-down) with the logic, shorted high without it. Without it the §7
/// checks are skipped and K5 is never driven.
static FEEDBACK_ENABLED: AtomicBool = AtomicBool::new(true);

/// [`ZoneState`] of each zone of [`ZONES`], encoded. Kept across starts:
/// a blocking fault is cleared only by [`Relays::reset_zone`] or
/// [`Relays::reset_faults`].
static ZONE_STATES: [AtomicU8; ZONES.len()] = [const { AtomicU8::new(0) }; ZONES.len()];

/// First [`CriticalFault`] since the last [`Relays::reset_faults`],
/// encoded, 0 for none. While set every switch-on is refused before K5 is
/// touched.
static CRITICAL: AtomicU8 = AtomicU8::new(0);

/// `OcFault` falling edge, in interrupt context: no mutex, no log. K5 is
/// opened here at once, the comparator alone cuts nothing off (§5.4); the
/// zone relay is left to the task, whose next check sees [`OC_TRIPPED`].
extern "C" fn oc_fault_callback() {
    OC_TRIPPED.store(true, Ordering::Release);
    Relays::shared().open_master_from_isr();
}

impl Initializable for Relays {
    fn init(&mut self) -> osal_rs::utils::Result<()> {
        log_info!(APP_TAG, "Init relays");

        let enabled = self.load_feedback_mode()?;
        log_info!(APP_TAG, "Relay feedback logic: {}", if enabled { "enabled" } else { "disabled (GPIO 5 high)" });

        // Without the feedback logic there is no overcurrent comparator to listen to
        if enabled {
            self.0.set_interrupt(&GpioPeripheral::OcFault, InterruptType::FallingEdge, true, oc_fault_callback);
        }


        // Turn off all relays at startup
        self.turn_off_all_relays();

        Ok(())

    }
}

impl RaleayFn for Relays {
    fn set_relay_state(&self, relay_index: GpioPeripheral, state: bool) -> OsalRsBool {
        // Only the zone relays: K5 is driven by Relays itself, nothing else is a relay
        if Self::get_relay_feedback(relay_index).is_none() {
            log_error!(APP_TAG, "Not a zone relay: {:?}", relay_index);
            return OsalRsBool::False
        }

        if Self::feedback_enabled() {
            self.settle_trip();
        }

        // Faults first, before K5 is touched: a refused zone must not get
        // even a glimpse of voltage. Without the feedback logic no fault is
        // ever detected, so there is nothing to check
        if state && Self::feedback_enabled() {
            if let Some(fault) = self.critical_fault() {
                log_error!(APP_TAG, "Critical fault {:?} latched, reset needed: not starting", fault);
                return OsalRsBool::False
            }
            if let Some(ZoneState::Blocking(fault)) = self.zone_state(relay_index) {
                log_error!(APP_TAG, "Zone {:?} in fault {:?}, reset needed: not starting", relay_index, fault);
                return OsalRsBool::False
            }
        }

        // Switching off is always allowed, it is how a zone gets back to rest
        if state && !self.check_all_zones_are_off() {
            log_error!(APP_TAG, "Cannot set relay state, not all zones are off");
            return OsalRsBool::False    
        } 

        let done = if state {
            self.set_state_true(relay_index)
        } else {
            self.set_state_false(relay_index)
        };

        if done { OsalRsBool::True } else { OsalRsBool::False }
    }
}

impl Relays {
    #[inline]
    pub fn shared() -> Self {
        Self(Gpio::shared())
    }

    /// Fault state of a zone relay, `None` for what is not one.
    pub fn zone_state(&self, zone: GpioPeripheral) -> Option<ZoneState> {
        Self::zone_index(zone).map(|index| ZoneState::decode(ZONE_STATES[index].load(Ordering::Acquire)))
    }

    /// The critical fault latched, if any.
    pub fn critical_fault(&self) -> Option<CriticalFault> {
        CriticalFault::decode(CRITICAL.load(Ordering::Acquire))
    }

    /// Manual reset of one zone (panel, AT command, Home Assistant): its
    /// next switch-on is tried again. A critical fault stays latched.
    /// `false` for what is not a zone relay.
    pub fn reset_zone(&self, zone: GpioPeripheral) -> bool {
        let Some(index) = Self::zone_index(zone) else {
            return false;
        };
        ZONE_STATES[index].store(ZoneState::Ok.encode(), Ordering::Release);
        log_info!(APP_TAG, "Zone {:?} fault reset", zone);
        true
    }

    /// Manual reset of every fault, the critical one and a pending
    /// overcurrent trip included.
    pub fn reset_faults(&self) {
        for state in &ZONE_STATES {
            state.store(ZoneState::Ok.encode(), Ordering::Release);
        }
        CRITICAL.store(0, Ordering::Release);
        OC_TRIPPED.store(false, Ordering::Release);
        log_info!(APP_TAG, "All relay faults reset");
    }

    /// Records the state of a zone. A short also consumes the overcurrent
    /// trip that revealed it.
    fn set_zone_state(&self, zone: GpioPeripheral, state: ZoneState) {
        let Some(index) = Self::zone_index(zone) else {
            return;
        };
        if state == ZoneState::Blocking(ZoneFault::Short) {
            OC_TRIPPED.store(false, Ordering::Release);
        }
        ZONE_STATES[index].store(state.encode(), Ordering::Release);
    }

    /// Latches a critical fault; the first one is kept. An overcurrent
    /// trip is consumed, the latch now stands for it.
    fn set_critical(&self, fault: CriticalFault) {
        OC_TRIPPED.store(false, Ordering::Release);
        let _ = CRITICAL.compare_exchange(0, fault.encode(), Ordering::AcqRel, Ordering::Acquire);
    }

    /// Turns an overcurrent trip of the ISR, outside a switch-on, into a
    /// fault: blocking for the zones closed when it tripped, critical if
    /// none was.
    fn settle_trip(&self) {
        if !OC_TRIPPED.load(Ordering::Acquire) {
            return;
        }
        let closed = CLOSED.load(Ordering::Acquire);
        let mut blamed = false;
        for zone in ZONES {
            if Self::output_bit(zone).is_some_and(|bit| closed & bit != 0) {
                log_error!(APP_TAG, "Overcurrent tripped while {:?} was on: zone shorted", zone);
                self.set_zone_state(zone, ZoneState::Blocking(ZoneFault::Short));
                blamed = true;
            }
        }
        if !blamed {
            log_error!(APP_TAG, "Overcurrent tripped with no zone on");
            self.set_critical(CriticalFault::Overcurrent);
        }
    }

    /// Position of a zone relay in [`ZONES`].
    fn zone_index(zone: GpioPeripheral) -> Option<usize> {
        ZONES.iter().position(|z| *z == zone)
    }

    /// Reads `FaultBackEnabled` into [`FEEDBACK_ENABLED`] and returns it.
    /// Called by `init`; the tests call it again after driving GPIO 5.
    pub(super) fn load_feedback_mode(&self) -> osal_rs::utils::Result<bool> {
        let enabled = self.0.read(&GpioPeripheral::FaultBackEnabled)? == 0;
        FEEDBACK_ENABLED.store(enabled, Ordering::Release);
        Ok(enabled)
    }

    #[inline]
    fn feedback_enabled() -> bool {
        FEEDBACK_ENABLED.load(Ordering::Acquire)
    }

    /// K5 and every zone relay open, as far as `Relays` commanded them.
    #[inline]
    fn check_all_zones_are_off(&self) -> bool {
        CLOSED.load(Ordering::Acquire) == 0
    }

    /// Bit of `relay` in [`CLOSED`], `None` for what is not a relay.
    fn output_bit(relay: GpioPeripheral) -> Option<u8> {
        match relay {
            GpioPeripheral::RelayMaster => Some(1 << 0),
            GpioPeripheral::Relay0 => Some(1 << 1),
            GpioPeripheral::Relay1 => Some(1 << 2),
            GpioPeripheral::Relay2 => Some(1 << 3),
            GpioPeripheral::Relay3 => Some(1 << 4),
            _ => None,
        }
    }

    /// Drives one relay output and, if the write went through, records it
    /// in [`CLOSED`]. Every relay write goes through here.
    fn write(&self, relay: GpioPeripheral, closed: bool) -> OsalRsBool {
        let Some(bit) = Self::output_bit(relay) else {
            return OsalRsBool::False;
        };
        let ret = self.0.write(&relay, closed as u32);
        if ret == OsalRsBool::True {
            if closed {
                CLOSED.fetch_or(bit, Ordering::AcqRel);
            } else {
                CLOSED.fetch_and(!bit, Ordering::AcqRel);
            }
        }
        ret
    }

    /// Opens K5 from the overcurrent ISR, as [`Relays::write`] would but
    /// without the GPIO mutex: the switch-on that closed a shorted zone may
    /// still hold it. K5 (GP4) is a plain SIO output, safe to drive here.
    fn open_master_from_isr(&self) {
        let master = GpioPeripheral::RelayMaster;
        if self.0.write_from_isr(&master, 0) == OsalRsBool::True {
            if let Some(bit) = Self::output_bit(master) {
                CLOSED.fetch_and(!bit, Ordering::AcqRel);
            }
        }
    }


    fn get_relay_feedback(relay_index: GpioPeripheral) -> Option<GpioPeripheral> {
        match relay_index {
            GpioPeripheral::Relay0 => Some(GpioPeripheral::RelayFb0),
            GpioPeripheral::Relay1 => Some(GpioPeripheral::RelayFb1),
            GpioPeripheral::Relay2 => Some(GpioPeripheral::RelayFb2),
            GpioPeripheral::Relay3 => Some(GpioPeripheral::RelayFb3),
            _ => None
        }
    }

    /// Closes a zone relay (documents/hardware_shield.md §7.1, switching on).
    ///
    /// Called with every relay open. On any fault the zone relay and K5 are
    /// left open and `false` is returned; an open circuit is only a warning.
    fn set_state_true(&self, relay_index: GpioPeripheral) -> bool {
        let Some(relay_fb) = Self::get_relay_feedback(relay_index) else {
            log_error!(APP_TAG, "Invalid relay index: {:?}", relay_index);
            return false;
        };

        if !Self::feedback_enabled() {
            if self.write(relay_index, true) == OsalRsBool::False {
                log_error!(APP_TAG, "Failed to set relay {:?} to 1", relay_index);
                self.write(relay_index, false);
                return false;
            }
            System::delay_with_to_tick(FEEDBACK_SETTLE);
            return true
        }

        // Step 0: offset calibration, nothing may draw current at rest
        let Some((offset, rest)) = self.measure_current(None) else {
            log_error!(APP_TAG, "Valve current not readable, not starting");
            return false;
        };
        if rest > MIN_CURRENT_COUNTS {
            log_error!(APP_TAG, "Current at rest ({} counts): relay welded", rest);
            self.set_critical(CriticalFault::RestCurrent);
            return self.abort(relay_index);
        }

        // Step 1: preliminary checks. A trip left by an earlier run is
        // already a fault (see settle_trip): only the pin is left to read
        let supply = self.0.read(&GpioPeripheral::SupplySense).unwrap_or(0);
        if supply < MIN_SUPPLY_COUNTS {
            log_warning!(APP_TAG, "No 24 V ({} counts): start suspended", supply);
            return false;
        }
        if self.overcurrent() {
            log_error!(APP_TAG, "Overcurrent active at rest: not starting");
            return false;
        }
        if let Some(zone) = self.live_zone(None) {
            log_error!(APP_TAG, "Zone {:?} live without K5: relays welded", zone);
            self.set_critical(CriticalFault::ZoneWelded(zone));
            return self.abort(relay_index);
        }

        // Step 2: K5 alone feeds no zone
        if self.write(GpioPeripheral::RelayMaster, true) == OsalRsBool::False {
            log_error!(APP_TAG, "Failed to set relay master to 1");
            return self.abort(relay_index);
        }
        System::delay_with_to_tick(FEEDBACK_SETTLE);
        if self.overcurrent() {
            log_error!(APP_TAG, "Overcurrent with K5 alone: master valve shorted");
            self.set_critical(CriticalFault::MasterShort);
            return self.abort(relay_index);
        }
        if let Some(zone) = self.live_zone(None) {
            log_error!(APP_TAG, "Zone {:?} live with K5 alone: relay welded", zone);
            self.set_critical(CriticalFault::ZoneWelded(zone));
            return self.abort(relay_index);
        }
        // Past the master valve inrush, its current is the open circuit base
        System::delay_with_to_tick(INRUSH_END - FEEDBACK_SETTLE);
        let Some((_, base)) = self.measure_current(Some(offset)) else {
            log_error!(APP_TAG, "Valve current not readable");
            return self.abort(relay_index);
        };

        // Step 3: the zone output goes live, and only that one
        if self.write(relay_index, true) == OsalRsBool::False {
            log_error!(APP_TAG, "Failed to set relay {:?} to 1", relay_index);
            return self.abort(relay_index);
        }
        System::delay_with_to_tick(FEEDBACK_SETTLE);
        // A short collapses the output too: it comes before the feedback
        if self.overcurrent() {
            log_error!(APP_TAG, "Overcurrent on {:?}: zone shorted", relay_index);
            self.set_zone_state(relay_index, ZoneState::Blocking(ZoneFault::Short));
            return self.abort(relay_index);
        }
        if self.0.read(&relay_fb).unwrap_or(1) == 1 {
            log_error!(APP_TAG, "Relay {:?} not closing: no voltage on the zone", relay_index);
            self.set_zone_state(relay_index, ZoneState::Blocking(ZoneFault::NoClose));
            return self.abort(relay_index);
        }
        if let Some(zone) = self.live_zone(Some(relay_index)) {
            log_error!(APP_TAG, "Zone {:?} live too: relay welded", zone);
            self.set_critical(CriticalFault::ZoneWelded(zone));
            return self.abort(relay_index);
        }

        // Step 4: end of the inrush, the zone current alone
        System::delay_with_to_tick(INRUSH_END - FEEDBACK_SETTLE);
        let Some((_, total)) = self.measure_current(Some(offset)) else {
            log_error!(APP_TAG, "Valve current not readable");
            return self.abort(relay_index);
        };
        let zone = total.saturating_sub(base);
        if self.overcurrent() || zone > SHORT_CURRENT_COUNTS {
            log_error!(APP_TAG, "Zone {:?} shorted ({} counts)", relay_index, zone);
            self.set_zone_state(relay_index, ZoneState::Blocking(ZoneFault::Short));
            return self.abort(relay_index);
        }
        if zone < MIN_CURRENT_COUNTS {
            log_warning!(APP_TAG, "Zone {:?} open circuit ({} counts): watering goes on", relay_index, zone);
            self.set_zone_state(relay_index, ZoneState::Warning(ZoneWarning::OpenCircuit));
        } else {
            self.set_zone_state(relay_index, ZoneState::Ok);
        }

        true
    }

    /// Opens the zone relay and K5 after a failed switch-on.
    fn abort(&self, relay_index: GpioPeripheral) -> bool {
        self.write(relay_index, false);
        self.write(GpioPeripheral::RelayMaster, false);
        false
    }

    /// `OcFault` active (low) now, or tripped since the last start. A failed
    /// read counts as active, the safe side.
    #[inline]
    fn overcurrent(&self) -> bool {
        OC_TRIPPED.load(Ordering::Acquire) || self.0.read(&GpioPeripheral::OcFault).unwrap_or(0) == 0
    }

    /// The first zone, `except` aside, whose output is live (feedback low).
    /// A failed read counts as live, the safe side.
    fn live_zone(&self, except: Option<GpioPeripheral>) -> Option<GpioPeripheral> {
        ZONES
            .into_iter()
            .filter(|zone| Some(*zone) != except)
            .find(|zone| {
                Self::get_relay_feedback(*zone)
                    .is_some_and(|fb| self.0.read(&fb).unwrap_or(0) == 0)
            })
    }

    /// Samples the valve current once per tick over [`CURRENT_WINDOW`].
    /// Returns the mean and the RMS around `offset`, or around the mean
    /// without one, in ADC counts; `None` if a read fails.
    fn measure_current(&self, offset: Option<u32>) -> Option<(u32, u32)> {
        let samples = CURRENT_WINDOW.as_millis() as u64;
        let mut sum = 0u64;
        let mut sum_sq = 0u64;
        for _ in 0..samples {
            let raw = self.0.read(&GpioPeripheral::ValveCurrent).ok()? as u64;
            sum += raw;
            sum_sq += raw * raw;
            System::delay_with_to_tick(Duration::from_millis(1));
        }

        let mean = sum / samples;
        let center = offset.map_or(mean, u64::from);
        // Mean square around center: E[x²] - 2·c·E[x] + c²
        let mean_sq = (sum_sq / samples + center * center).saturating_sub(2 * center * mean);
        Some((mean as u32, mean_sq.isqrt() as u32))
    }

    /// Opens a zone relay (documents/hardware_shield.md §7.1, switching off).
    ///
    /// Step 1: the zone opens while K5 still feeds the bus, so a welded
    /// relay shows up as a feedback still live: K5 is opened at once, the
    /// only way left to cut the valves off. Step 2b: once no zone relay is
    /// closed K5 opens too. Returns `false` if the zone did not open.
    fn set_state_false(&self, relay_index: GpioPeripheral) -> bool {
        let Some(relay_fb) = Self::get_relay_feedback(relay_index) else {
            log_error!(APP_TAG, "Invalid relay index: {:?}", relay_index);
            return false;
        };

        if self.write(relay_index, false) == OsalRsBool::False {
            log_error!(APP_TAG, "Failed to set relay {:?} to 0, opening master", relay_index);
            self.write(GpioPeripheral::RelayMaster, false);
            return false;
        }

        // Feedback debounce: the RC filter settles in about 10 ms
        System::delay_with_to_tick(FEEDBACK_SETTLE);

        if !Self::feedback_enabled() {
            return true
        }

        // Active low: 0 is a live zone output. A failed read is taken as
        // live, the safe side
        if self.0.read(&relay_fb).unwrap_or(0) == 0 {
            log_error!(APP_TAG, "Relay {:?} welded: output still live, opening master", relay_index);
            self.set_critical(CriticalFault::ZoneWelded(relay_index));
            self.write(GpioPeripheral::RelayMaster, false);
            return false;
        }

        // The last zone is off: nothing left for K5 to feed
        let zones = CLOSED.load(Ordering::Acquire) & !Self::output_bit(GpioPeripheral::RelayMaster).unwrap_or(0);
        if zones == 0 && self.write(GpioPeripheral::RelayMaster, false) == OsalRsBool::False {
            log_error!(APP_TAG, "Failed to set relay master to 0");
            return false;
        }

        true
    }
}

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

use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;

use osal_rs::os::types::{EventBits, StackType};
use osal_rs::{log_error, log_info, log_warning};
use osal_rs::os::{System, Thread, ThreadFn as _};
use osal_rs::utils::{Error, OnceBox, OsalRsBool, Result};

use crate::drivers::gpio::{Gpio, InterruptType};
use crate::drivers::platform::{GPIO_CONFIG_SIZE, GpioPeripheral, ThreadPriority};
use crate::traits::relays::{ZoneFault, Relays as RaleayFn};
use crate::traits::signal::Signal;
use crate::traits::state::Initializable;

const APP_TAG: &str = "Relays";


use crate::define_signal;

define_signal!(ZoneFaultSignal, ZONE_FAULT_SIGNAL);

static CALLBACK_SET: OnceBox<fn(bits: EventBits)> = OnceBox::new();
static CALLBACK_SET_FROM_ISR: OnceBox<fn(bits: EventBits)> = OnceBox::new();
static CALLBACK_CLEAR: OnceBox<fn(bits: EventBits)> = OnceBox::new();
static CALLBACK_CLEAR_FROM_ISRT: OnceBox<fn(bits: EventBits)> = OnceBox::new();

impl ZoneFaultSignal {

    pub(crate) fn set_callback(
        callback_set:  fn(bits: EventBits),
        callback_set_from_isr:  fn(bits: EventBits),
        callback_clear:  fn(bits: EventBits),
        callback_clear_from_isr:  fn(bits: EventBits)
    ) {
        let _ = CALLBACK_SET.get_or_try_init(|| {
            Ok::<_, Error<'static>>(
                callback_set
            )
        });
        let _ = CALLBACK_SET_FROM_ISR.get_or_try_init(|| {
            Ok::<_, Error<'static>>(
                callback_set_from_isr
            )
        });
        let _ = CALLBACK_CLEAR.get_or_try_init(|| {
            Ok::<_, Error<'static>>(
                callback_clear
            )
        });
        let _ = CALLBACK_CLEAR_FROM_ISRT.get_or_try_init(|| {
            Ok::<_, Error<'static>>(
                callback_clear_from_isr
            )
        });
    }

    pub(crate) fn set(bit: ZoneFault) -> EventBits {
        let bit = bit as EventBits;
        let ret = <ZoneFaultSignal as Signal>::set(bit);
        (CALLBACK_SET.get().unwrap())(bit);
        ret
    }

    pub(crate) fn set_from_isr(bit: ZoneFault) -> Result<()> {
        let bit = bit as EventBits;
        let ret = <ZoneFaultSignal as Signal>::set_from_isr(bit);
        (CALLBACK_SET_FROM_ISR.get().unwrap())(bit);
        ret
    }
    
    pub(crate) fn clear(bit: ZoneFault) -> EventBits{
        let bit = bit as EventBits;

        let ret = <ZoneFaultSignal as Signal>::clear(bit);
        (CALLBACK_CLEAR.get().unwrap())(bit);
        ret
    }
    
    pub(crate) fn clear_from_isr(bit: ZoneFault) -> Result<()> {
        let bit = bit as EventBits;
        let ret = <ZoneFaultSignal as Signal>::clear_from_isr(bit);
        (CALLBACK_CLEAR_FROM_ISRT.get().unwrap())(bit);
        ret
    }
    
}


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

const THREAD_NAME: &str = "app_relay_thr";
const STACK_SIZE: StackType = 1_024;
const TICK_INTERVAL_MS: u16 = 100;

pub(crate) struct Relays(
    Gpio<{GPIO_CONFIG_SIZE}>,
    Thread
);


/// Set by the overcurrent ISR: opening K5 releases `OcFault`, so by the
/// time the task looks the pin is high again and only this flag tells.
// static OC_TRIPPED: AtomicBool = AtomicBool::new(false);

/// Shield with the relay feedback logic, read from `FaultBackEnabled` in
/// [`Relays::init`]: GPIO 5 is fixed by the hardware, low (left free,
/// pull-down) with the logic, shorted high without it. Without it the §7
/// checks are skipped and K5 is never driven.
static FEEDBACK_ENABLED: AtomicBool = AtomicBool::new(true);

/// `OcFault` falling edge, in interrupt context: no mutex, no log. K5 is
/// opened here at once, the comparator alone cuts nothing off (§5.4); the
/// zone relay is left to the task, whose next check sees [`OC_TRIPPED`].
extern "C" fn oc_fault_callback() {
    // OC_TRIPPED.store(true, Ordering::Release);
    
    Relays::shared().open_master_from_isr();
}

impl Initializable for Relays {
    fn init(&mut self) -> Result<()> {
        log_info!(APP_TAG, "Init relays");

        let enabled = self.load_feedback_enabled()?;
        log_info!(APP_TAG, "Relay feedback logic: {}", if enabled { "enabled" } else { "disabled (GPIO 5 high)" });

        if enabled {
            self.0.set_interrupt(&GpioPeripheral::OcFault, InterruptType::FallingEdge, true, oc_fault_callback);
        }

        self.turn_off_all_relays()?;


        self.1 = self.1.spawn_simple(move || {

            loop {


                
                System::delay_with_to_tick(Duration::from_millis(TICK_INTERVAL_MS as u64));
            }

        })?;

        Ok(())

    }
}

impl RaleayFn for Relays {
    fn set_relay_state(&self, relay_index: GpioPeripheral, state: bool) -> Result<(), ZoneFault> {
        // Only the zone relays: K5 is driven by Relays itself, nothing else is a relay
        if Self::get_relay_feedback(relay_index).is_none() {
            //log_error!(APP_TAG, "Not a zone relay: {:?}", relay_index);
            return Err(ZoneFault::NotZoneRelay)
        }

        if Self::feedback_enabled() {
            self.settle_trip();
        }

        // Faults first, before K5 is touched: a refused zone must not get
        // even a glimpse of voltage. Without the feedback logic no fault is
        // ever detected, so there is nothing to check
        if state && Self::feedback_enabled() {
            if let Some(fault) = self.fault(relay_index).filter(|f| f.level() >= ZoneFault::ZONE) {
                log_error!(APP_TAG, "Zone {:?} in fault {:?}, reset needed: not starting", relay_index, fault);
                return Err(fault)
            }
        }

        // Switching off is always allowed, it is how a zone gets back to rest
        if state && !self.check_all_zones_are_off() {
            //log_error!(APP_TAG, "Cannot set relay state, not all zones are off");
            return Err(ZoneFault::NotAllZonesAreOff) 
        } 

        if state {
            self.set_state_true(relay_index)
        } else {
            self.set_state_false(relay_index)
        }
    }
}

impl Relays {
    #[inline]
    pub fn shared() -> Self {
        Self(
            Gpio::shared(), 
            Thread::new_with_to_priority(THREAD_NAME, STACK_SIZE, ThreadPriority::Realtime)
        )
    }

    /// The fault that concerns a zone: the [`SYSTEM`](ZoneFault::SYSTEM)
    /// one latched if any, else the zone's own. `None` for no fault.
    pub fn fault(&self, zone: GpioPeripheral) -> Option<ZoneFault> {
        todo!("Implement fault retrieval logic for zone {:?}", zone);
        //TODO: not impl
        // ZoneFault::decode(CRITICAL.load(Ordering::Acquire)).or_else(|| {
        //     Self::zone_index(zone).and_then(|index| ZoneFault::decode(ZONE_FAULTS[index].load(Ordering::Acquire)))
        // })
    }

    /// Manual reset of one zone (panel, AT command, Home Assistant): its
    /// next switch-on is tried again. A [`SYSTEM`](ZoneFault::SYSTEM)
    /// fault stays latched. `false` for what is not a zone relay.
    #[allow(dead_code)] // no caller yet: panel, AT, HA (documents/todo.md 1a-1c)
    pub fn reset_zone(&self, zone: GpioPeripheral) -> bool {
        if Self::zone_index(zone).is_none() {
            return false;
        }
        self.set_fault(zone, None);
        log_info!(APP_TAG, "Zone {:?} fault reset", zone);
        true
    }

    /// Manual reset of every fault, the [`SYSTEM`](ZoneFault::SYSTEM) one
    /// and a pending overcurrent trip included.
    #[allow(dead_code)] // no caller yet: panel, AT, HA (documents/todo.md 1a-1c)
    pub fn reset_faults(&self) {
        //TODO: not impl
        // for fault in &ZONE_FAULTS {
        //     fault.store(0, Ordering::Release);
        // }
        // CRITICAL.store(0, Ordering::Release);
        // OC_TRIPPED.store(false, Ordering::Release);
        // log_info!(APP_TAG, "All relay faults reset");
    }


    fn set_fault(&self, zone: GpioPeripheral, fault: Option<ZoneFault>) {
        todo!("Implement fault retrieval logic for zone {:?} with fault {:?}", zone, fault);
        // let code = fault.map_or(0, |f| f as u8);
        // match fault {
        //     Some(f) if f.level() == ZoneFault::SYSTEM => {
        //         OC_TRIPPED.store(false, Ordering::Release);
        //         //let _ = CRITICAL.compare_exchange(0, code, Ordering::AcqRel, Ordering::Acquire);
        //     }
        //     _ => {
        //         if fault == Some(ZoneFault::Short) {
        //             OC_TRIPPED.store(false, Ordering::Release);
        //         }
        //         if let Some(index) = Self::zone_index(zone) {
        //             //todo: not impl
        //             //ZONE_FAULTS[index].store(code, Ordering::Release);
        //         }
        //     }
        // }
    }

    /// Turns an overcurrent trip of the ISR, outside a switch-on, into a
    /// fault: blocking for the zones closed when it tripped, critical if
    /// none was.
    fn settle_trip(&self) {
        // if !OC_TRIPPED.load(Ordering::Acquire) {
        //     return;
        // }
        todo!("Implement settle_trip logic to handle overcurrent trip");
        //TODO: not impl
        // let closed = CLOSED.load(Ordering::Acquire);
        // let mut blamed = false;
        // for zone in ZONES {
        //     if Self::output_bit(zone).is_some_and(|bit| closed & bit != 0) {
        //         log_error!(APP_TAG, "Overcurrent tripped while {:?} was on: zone shorted", zone);
        //         self.set_fault(zone, Some(ZoneFault::Short));
        //         blamed = true;
        //     }
        // }
        // if !blamed {
        //     log_error!(APP_TAG, "Overcurrent tripped with no zone on");
        //     self.set_fault(GpioPeripheral::RelayMaster, Some(ZoneFault::Overcurrent));
        // }
    }

    /// Position of a zone relay in [`ZONES`].
    fn zone_index(zone: GpioPeripheral) -> Option<usize> {
        // ZONES.iter().position(|z| *z == zone)
        todo!("Implement zone_index logic to find the index of a zone relay");
    }

    pub(super) fn load_feedback_enabled(&self) -> Result<bool> {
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
        //TODO: not impl
        //CLOSED.load(Ordering::Acquire) == 0
        todo!("Implement check_all_zones_are_off logic to verify that all zones are off");
    }

    //TODO: not impl
    /// Bit of `relay` in [`CLOSED`], `None` for what is not a relay.
    // fn output_bit(relay: GpioPeripheral) -> Option<u8> {
    //     match relay {
    //         GpioPeripheral::RelayMaster => Some(1 << 0),
    //         GpioPeripheral::Relay0 => Some(1 << 1),
    //         GpioPeripheral::Relay1 => Some(1 << 2),
    //         GpioPeripheral::Relay2 => Some(1 << 3),
    //         GpioPeripheral::Relay3 => Some(1 << 4),
    //         _ => None,
    //     }
    // }

    /// Drives one relay output and, if the write went through, records it
    /// in [`CLOSED`]. Every relay write goes through here.
    fn write(&self, relay: GpioPeripheral, closed: bool) -> OsalRsBool {
        //TODO: not impl
        // let Some(bit) = Self::output_bit(relay) else {
        //     return OsalRsBool::False;
        // };
        let ret = self.0.write(&relay, closed as u32);
        //TODO: not impl
        // if ret == OsalRsBool::True {
        //     if closed {
        //         CLOSED.fetch_or(bit, Ordering::AcqRel);
        //     } else {
        //         CLOSED.fetch_and(!bit, Ordering::AcqRel);
        //     }
        // }
        ret
    }

    /// Opens K5 from the overcurrent ISR, as [`Relays::write`] would but
    /// without the GPIO mutex: the switch-on that closed a shorted zone may
    /// still hold it. K5 (GP4) is a plain SIO output, safe to drive here.
    fn open_master_from_isr(&self) {
        let master = GpioPeripheral::RelayMaster;
        if self.0.write_from_isr(&master, 0) == OsalRsBool::True {
            //TODO: not impl
            // if let Some(bit) = Self::output_bit(master) {
            //     CLOSED.fetch_and(!bit, Ordering::AcqRel);
            // }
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
    fn set_state_true(&self, relay_index: GpioPeripheral) -> Result<(), ZoneFault> {
        let Some(relay_fb) = Self::get_relay_feedback(relay_index) else {
            //log_error!(APP_TAG, "Invalid relay index: {:?}", relay_index);
            return Err(ZoneFault::NotZoneRelay)
        };

        if !Self::feedback_enabled() {
            if self.write(relay_index, true) == OsalRsBool::False {
                // log_error!(APP_TAG, "Failed to set relay {:?} to 1", relay_index);
                self.write(relay_index, false);
                return Err(ZoneFault::GPIOFail)
            }
            System::delay_with_to_tick(FEEDBACK_SETTLE);
            return Ok(())
        }

        // Step 0: offset calibration, nothing may draw current at rest
        let Some((offset, rest)) = self.measure_current(None) else {
            log_error!(APP_TAG, "Valve current not readable, not starting");
            return Err(ZoneFault::UnhandledError)
        };
        if rest > MIN_CURRENT_COUNTS {
            log_error!(APP_TAG, "Current at rest ({} counts): relay welded", rest);
            self.set_fault(relay_index, Some(ZoneFault::RestCurrent));
            self.abort(relay_index);
            return Err(ZoneFault::RestCurrent) //todo: back right ZoneFault
        }

        // Step 1: preliminary checks. A trip left by an earlier run is
        // already a fault (see settle_trip): only the pin is left to read
        let supply = self.0.read(&GpioPeripheral::SupplySense).unwrap_or(0);
        if supply < MIN_SUPPLY_COUNTS {
            log_warning!(APP_TAG, "No 24 V ({} counts): start suspended", supply);
            return Err(ZoneFault::NoSupply)
        }
        if self.overcurrent() {
            log_error!(APP_TAG, "Overcurrent active at rest: not starting");
            self.set_fault(relay_index, Some(ZoneFault::Overcurrent));
            return Err(ZoneFault::Overcurrent)
        }
        if let Some(zone) = self.live_zone(None) {
            // K5 commanded open: a live zone means K5 is welded too
            log_error!(APP_TAG, "Zone {:?} live without K5: master and zone relays welded", zone);
            self.set_fault(relay_index, Some(ZoneFault::MasterWelded));
            //return self.abort(relay_index);
            return Err(ZoneFault::MasterWelded) //todo: back right ZoneFault
        }

        // Step 2: K5 alone feeds no zone
        if self.write(GpioPeripheral::RelayMaster, true) == OsalRsBool::False {
            log_error!(APP_TAG, "Failed to set relay master to 1");
            //return self.abort(relay_index);
            return Err(ZoneFault::UnhandledError) //todo: back right ZoneFault
        }
        System::delay_with_to_tick(FEEDBACK_SETTLE);
        if self.overcurrent() {
            log_error!(APP_TAG, "Overcurrent with K5 alone: master valve shorted");
            self.set_fault(relay_index, Some(ZoneFault::MasterShort));
            //return self.abort(relay_index);
            return Err(ZoneFault::MasterShort) //todo: back right ZoneFault
        }
        if let Some(zone) = self.live_zone(None) {
            log_error!(APP_TAG, "Zone {:?} live with K5 alone: relay welded", zone);
            self.set_fault(relay_index, Some(ZoneFault::ZoneWelded));
            //return self.abort(relay_index);
            return Err(ZoneFault::ZoneWelded) //todo: back right ZoneFault
        }
        // Past the master valve inrush, its current is the open circuit base
        System::delay_with_to_tick(INRUSH_END - FEEDBACK_SETTLE);
        let Some((_, base)) = self.measure_current(Some(offset)) else {
            log_error!(APP_TAG, "Valve current not readable");
            //return self.abort(relay_index);
            return Err(ZoneFault::UnhandledError) //todo: back right ZoneFault
        };

        // Step 3: the zone output goes live, and only that one
        if self.write(relay_index, true) == OsalRsBool::False {
            log_error!(APP_TAG, "Failed to set relay {:?} to 1", relay_index);
            //return self.abort(relay_index);
            return Err(ZoneFault::UnhandledError) //todo: back right ZoneFault
        }
        System::delay_with_to_tick(FEEDBACK_SETTLE);
        // A short collapses the output too: it comes before the feedback
        if self.overcurrent() {
            log_error!(APP_TAG, "Overcurrent on {:?}: zone shorted", relay_index);
            self.set_fault(relay_index, Some(ZoneFault::Short));
            //return self.abort(relay_index);
            return Err(ZoneFault::Short) //todo: back right ZoneFault
        }
        if self.0.read(&relay_fb).unwrap_or(1) == 1 {
            log_error!(APP_TAG, "Relay {:?} not closing: no voltage on the zone", relay_index);
            self.set_fault(relay_index, Some(ZoneFault::NoClose));
            // return self.abort(relay_index);
            return Err(ZoneFault::NoClose) //todo: back right ZoneFault
        }
        if let Some(zone) = self.live_zone(Some(relay_index)) {
            log_error!(APP_TAG, "Zone {:?} live too: relay welded", zone);
            self.set_fault(relay_index, Some(ZoneFault::ZoneWelded));
            //return self.abort(relay_index);
            return Err(ZoneFault::ZoneWelded) //todo: back right ZoneFault
        }

        // Step 4: end of the inrush, the zone current alone
        System::delay_with_to_tick(INRUSH_END - FEEDBACK_SETTLE);
        let Some((_, total)) = self.measure_current(Some(offset)) else {
            log_error!(APP_TAG, "Valve current not readable");
            //return self.abort(relay_index);
            return Err(ZoneFault::UnhandledError) //todo: back right ZoneFault
        };
        let zone = total.saturating_sub(base);
        if self.overcurrent() || zone > SHORT_CURRENT_COUNTS {
            log_error!(APP_TAG, "Zone {:?} shorted ({} counts)", relay_index, zone);
            self.set_fault(relay_index, Some(ZoneFault::Short));
            //return self.abort(relay_index);
            return Err(ZoneFault::Short)
        }
        if zone < MIN_CURRENT_COUNTS {
            log_warning!(APP_TAG, "Zone {:?} open circuit ({} counts): watering goes on", relay_index, zone);
            self.set_fault(relay_index, Some(ZoneFault::OpenCircuit));
        } else {
            self.set_fault(relay_index, None);
        }

        Ok(())
    }

    /// Opens the zone relay and K5 after a failed switch-on.
    fn abort(&self, relay_index: GpioPeripheral) {
        self.write(relay_index, false);
        self.write(GpioPeripheral::RelayMaster, false);
    }

    /// `OcFault` active (low) now, or tripped since the last start. A failed
    /// read counts as active, the safe side.
    #[inline]
    fn overcurrent(&self) -> bool {
        //OC_TRIPPED.load(Ordering::Acquire) || self.0.read(&GpioPeripheral::OcFault).unwrap_or(0) == 0
        todo!("Implement overcurrent logic to check if overcurrent is active");
    }

    /// The first zone, `except` aside, whose output is live (feedback low).
    /// A failed read counts as live, the safe side.
    fn live_zone(&self, except: Option<GpioPeripheral>) -> Option<GpioPeripheral> {
        // ZONES
        //     .into_iter()
        //     .filter(|zone| Some(zone.gpio) != except)
        //     .find(|zone| {
        //         Self::get_relay_feedback(zone.gpio)
        //             .is_some_and(|fb| self.0.read(&fb).unwrap_or(0) == 0)
        //     })
        //     .map(|it| it.gpio)
        todo!("Implement live_zone logic to find the first live zone, except {:?}", except);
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
    fn set_state_false(&self, relay_index: GpioPeripheral) -> Result<(), ZoneFault> {
        let Some(relay_fb) = Self::get_relay_feedback(relay_index) else {
            // log_error!(APP_TAG, "Invalid relay index: {:?}", relay_index);
            return Err(ZoneFault::NotZoneRelay)
        };

        if self.write(relay_index, false) == OsalRsBool::False {
            log_error!(APP_TAG, "Failed to set relay {:?} to 0, opening master", relay_index);
            self.write(GpioPeripheral::RelayMaster, false);
            return Err(ZoneFault::UnhandledError) //todo: back right ZoneFault
        }

        // Feedback debounce: the RC filter settles in about 10 ms
        System::delay_with_to_tick(FEEDBACK_SETTLE);

        if !Self::feedback_enabled() {
            return Ok(())
        }

        // Active low: 0 is a live zone output. A failed read is taken as
        // live, the safe side
        if self.0.read(&relay_fb).unwrap_or(0) == 0 {
            log_error!(APP_TAG, "Relay {:?} welded: output still live, opening master", relay_index);
            self.set_fault(relay_index, Some(ZoneFault::ZoneWelded));
            self.write(GpioPeripheral::RelayMaster, false);
            return Err(ZoneFault::ZoneWelded)
        }

        // Step 2b: one zone at a time, so this was the last one and K5 has
        // nothing left to feed. TODO: open K5 only when CLOSED has no zone
        // left, once CLOSED is implemented
        if self.write(GpioPeripheral::RelayMaster, false) == OsalRsBool::False {
            log_error!(APP_TAG, "Failed to set relay master to 0");
            return Err(ZoneFault::GPIOFail)
        }
        System::delay_with_to_tick(FEEDBACK_SETTLE);

        // With every relay open no valve may draw current: the RMS around
        // the mean needs no offset. A failed read is taken as welded, the
        // safe side
        let rest = self.measure_current(None).map_or(u32::MAX, |(_, rms)| rms);
        if rest > MIN_CURRENT_COUNTS {
            log_error!(APP_TAG, "Current with K5 open ({} counts): master relay welded", rest);
            self.set_fault(relay_index, Some(ZoneFault::MasterWelded));
            return Err(ZoneFault::MasterWelded)
        }

        Ok(())
    }
}

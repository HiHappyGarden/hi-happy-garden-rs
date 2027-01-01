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
pub(crate) mod tests;

use core::sync::atomic::Ordering;

use osal_rs::os::{EventGroup, EventGroupFn as _};
use osal_rs::os::types::EventBits;
#[cfg(feature = "tests")]
use osal_rs::os::types::TickType;
use osal_rs::utils::{Error, OnceBox, Result};

use crate::drivers::platform::GpioPeripheral;
use crate::drivers::relays::RelayIndex;
use crate::traits::relays::ZoneFault;
use crate::traits::signal::AtomicEventBits;

static mut RELAY_SIGNAL: OnceBox<RelaySignal> = OnceBox::new();

pub(crate) struct RelaySignal {
    /// The relays closed, as far as `Relays` commanded them: a bit of
    /// [`RelayIndex`] each, the master included
    relay: EventGroup,
    /// Masks of [`ZoneFault`]: one for each zone, `Relay0..3`, then the
    /// faults with no zone to blame ([`RelaySignal::NO_ZONE`]). Atomics, not
    /// an event group: FreeRTOS defers a set from an interrupt to the timer
    /// task, and it fails when the queue is full
    faults: [AtomicEventBits; 5],
    set: fn(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>),
    set_from_isr: fn(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>),
    clear: fn(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>),
    clear_from_isr: fn(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>),
    clear_all: fn(relay: bool, fault: bool)
}

impl RelaySignal {

    /// Slot of `faults` for the master relay and for no relay at all
    const NO_ZONE: usize = 4;

    pub (in crate::drivers) fn new() -> Result<Self> {
        Ok(Self{
            relay: EventGroup::new()?,
            faults: [const { AtomicEventBits::new(0) }; 5],
            set: |_,_| {},
            set_from_isr: |_,_| {},
            clear: |_,_| {},
            clear_from_isr: |_,_| {},
            clear_all: |_,_| {}
        })
    }

    pub(crate) fn set_callbacks(
        &mut self,
        set: fn(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>),
        set_from_isr: fn(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>),
        clear: fn(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>),
        clear_from_isr: fn(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>),
        clear_all: fn(relay: bool, fault: bool)
    ) {
        self.set = set;
        self.set_from_isr = set_from_isr;
        self.clear = clear;
        self.clear_from_isr = clear_from_isr;
        self.clear_all = clear_all;
    }

    /// Slot of `relay` in `faults`, `None` for what is not a zone.
    fn zone_index(relay: GpioPeripheral) -> Option<usize> {
        match relay {
            GpioPeripheral::Relay0 => Some(0),
            GpioPeripheral::Relay1 => Some(1),
            GpioPeripheral::Relay2 => Some(2),
            GpioPeripheral::Relay3 => Some(3),
            _ => None
        }
    }

    /// The faults of `zone` alone, as a mask for [`ZoneFault::faults`]. 0
    /// for no fault and for what is not a zone. Safe in interrupt context.
    pub(crate) fn zone_faults(&self, zone: GpioPeripheral) -> EventBits {
        Self::zone_index(zone).map_or(0, |index| self.faults[index].load(Ordering::Acquire))
    }

    /// Every fault raised, with or without a zone to blame. Safe in
    /// interrupt context.
    fn all_faults(&self) -> EventBits {
        self.faults.iter().fold(0, |mask, faults| mask | faults.load(Ordering::Acquire))
    }

    /// `true` if `fault` is raised, with or without a zone to blame. Safe in
    /// interrupt context.
    pub(crate) fn has_fault(&self, fault: ZoneFault) -> bool {
        self.all_faults() & fault as EventBits != 0
    }

    fn add_fault(&self, relay: Option<GpioPeripheral>, fault: ZoneFault) {
        let index = relay.and_then(Self::zone_index).unwrap_or(Self::NO_ZONE);
        self.faults[index].fetch_or(fault as EventBits, Ordering::AcqRel);
    }

    /// Drops `fault` from `relay` and from the faults with no zone to blame,
    /// from every slot without a relay.
    fn remove_fault(&self, relay: Option<GpioPeripheral>, fault: ZoneFault) {
        let index = relay.and_then(Self::zone_index);
        for (i, faults) in self.faults.iter().enumerate() {
            if relay.is_none() || i == Self::NO_ZONE || index == Some(i) {
                faults.fetch_and(!(fault as EventBits), Ordering::AcqRel);
            }
        }
    }

    /// The bits of the closed relays and every fault raised.
    pub (in crate::drivers) fn get(&self) -> (EventBits, EventBits) {
        (self.relay.get(), self.all_faults())
    }
 
    #[cfg(feature = "tests")]
    pub (in crate::drivers) fn get_from_isr(&self) -> (EventBits, EventBits) {
        (self.relay.get_from_isr(), self.all_faults())
    }
    
    /// Without a fault marks `relay` closed. With one only latches it, on
    /// `relay` if it is a zone: the relay bits are left alone. Returns the
    /// relay bits and the faults after the call.
    pub (in crate::drivers) fn set(&self, relay: Option<GpioPeripheral>, zone_fault: Option<ZoneFault>) -> Result<(EventBits, EventBits)> {
        let index: Option<RelayIndex> = relay.map(TryInto::try_into).transpose()?;

        let ret_zone = match (index, zone_fault) {
            (Some(index), None) => self.relay.set(index as EventBits),
            (_, Some(fault)) => {
                self.add_fault(relay, fault);
                self.relay.get()
            }
            (None, None) => self.relay.get(),
        };

        let ret_fault = self.all_faults();

        (self.set)(relay, zone_fault);
        
        Ok((ret_zone, ret_fault))
    }
    
    /// As [`RelaySignal::set`], in interrupt context. The relay bit is up
    /// only once the timer task has run, the fault at once.
    pub (in crate::drivers) fn set_from_isr(&self, relay: Option<GpioPeripheral>, zone_fault: Option<ZoneFault>) -> Result<()> {
        let index: Option<RelayIndex> = relay.map(TryInto::try_into).transpose()?;

        match (index, zone_fault) {
            (Some(index), None) => self.relay.set_from_isr(index as EventBits)?,
            (_, Some(fault)) => self.add_fault(relay, fault),
            (None, None) => {}
        }

        (self.set_from_isr)(relay, zone_fault);

        Ok(())
    }
    
    /// Without a fault marks `relay` open, its faults are kept. With one only
    /// drops it, from `relay` or from every zone without a relay: another
    /// zone with the same fault keeps it, the relay bits are left alone.
    /// Returns the relay bits and the faults from before the call, as an
    /// event group does.
    pub (in crate::drivers) fn clear(&self, relay: Option<GpioPeripheral>, zone_fault: Option<ZoneFault>) -> Result<(EventBits, EventBits)> {
        let index: Option<RelayIndex> = relay.map(TryInto::try_into).transpose()?;

        let ret_fault = self.all_faults();
        let ret_zone = match (index, zone_fault) {
            (Some(index), None) => self.relay.clear(index as EventBits),
            (_, Some(fault)) => {
                self.remove_fault(relay, fault);
                self.relay.get()
            }
            (None, None) => self.relay.get(),
        };

        (self.clear)(relay, zone_fault);

        Ok((ret_zone, ret_fault))
    }

    /// As [`RelaySignal::clear`], in interrupt context. The relay bit is down
    /// only once the timer task has run, the fault at once.
    pub (in crate::drivers) fn clear_from_isr(&self, relay: Option<GpioPeripheral>, zone_fault: Option<ZoneFault>) -> Result<()> {
        let index: Option<RelayIndex> = relay.map(TryInto::try_into).transpose()?;

        match (index, zone_fault) {
            (Some(index), None) => self.relay.clear_from_isr(index as EventBits)?,
            (_, Some(fault)) => self.remove_fault(relay, fault),
            (None, None) => {}
        }

        (self.clear_from_isr)(relay, zone_fault);

        Ok(())
    }

    pub (in crate::drivers) fn clear_all(&self, relay: bool, zone_fault: bool) -> Result<(EventBits, EventBits)> {

        // Only the bits that are up: FreeRTOS reserves the top ones of an
        // event group, a full mask would trip its assert
        let ret = (
            if relay { self.relay.clear(self.relay.get()) } else { 0 },
            if zone_fault { self.faults.iter().fold(0, |mask, faults| mask | faults.swap(0, Ordering::AcqRel)) } else { 0 },
        );

        (self.clear_all)(relay, zone_fault);
        
        Ok(ret)

    }

    #[cfg(feature = "tests")]
    pub (in crate::drivers) fn wait(&self, mask: EventBits, timeout_ticks: TickType) -> EventBits {
        self.relay.wait(mask, false, timeout_ticks)
    }
}



pub (in crate::drivers) fn new_relay_signal() -> Result<&'static mut RelaySignal> {
    unsafe {
        let signal = &mut *&raw mut RELAY_SIGNAL;
        signal.get_or_try_init(RelaySignal::new)?;
        signal.get_mut().ok_or(Error::NullPtr)
    }
}

pub(crate)  fn shared_relay_signal() -> &'static RelaySignal {
    unsafe {
        let signal = & *&raw const RELAY_SIGNAL;
        signal.get().expect("RelaySignal not initialized")
    }
}

pub(crate)  fn shared_mut_relay_signal() -> &'static mut RelaySignal {
    unsafe {
        let signal = &mut *&raw mut RELAY_SIGNAL;
        signal.get_mut().expect("RelaySignal not initialized")
    }
}
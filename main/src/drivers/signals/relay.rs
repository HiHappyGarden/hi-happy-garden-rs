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

use osal_rs::os::{EventGroup, EventGroupFn as _};
use osal_rs::os::types::EventBits;
#[cfg(feature = "tests")]
use osal_rs::os::types::TickType;
use osal_rs::utils::{Error, OnceBox, Result};

use crate::drivers::platform::GpioPeripheral;
use crate::drivers::relays::RelayIndex;
use crate::traits::relays::ZoneFault;

static mut RELAY_SIGNAL: OnceBox<RelaySignal> = OnceBox::new();

pub(crate) struct RelaySignal {
    relay: EventGroup,
    fault: EventGroup,
    set: fn(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>),
    set_from_isr: fn(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>),
    clear: fn(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>),
    clear_from_isr: fn(relay: Option<GpioPeripheral>, fault: Option<ZoneFault>),
    clear_all: fn(relay: bool, fault: bool)
}

impl RelaySignal {

    pub (in crate::drivers) fn new() -> Result<Self> {
        Ok(Self{
            relay: EventGroup::new()?,
            fault: EventGroup::new()?,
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

    pub (in crate::drivers) fn get(&self) -> (EventBits, EventBits) {
        (self.relay.get(), self.fault.get())
    }
 
    #[cfg(feature = "tests")]
    pub (in crate::drivers) fn get_from_isr(&self) -> (EventBits, EventBits) {
        (self.relay.get_from_isr(), self.fault.get_from_isr())
    }
    
    pub (in crate::drivers) fn set(&self, relay: Option<GpioPeripheral>, zone_fault: Option<ZoneFault>) -> Result<(EventBits, EventBits)> {
        let ret_zone = if let Some(relay) = relay {

            let index: RelayIndex = relay.try_into()?;

            self.relay.set(index as EventBits)
        } else {
            self.relay.get()
        };

        let ret_fault = self.fault.set(zone_fault.map(|f| f as EventBits).unwrap_or(0));

        (self.set)(relay, zone_fault);
        
        Ok((ret_zone, ret_fault))
    }
    
    pub (in crate::drivers) fn set_from_isr(&self, relay: Option<GpioPeripheral>, zone_fault: Option<ZoneFault>) -> Result<()> {
        if let Some(relay) = relay {
            let index: RelayIndex = relay.try_into()?;

            self.relay.set_from_isr(index as EventBits)?;
        }

        if let Some(zone_fault) = zone_fault {
            self.fault.set_from_isr(zone_fault as EventBits)?;
        }

        (self.set_from_isr)(relay, zone_fault);

        Ok(())
    }
    
    pub (in crate::drivers) fn clear(&self, relay: Option<GpioPeripheral>, zone_fault: Option<ZoneFault>) -> Result<(EventBits, EventBits)> {
        let ret_zone = if let Some(relay) = relay {
            let index: RelayIndex = relay.try_into()?;

            self.relay.clear(index as EventBits)
        } else {
            self.relay.get()
        };

        let ret_fault = if let Some(zone_fault) = zone_fault {
            self.fault.clear(zone_fault as EventBits)
        } else {
            self.fault.get()
        };

        (self.clear)(relay, zone_fault);

        Ok((ret_zone, ret_fault))
    }

    #[allow(dead_code)] // no caller yet but the tests
    pub (in crate::drivers) fn clear_from_isr(&self, relay: Option<GpioPeripheral>, zone_fault: Option<ZoneFault>) -> Result<()> {
        if let Some(relay) = relay {
            let index: RelayIndex = relay.try_into()?;

            self.relay.clear_from_isr(index as EventBits)?;
        }

        if let Some(zone_fault) = zone_fault {
            self.fault.clear_from_isr(zone_fault as EventBits)?;
        }

        (self.clear_from_isr)(relay, zone_fault);

        Ok(())
    }

    pub (in crate::drivers) fn clear_all(&self, relay: bool, zone_fault: bool) -> Result<(EventBits, EventBits)> {

        // Only the bits that are up: FreeRTOS reserves the top ones of an
        // event group, a full mask would trip its assert
        let ret = (
            if relay { self.relay.clear(self.relay.get()) } else { 0 },
            if zone_fault { self.fault.clear(self.fault.get()) } else { 0 },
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
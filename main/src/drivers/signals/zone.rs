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


use osal_rs::access_static_option;
use osal_rs::os::EventGroupFn;
use osal_rs::os::types::{EventBits, TickType};
use osal_rs::utils::{Error, OnceBox, Result};

use crate::drivers::platform::GpioPeripheral;
use crate::traits::relays::ZoneFault;


static CALLBACK_SET: OnceBox<fn(zone: Option<GpioPeripheral>, bits: EventBits)> = OnceBox::new();
static CALLBACK_SET_FROM_ISR: OnceBox<fn(zone: Option<GpioPeripheral>, bits: EventBits)> = OnceBox::new();
static CALLBACK_CLEAR: OnceBox<fn(zone: Option<GpioPeripheral>, bits: EventBits)> = OnceBox::new();
static CALLBACK_CLEAR_FROM_ISRT: OnceBox<fn(zone: Option<GpioPeripheral>, bits: EventBits)> = OnceBox::new();

static mut ZONE_SIGNAL: Option<osal_rs::os::EventGroup> = None;
pub struct ZoneSignal;

impl ZoneSignal {

    pub fn init() -> osal_rs::utils::Result<()> {
        unsafe {
            ZONE_SIGNAL = Some(osal_rs::os::EventGroup::new()?)
        }
        Ok(())
    }

    pub(crate) fn set_callback(
        callback_set: fn(zone: Option<GpioPeripheral>, bits: EventBits),
        callback_set_from_isr: fn(zone: Option<GpioPeripheral>, bits: EventBits),
        callback_clear: fn(zone: Option<GpioPeripheral>, bits: EventBits),
        callback_clear_from_isr: fn(zone: Option<GpioPeripheral>, bits: EventBits)
    ) {
        let _ = CALLBACK_SET.get_or_try_init(|| {
            Ok::<_, Error<'static>>(
                callback_set
            )
        });        pub(crate) fn set_callback(
        callback_set: fn(zone: Option<GpioPeripheral>, bits: EventBits),
        callback_set_from_isr: fn(zone: Option<GpioPeripheral>, bits: EventBits),
        callback_clear: fn(zone: Option<GpioPeripheral>, bits: EventBits),
        callback_clear_from_isr: fn(zone: Option<GpioPeripheral>, bits: EventBits)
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


    fn get() -> EventBits {
        access_static_option!(ZONE_SIGNAL).get()
    }

    fn get_from_isr() -> EventBits {
        access_static_option!(ZONE_SIGNAL).get_from_isr()
    }
    
    pub(crate) fn set(zone: Option<GpioPeripheral>, zone_fault: ZoneFault) -> EventBits {
        let zone_fault = zone_fault as EventBits;
        let ret = access_static_option!(ZONE_SIGNAL).set(zone_fault);
        (CALLBACK_SET.get().unwrap())(zone, zone_fault);
        ret
    }

    pub(crate) fn set_from_isr(zone: Option<GpioPeripheral>, zone_fault: ZoneFault) -> Result<()> {
        let zone_fault = zone_fault as EventBits;
        let ret = access_static_option!(ZONE_SIGNAL).set_from_isr(zone_fault);
        (CALLBACK_SET_FROM_ISR.get().unwrap())(zone, zone_fault);
        ret
    }
    
    pub(crate) fn clear(zone: Option<GpioPeripheral>, zone_fault: ZoneFault) -> EventBits{
        let zone_fault = zone_fault as EventBits;
        let ret = access_static_option!(ZONE_SIGNAL).clear(zone_fault);
        (CALLBACK_CLEAR.get().unwrap())(zone, zone_fault);
        ret
    }
    
    pub(crate) fn clear_from_isr(zone: Option<GpioPeripheral>, zone_fault: ZoneFault) -> Result<()> {
        let zone_fault = zone_fault as EventBits;
        let ret = access_static_option!(ZONE_SIGNAL).clear_from_isr(zone_fault);
        (CALLBACK_CLEAR_FROM_ISRT.get().unwrap())(zone, zone_fault);
        ret
    }

    fn wait(mask: EventBits, timeout_ticks: TickType) -> EventBits {
        access_static_option!(ZONE_SIGNAL).wait(mask, false, timeout_ticks)
    }
}


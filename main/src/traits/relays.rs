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

use core::fmt::{Display, Formatter};

use alloc::string::ToString;
use osal_rs::utils::{Bytes, Error, Result};

use crate::drivers::platform::GpioPeripheral;

/// Relay shield fault (documents/hardware_shield.md §7). Each value is one
/// bit, its criticality level is given by [`ZoneFault::level`]; 0 is
/// kept for no fault in the fault storage of `drivers::relays::Relays`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum ZoneFault {
    // Refusals and driver errors: returned to the caller, never stored

    /// [`WARNING`](Self::WARNING): a step of the sequence failed with no
    /// more specific fault to tell it (K5 or zone write, current reading)
    UnhandledError = 0x10,
    /// [`ZONE`](Self::ZONE): the peripheral is not one of `Relay0..3`. K5
    /// is refused too, only `drivers::relays::Relays` drives it
    NotZoneRelay = 0x20,
    /// [`ZONE`](Self::ZONE): the GPIO write of a relay failed, its state
    /// is not the commanded one
    GPIOFail = 0x40,
    /// [`SYSTEM`](Self::SYSTEM): `SupplySense` under threshold, start
    /// suspended. The 24 V coming back is not a fault to reset (§7)
    NoSupply = 0x80,
    /// [`WARNING`](Self::WARNING): switch-on refused, another relay is
    /// still closed: one zone at a time. Switching off is always allowed
    NotAllZonesAreOff = 0x01_00,

    // Faults detected by the feedback logic (§7)

    /// [`WARNING`](Self::WARNING): current under the open circuit
    /// threshold at the last switch-on
    OpenCircuit = 0x02_00,
    /// [`ZONE`](Self::ZONE): `OcFault` or current over the short threshold
    Short = 0x04_00,
    /// [`ZONE`](Self::ZONE): switched on, its output never went live
    NoClose = 0x08_00,
    /// [`SYSTEM`](Self::SYSTEM): valve current with every relay open
    /// (§7.1 switching on, step 0)
    RestCurrent = 0x10_00,
    /// [`SYSTEM`](Self::SYSTEM): a zone output live while not commanded,
    /// its relay is welded
    ZoneWelded = 0x20_00,
    /// [`SYSTEM`](Self::SYSTEM): `OcFault` with K5 alone, the master
    /// valve is shorted
    MasterShort = 0x40_00,
    /// [`SYSTEM`](Self::SYSTEM): `OcFault` tripped with no closed zone to
    /// blame it on
    Overcurrent = 0x80_00,
    /// [`SYSTEM`](Self::SYSTEM): the master relay is welded: valve
    /// current with K5 opened after the last zone (§7.1 switching off,
    /// step 2b), or a zone live with K5 commanded open (switching on, step 1)
    MasterWelded = 0x01_00_00,
}

impl ZoneFault {
    /// The zone still waters, refreshed at every switch-on
    #[allow(dead_code)]
    pub const WARNING: u8 = 1;
    /// The zone is refused until a reset
    pub const ZONE: u8 = 2;
    /// Every zone is refused until a reset
    pub const SYSTEM: u8 = 3;

    const ALL: [Self; 13] = [
        Self::UnhandledError,
        Self::NotZoneRelay,
        Self::GPIOFail,
        Self::NoSupply,
        Self::NotAllZonesAreOff,
        Self::OpenCircuit,
        Self::Short,
        Self::NoClose,
        Self::RestCurrent,
        Self::ZoneWelded,
        Self::MasterShort,
        Self::Overcurrent,
        Self::MasterWelded,
    ];

    pub const fn level(self) -> u8 {
        match self {
            Self::UnhandledError
            | Self::NotAllZonesAreOff
            | Self::OpenCircuit => Self::WARNING,

            Self::NotZoneRelay
            | Self::GPIOFail
            | Self::Short
            | Self::NoClose => Self::ZONE,

            Self::NoSupply
            | Self::RestCurrent
            | Self::ZoneWelded
            | Self::MasterShort
            | Self::Overcurrent
            | Self::MasterWelded => Self::SYSTEM,
        }
    }

    pub fn decode(code: usize) -> Option<Self> {
        Self::ALL.into_iter().find(|fault| *fault as usize == code)
    }

    pub fn faults(mask: usize) -> [Option<Self>; const { Self::ALL.len() }] {
        let mut ret: [Option<Self>; const { Self::ALL.len() }] = [None; const { Self::ALL.len() }];

        let mut i = 0;
        for it in Self::ALL.iter() {
            if mask & *it as usize > 0 {
                ret[i] = Some(*it);
                i += 1;
            }
        }

        ret
    }

    
}

impl Display for ZoneFault {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        use ZoneFault::*;
        let s = match self {
            UnhandledError => "UnhandledError",
            NotZoneRelay => "NotZoneRelay",
            GPIOFail => "GPIOFail",
            NoSupply => "NoSupply",
            NotAllZonesAreOff => "NotAllZonesAreOff",
            OpenCircuit => "OpenCircuit",
            Short => "Short",
            NoClose => "NoClose",
            RestCurrent => "RestCurrent",
            ZoneWelded => "ZoneWelded",
            MasterShort => "MasterShort",
            Overcurrent => "Overcurrent",
            MasterWelded => "MasterWelded",
        };
        write!(f, "{}", s)
    }
}

impl From<ZoneFault> for Error<'_> {
    fn from(fault: ZoneFault) -> Self {

        let mut ret = Bytes::<36>::new();
        ret.format(format_args!("{} code:{} - level:{}", fault.to_string(), fault as usize, fault.level() ));
       
        Error::UnhandledOwned(ret.to_string())
    }
}



pub trait Relays {
  fn set_relay_state(&self, relay_index: GpioPeripheral, state: bool) -> Result<(), ZoneFault>;

  fn turn_off_all_relays(&self) -> Result<(), ZoneFault> {
      self.set_relay_state(GpioPeripheral::Relay0, false)?;
      self.set_relay_state(GpioPeripheral::Relay1, false)?;
      self.set_relay_state(GpioPeripheral::Relay2, false)?;
      self.set_relay_state(GpioPeripheral::Relay3, false)?;
      Ok(())
  }
}
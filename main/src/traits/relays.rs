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

use osal_rs::utils::Result;

use crate::drivers::platform::GpioPeripheral;

/// Relay shield fault (documents/hardware_shield.md §7). The high nibble of
/// its value is its criticality level, see [`ZoneFault::level`]; 0 is
/// kept for no fault in the fault storage of `drivers::relays::Relays`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ZoneFault {

    UnhandledError = 0x00,
    NotZoneRelay = 0x01,
    GPIOFail = 0x02,
    NotAllZonesAreOff = 0x04,
    

    /// [`WARNING`](Self::WARNING): current under the open circuit
    /// threshold at the last switch-on
    OpenCircuit = 0x10,
    /// [`ZONE`](Self::ZONE): `OcFault` or current over the short threshold
    Short = 0x20,
    /// [`ZONE`](Self::ZONE): switched on, its output never went live
    NoClose = 0x21,
    /// [`SYSTEM`](Self::SYSTEM): valve current with every relay open
    /// (§7.1 switching on, step 0)
    RestCurrent = 0x30,
    /// [`SYSTEM`](Self::SYSTEM): a zone output live while not commanded,
    /// its relay is welded
    ZoneWelded = 0x31,
    /// [`SYSTEM`](Self::SYSTEM): `OcFault` with K5 alone, the master
    /// valve is shorted
    MasterShort = 0x32,
    /// [`SYSTEM`](Self::SYSTEM): `OcFault` tripped with no closed zone to
    /// blame it on
    Overcurrent = 0x33,
}

impl ZoneFault {
    /// The zone still waters, refreshed at every switch-on
    #[allow(dead_code)]
    pub const WARNING: u8 = 1;
    /// The zone is refused until a reset
    pub const ZONE: u8 = 2;
    /// Every zone is refused until a reset
    pub const SYSTEM: u8 = 3;

    const ALL: [Self; 9] = [
        Self::UnhandledError,
        Self::GPIOFail,
        Self::OpenCircuit,
        Self::Short,
        Self::NoClose,
        Self::RestCurrent,
        Self::ZoneWelded,
        Self::MasterShort,
        Self::Overcurrent,
    ];

    /// Criticality level: [`WARNING`](Self::WARNING),
    /// [`ZONE`](Self::ZONE) or [`SYSTEM`](Self::SYSTEM).
    pub const fn level(self) -> u8 {
        self as u8 >> 4
    }

    pub fn decode(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|fault| *fault as u8 == code)
    }
}


pub trait Relays {
  fn set_relay_state(&self, relay_index: GpioPeripheral, state: bool) -> Result<(), ZoneFault>;

  fn turn_off_all_relays(&self) {
      let _ = self.set_relay_state(GpioPeripheral::Relay0, false);
      let _ = self.set_relay_state(GpioPeripheral::Relay1, false);
      let _ = self.set_relay_state(GpioPeripheral::Relay2, false);
      let _ = self.set_relay_state(GpioPeripheral::Relay3, false);
  }
}
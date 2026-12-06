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

use core::time::Duration;

use osal_rs::{log_error, log_info, log_warning};
use osal_rs::os::{System};
use osal_rs::utils::OsalRsBool;

use crate::drivers::gpio::Gpio;
use crate::drivers::platform::{GPIO_CONFIG_SIZE, GpioPeripheral};
use crate::traits::relays::Relays as RaleayFn;
use crate::traits::state::Initializable;

const APP_TAG: &str = "Relays";

pub struct Relays(Gpio<{GPIO_CONFIG_SIZE}>);


impl Initializable for Relays {
    fn init(&mut self) -> osal_rs::utils::Result<()> {
        log_info!(APP_TAG, "Init relays");

        // Turn off all relays at startup
        self.turn_off_all_relays();

        Ok(())

    }
}

impl RaleayFn for Relays {
    fn set_relay_state(&self, relay_index: GpioPeripheral, state: bool) -> OsalRsBool {
        if !self.check_all_zones_are_off() {
            log_error!(APP_TAG, "Cannot set relay state, not all zones are off");
            return OsalRsBool::False    
        } 

        if state {
            self.set_state_true(relay_index);
        } else {
            self.set_state_false(relay_index);
        }

        return OsalRsBool::True
    }
}

impl Relays {
    #[inline]
    pub fn shared() -> Self {
        Self(Gpio::shared()) 
    }

    fn check_all_zones_are_off(&self) -> bool {
        self.0.read(&GpioPeripheral::RelayMaster).unwrap_or(0) == 0
        && self.0.read(&GpioPeripheral::Relay0).unwrap_or(0) == 0
        && self.0.read(&GpioPeripheral::Relay1).unwrap_or(0) == 0
        && self.0.read(&GpioPeripheral::Relay2).unwrap_or(0) == 0
        && self.0.read(&GpioPeripheral::Relay3).unwrap_or(0) == 0
    }

    fn set_state_true(&self, relay_index: GpioPeripheral) -> bool{
        if self.0.write(&GpioPeripheral::RelayMaster, 1) == OsalRsBool::False {
            log_error!(APP_TAG, "Failed to set relay master to 1");
            return false;
        }

        System::delay_with_to_tick(Duration::from_millis(100));

        if self.0.write(&relay_index, 1) == OsalRsBool::False {
            log_error!(APP_TAG, "Failed to set relay {:?} to 1", relay_index);
            self.0.write(&GpioPeripheral::RelayMaster, 0);
            return false;
        }

        System::delay_with_to_tick(Duration::from_millis(100));


        let relay_fb = match relay_index {
            GpioPeripheral::Relay0 => GpioPeripheral::RelayFb0,
            GpioPeripheral::Relay1 => GpioPeripheral::RelayFb1,
            GpioPeripheral::Relay2 => GpioPeripheral::RelayFb2,
            GpioPeripheral::Relay3 => GpioPeripheral::RelayFb3,
            _ => return false
        };

        if self.0.read(&relay_fb).unwrap_or(1) == 1 {

            self.0.write(&GpioPeripheral::RelayMaster, 0);
            return false;
        }

        true
    }

    fn set_state_false(&self, relay_index: GpioPeripheral) {
        self.0.write(&relay_index, 0).unwrap_or_else(|_| ());
    }
}

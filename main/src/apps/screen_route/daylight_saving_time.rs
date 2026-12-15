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

use osal_rs::utils::{Bytes, Error, Result};

use crate::apps::DISPLAY_INPUT_MAX_SIZE;
use crate::apps::display::check::Check;
use crate::drivers::date_time::DateTime;
use crate::apps::config::config_shared;
use crate::traits::screen::{Answer, Nav, Screen, ScreenParam, ScreenRoute, ScreenRouteCtx};

#[cfg(feature = "tests")]
pub(super) mod tests;

pub(super) struct ScreenDaylightSavingTime {
    enable_dst: Check,
}

impl ScreenRoute for ScreenDaylightSavingTime {
    fn id() -> &'static str {
        "ScreenDaylightSavingTime"
    }

    fn renderize(&mut self, ScreenRouteCtx { lcd, display_signal, status_signal: _, rtc }: &mut ScreenRouteCtx<'_>) -> Result<Nav> {

        match self.enable_dst.draw(
            *lcd,
            display_signal,
            rtc,
            &Bytes::<DISPLAY_INPUT_MAX_SIZE>::from("Enable DST?"),
            ScreenParam::Check(config_shared!(Error::NullPtr).get_daylight_saving_time().is_enabled()),
        )? {
            Answer::Pending => Ok(Nav::Stay),
            Answer::Confirmed(param) => {
                
                match param {
                    ScreenParam::Check(value) => {
                        Self::save(value)?;
                    }
                    _ => {}
                }
                
                Ok(Nav::Pop(false))
            }
            Answer::Cancelled => Ok(Nav::Pop(false)),
        }
    }
}

impl ScreenDaylightSavingTime {

    fn save(enabled: bool) -> Result<()> {
        DateTime::set_daylight_saving_time(enabled);
        let mut config = config_shared!(Error::NullPtr);
        config.get_daylight_saving_time().set_enabled(enabled);
        config.apply_daylight_saving_time();
        config.save()?;
        Ok(())
    }

    pub(super) const fn new() -> Self {
        Self {
            enable_dst: Check::new(),
        }
    }
}

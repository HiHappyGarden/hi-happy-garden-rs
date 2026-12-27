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

use at_parser_rs::{AtError, AtResult};
use at_parser_rs::context::AtContext;
use osal_rs::os::types::EventBits;

use crate::apps::parser::{Parser, at_cmd_response};
use crate::apps::signals::error::ErrorSignal;
use crate::apps::signals::status::{StatusFlag, StatusSignal};
use crate::drivers::signals::error::HardwareErrorSignal;
use crate::drivers::filesystem::Filesystem;
use crate::drivers::platform::Hardware;
use crate::traits::signal::Signal;


static mut SYSTEM_HANDLER: SystemHandler = SystemHandler;

pub(in crate::apps) struct SystemHandler;
    
impl AtContext<{Parser::CMD_SIZE}> for SystemHandler {

    #[inline]
    fn query(&mut self, at_response: &'static str) -> AtResult<'_, { Parser::CMD_SIZE }> {
        Ok(at_cmd_response!(at_response; HardwareErrorSignal::get(), ErrorSignal::get(), StatusSignal::get()))
    }

    #[inline]
    /// rb = reboot, fr = factory reset, hwe = hardware error, e = error, s = status,
    fn test(&mut self, at_response: &'static str) -> AtResult<'_, {Parser::CMD_SIZE}> {
        Ok(at_cmd_response!(at_response; "<rs|fr|hwe|e|s>"))
    }

    fn set(&mut self, at_response: &'static str, args: at_parser_rs::Args) -> AtResult<'_, { Parser::CMD_SIZE }> {
        if StatusSignal::get() & <StatusFlag as Into<EventBits>>::into(StatusFlag::UserLogged) == 0 {
            return Err((at_response, AtError::Unhandled(Parser::NOT_LOGGED_RESPONSE)));
        }
        let cmd = args.get(0).ok_or((at_response, AtError::InvalidArgs))?;
        match cmd.as_ref() {
            "rs" => 
                // Reset the system
                Hardware::reset(),
            
            "fr" => {
                // Factory reset the system
                Filesystem::remove_recursive("/").map_err(|_| (at_response, AtError::Unhandled("Failed to remove filesystem")))?;
                Filesystem::umount().map_err(|_| (at_response, AtError::Unhandled("Failed to umount filesystem")))?;
                Hardware::reset();
            }
            "hwe" => Ok(at_cmd_response!(at_response; format_args!("{}", HardwareErrorSignal::get()))),
            "e" => Ok(at_cmd_response!(at_response; format_args!("{}", ErrorSignal::get()))),
            "s" => Ok(at_cmd_response!(at_response; format_args!("{}", StatusSignal::get()))),
            _ => Err((at_response, AtError::InvalidArgs))
        }
    }
}

impl SystemHandler {
    pub const AT_CMD: &'static str = "AT+SYS";
    pub const AT_RESP: &'static str = "+SYS: ";

    pub(in crate::apps) fn get() -> &'static mut SystemHandler {
        unsafe { &mut *&raw mut SYSTEM_HANDLER }
    }
}
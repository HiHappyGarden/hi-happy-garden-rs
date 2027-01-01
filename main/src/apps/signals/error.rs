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

///! Error signal for app errors.

use core::fmt::Display;

use osal_rs::os::types::EventBits;

use crate::{define_signal, traits::relays::ZoneFault};


define_signal!(ErrorSignal, ERROR_SIGNAL);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(in crate::apps) enum ErrorFlag {
    None = 0x00,
    NTP = 0x01,
    DateTime = 0x02,
    Display = 0x04,
    #[allow(unused)]
    DisplayHeader = 0x08,
    UnhandledError = ZoneFault::UnhandledError as usize,
    NotZoneRelay = ZoneFault::NotZoneRelay as usize,
    GPIOFail = ZoneFault::GPIOFail as usize,
    NoSupply = ZoneFault::NoSupply as usize,
    NotAllZonesAreOff = ZoneFault::NotAllZonesAreOff as usize,
    OpenCircuit = ZoneFault::OpenCircuit as usize,
    Short = ZoneFault::Short as usize,
    NoClose = ZoneFault::NoClose as usize,
    RestCurrent = ZoneFault::RestCurrent as usize,
    ZoneWelded = ZoneFault::ZoneWelded as usize,
    MasterShort = ZoneFault::MasterShort as usize,
    Overcurrent = ZoneFault::Overcurrent as usize,
    MasterWelded = ZoneFault::MasterWelded as usize,
}

impl ErrorFlag {

    pub(super) const ALL: [Self; 18] = [
        Self::None,
        Self::NTP,
        Self::DateTime,
        Self::Display,
        Self::DisplayHeader,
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
}

impl From<EventBits> for ErrorFlag {
    fn from(value: EventBits) -> Self {
        Self::ALL
            .into_iter()
            .find(|flag| *flag as EventBits == value)
            .unwrap_or(Self::None)
    }
}

impl From<ErrorFlag> for EventBits {
    fn from(flag: ErrorFlag) -> Self {
        flag as EventBits
    }
}

impl Display for ErrorFlag {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use ErrorFlag::*;
        let s = match self {
            None => "None",
            NTP => "NTP",
            DateTime => "DateTime",
            Display => "Display",
            DisplayHeader => "DisplayHeader",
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

#[macro_export]
macro_rules! set_app_error {
    ($result:expr, $flag:expr) => {
        if let Err(e) = $result {
            use crate::traits::signal::Signal;
            osal_rs::log_error!("AppErrorSignal", "App error: {}: {}", $flag, e);
            $crate::apps::signals::error::ErrorSignal::set($flag.into());
        }
    };
}
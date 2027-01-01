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



use osal_rs::os::types::EventBits;
use osal_rs::utils::Bytes;

///! FSM signal for status updates.

use crate::{define_signal, traits::rx_tx::Source};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::apps) enum StatusFlag {
    None = 0x00,
    CheckConfig = 0x01,
    EnableWifi = 0x02,
    Ready = 0x04,
    WifiReady = 0x08,
    Error = 0x10,
    Reset = 0x20,
    NtpError = 0x40,
    DisbursementZoneRelay0 = 0x80,
    DisbursementZoneRelay1 = 0x01_00,
    DisbursementZoneRelay2 = 0x02_00,
    DisbursementZoneRelay3 = 0x04_00,
    ErrorZoneMaster = 0x08_00,
    ErrorZoneRelay0 = 0x10_00,
    ErrorZoneRelay1 = 0x20_00,
    ErrorZoneRelay2 = 0x40_00,
    ErrorZoneRelay3 = 0x80_00,
    DisbursementForcedStop = 0x01_00_00,
    /// Relay fault of level `ZoneFault::SYSTEM`: every zone is refused.
    /// Not `Error`, which is the state of the main FSM
    ErrorZoneSystem = 0x02_00_00,
    // free: 0x04_00_00, 0x08_00_00
    SystemCmd = 0x00_10_00_00,
    MqttCmd = 0x00_20_00_00,
    UartCmd = 0x00_40_00_00,
    UserLogged = 0x00_80_00_00,
}

impl StatusFlag {

    pub(super) const ALL: [Self; 23] = [
        Self::None,
        Self::CheckConfig,
        Self::EnableWifi,
        Self::Ready,
        Self::WifiReady,
        Self::Error,
        Self::Reset,
        Self::NtpError,
        Self::DisbursementZoneRelay0,
        Self::DisbursementZoneRelay1,
        Self::DisbursementZoneRelay2,
        Self::DisbursementZoneRelay3,
        Self::ErrorZoneMaster,
        Self::ErrorZoneRelay0,
        Self::ErrorZoneRelay1,
        Self::ErrorZoneRelay2,
        Self::ErrorZoneRelay3,
        Self::DisbursementForcedStop,
        Self::ErrorZoneSystem,
        Self::SystemCmd,
        Self::MqttCmd,
        Self::UartCmd,
        Self::UserLogged,
    ];
}

impl From<EventBits> for StatusFlag {
    fn from(value: EventBits) -> Self {
        Self::ALL
            .into_iter()
            .find(|flag| *flag as EventBits == value)
            .unwrap_or(Self::None)
    }
}

impl From<StatusFlag> for EventBits {
    fn from(flag: StatusFlag) -> Self {
        flag as EventBits
    }
}

impl From<&Source> for StatusFlag {
    fn from(source: &Source) -> Self {
        use StatusFlag::*;
        match source {
            Source::Mqtt => MqttCmd,
            Source::Uart => UartCmd,
        }
    }
}

impl StatusFlag {
    #[allow(dead_code)]
    pub(in crate::apps) fn as_str(&self) -> Bytes<24> {
        use StatusFlag::*;
        match self {
            None => Bytes::from("None"),
            CheckConfig => Bytes::from("CheckConfig"),
            EnableWifi => Bytes::from("EnableWifi"),
            Ready => Bytes::from("Ready"),
            WifiReady => Bytes::from("WifiReady"),
            Error => Bytes::from("Error"),
            Reset => Bytes::from("Reset"),
            NtpError => Bytes::from("NtpError"),
            DisbursementZoneRelay0 => Bytes::from("DisbursementZoneRelay0"),
            DisbursementZoneRelay1 => Bytes::from("DisbursementZoneRelay1"),
            DisbursementZoneRelay2 => Bytes::from("DisbursementZoneRelay2"),
            DisbursementZoneRelay3 => Bytes::from("DisbursementZoneRelay3"),
            ErrorZoneMaster => Bytes::from("ErrorZoneMaster"),
            ErrorZoneRelay0 => Bytes::from("ErrorZoneRelay0"),
            ErrorZoneRelay1 => Bytes::from("ErrorZoneRelay1"),
            ErrorZoneRelay2 => Bytes::from("ErrorZoneRelay2"),
            ErrorZoneRelay3 => Bytes::from("ErrorZoneRelay3"),
            DisbursementForcedStop => Bytes::from("DisbursementForcedStop"),
            ErrorZoneSystem => Bytes::from("ErrorZoneSystem"),
            SystemCmd => Bytes::from("SystemCmd"),
            MqttCmd => Bytes::from("MqttCmd"),
            UartCmd => Bytes::from("UartCmd"),
            UserLogged => Bytes::from("UserLogged"),
        }
    }

    pub(in crate::apps) fn check_signal(&self, signal: EventBits) -> bool {
        let flag_value: EventBits = (*self).into();
        (signal & flag_value) == flag_value
    }
}

define_signal!(StatusSignal, STATUS_SIGNAL);
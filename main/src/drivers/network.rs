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

use core::ffi::c_void;
use core::fmt::Display;

use osal_rs::utils::{Bytes, Error, Result};

use crate::drivers::plt::lwip::NETWORK_FN;
use crate::traits::network::{IPV6_ADDR_LEN, IpAddress};

#[cfg(feature = "tests")]
pub(super) mod tests;



static mut NTP_SERVER: Bytes<64> = Bytes::new();
static mut NTP_PORT: u16 = 123;
static mut NTP_MSG_LEN: usize = 48;

#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub enum IpType {
    IPv4 = 0,
    IPv6 = 6,
    ANY = 46,
}

/// lwIP `ip4_addr_t`, passed to lwIP as it is: `addr` holds the four octets
/// in network byte order in memory, so on the little endian RP2350
/// 192.168.1.10 is `0x0A01A8C0` (`u32::from_ne_bytes([192, 168, 1, 10])`).
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct IP4Addr {
    pub addr: u32,
}

impl Default for IP4Addr {

    #[inline]
    fn default() -> Self {
        IP4Addr { addr: 0 }
    }
}

impl Display for IP4Addr {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // Memory order is network order: the octets as they are stored
        let bytes = self.addr.to_ne_bytes();
        write!(f, "{}.{}.{}.{}", bytes[0], bytes[1], bytes[2], bytes[3])
    }
}

impl IpAddress for IP4Addr {}

/// Parses `N` octets written as hex digit pairs, `:` separators ignored
/// (e.g. `"c0:a8:01:0a"` or `"c0a8010a"`), first octet first.
/// `InvalidQueueSize` on a wrong digit count, `InvalidType` on a non hex digit.
#[allow(dead_code)]
fn parse_hex_octets<const N: usize>(bytes: &mut Bytes<IPV6_ADDR_LEN>) -> Result<[u8; N]> {
    bytes.replace(b":", b"")?;

    let digits = bytes.as_raw_bytes();
    if digits.len() != 2 * N {
        return Err(Error::InvalidQueueSize);
    }

    let nibble = |digit: u8| -> Result<u8> {
        match digit {
            b'0'..=b'9' => Ok(digit - b'0'),
            b'a'..=b'f' => Ok(digit - b'a' + 10),
            b'A'..=b'F' => Ok(digit - b'A' + 10),
            _ => Err(Error::InvalidType),
        }
    };

    let mut octets = [0u8; N];
    for (octet, pair) in octets.iter_mut().zip(digits.chunks_exact(2)) {
        *octet = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Ok(octets)
}

#[allow(dead_code)]
impl IP4Addr {
    pub fn from_bytes(bytes: &mut Bytes<IPV6_ADDR_LEN>) -> Result<Self> {
        // Memory order is network order, see the type doc
        Ok(IP4Addr { addr: u32::from_ne_bytes(parse_hex_octets(bytes)?) })
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct IP6Addr {
    pub addr: u128,
}

impl Default for IP6Addr {

    #[inline]
    fn default() -> Self {
        IP6Addr { addr: 0 }
    }
}

impl Display for IP6Addr {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let bytes = self.addr.to_be_bytes();
        write!(
            f,
            "{:02X}{:02X}:{:02X}{:02X}:{:02X}{:02X}:{:02X}{:02X}:{:02X}{:02X}:{:02X}{:02X}:{:02X}{:02X}:{:02X}{:02X}",
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
        )
    }
}

impl IpAddress for IP6Addr {}

#[allow(dead_code)]
impl IP6Addr {
    pub fn from_bytes(bytes: &mut Bytes<IPV6_ADDR_LEN>) -> Result<Self> {
        // Same order as `Display`
        Ok(IP6Addr { addr: u128::from_be_bytes(parse_hex_octets(bytes)?) })
    }
}

#[allow(dead_code)]
pub struct Udp(pub *mut c_void);

#[allow(dead_code)]
pub(in crate::drivers) struct NetworkFn {
    pub(in crate::drivers) dhcp_get_ip_address: fn() -> Bytes<IPV6_ADDR_LEN>,
    pub(in crate::drivers) dhcp_get_binary_ip_address: fn() -> u32,
    pub(in crate::drivers) dhcp_supplied_address: fn() -> bool,
    pub(in crate::drivers) dns_resolve_addrress: fn(hostname: &Bytes<64>) -> Result<IP4Addr>,
    pub(in crate::drivers) ntp_request: fn(ipaddr_dest: IP4Addr, port: u16, msg_len: u16) -> Result<i64>,
    pub(in crate::drivers) is_link_up: fn() -> bool,
}

#[allow(dead_code)]
pub struct Network;

#[allow(dead_code)]
impl Network {
    pub fn set_ntp(server: Bytes<64>, port: u16, msg_len: u16) {
        unsafe {
            NTP_SERVER = server;
            NTP_PORT = port;
            NTP_MSG_LEN = msg_len as usize;
        }
    }
    
    #[inline]
    pub fn dhcp_get_ip_address() -> Bytes<IPV6_ADDR_LEN> {
        (NETWORK_FN.dhcp_get_ip_address)()
    }

    #[inline]
    pub fn dhcp_get_binary_ip_address() -> u32 {
        (NETWORK_FN.dhcp_get_binary_ip_address)()
    }

    #[inline]
    pub fn dhcp_supplied_address() -> bool {
        (NETWORK_FN.dhcp_supplied_address)()
    }

    #[inline]
    pub fn dns_resolve_addrress(hostname: &Bytes<64>) -> Result<IP4Addr> {
        (NETWORK_FN.dns_resolve_addrress)(hostname)
    }

    #[inline]
    /// lwIP is built without IPv6, so only an IPv4 destination exists
    pub fn ntp_request(ipaddr_dest: IP4Addr, port: u16, msg_len: u16) -> Result<i64> {
        (NETWORK_FN.ntp_request)(ipaddr_dest, port, msg_len)
    }

    #[inline]
    pub fn is_link_up() -> bool {
        (NETWORK_FN.is_link_up)()
    }



}

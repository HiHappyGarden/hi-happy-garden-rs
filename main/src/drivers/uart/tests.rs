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

//! UART driver tests: the console line settings and the transmit path. The
//! receive listener is left to the parser tests: it can be set only once.

use osal_rs::utils::Result;

use super::{Uart, UartDataBits, UartFlowControl, UartParity, UartStopBits};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::rx_tx::SetTransmit;

const TAG: &str = "UartTests";

/// 115200 8N1, no flow control: what the AT console on the other side expects.
fn test_config() -> Result<()> {
    let uart = Uart::shared();
    test_assert_eq!(uart.config.baudrate, 115_200);
    test_assert!(uart.config.data_bits == UartDataBits::Eight);
    test_assert!(uart.config.stop_bits == UartStopBits::One);
    test_assert!(uart.config.parity == UartParity::None);
    test_assert!(uart.config.flow_control == UartFlowControl::None);
    Ok(())
}

/// Every byte is sent: the count goes back to the AT parser.
fn test_transmit() -> Result<()> {
    let uart = Uart::shared();
    test_assert_eq!(uart.transmit(&[]), 0);
    test_assert_eq!(uart.transmit(b"\r\n"), 2);
    Ok(())
}

pub(in crate::drivers) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_config,
        test_transmit,
    );
}

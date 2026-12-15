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

//! What is wired to the board pins, seen from outside the chip.
//!
//! The firmware owns its pin map (`pico::gpio::GPIO_CONFIGS`) and does not
//! expose the pin numbers; this is the copy the control channel needs to
//! press a button or read a relay. `emulator::tests` drives every pin here
//! and checks the firmware sees it on the expected peripheral, so the two
//! cannot drift apart unnoticed.

/// Front panel button, pull-up, active low
pub(super) const BTN: u32 = 18;

/// Encoder push button, pull-up, active low
pub(super) const ENCODER_BTN: u32 = 19;

/// Encoder phase read as the CCW signal, pull-down
pub(super) const ENCODER_CCW: u32 = 20;

/// Encoder phase read as the CW signal, pull-down
pub(super) const ENCODER_CW: u32 = 21;

/// RGB LED channels, PWM
pub(super) const LED_RED: u32 = 13;
pub(super) const LED_GREEN: u32 = 14;
pub(super) const LED_BLUE: u32 = 15;

/// Valve relays, in zone order
pub(super) const RELAYS: [u32; 4] = [6, 7, 8, 9];

/// Master relay: feeds the valve bus of the zone relays and the master valve
pub(super) const RELAY_MASTER: u32 = 4;

/// Zone output feedback (LTV-814, external 10k pull-up), in zone order:
/// low while the zone output is live
pub(super) const RELAY_FEEDBACK: [u32; 4] = [10, 11, 12, 22];

/// Valve current sense, ADC0
pub(super) const VALVE_CURRENT: u32 = 26;

/// Overcurrent window comparator (LM393, open collector, external 10k
/// pull-up): low on a short
pub(super) const OC_FAULT: u32 = 27;

/// 24 V presence, DC bus through a divider, ADC2
pub(super) const SUPPLY_SENSE: u32 = 28;

/// Shorted high on a board without the shield hardware (no K5, feedback or
/// sense): the relays skip the §7 checks and leave K5 alone. Pull-down: left free
/// (the shield board) it reads low and the checks run
pub(super) const FAULT_BACK_ENABLED: u32 = 5;

/// The LED on the CYW43 radio: WL_GPIO0, not an RP2350 pin
pub(super) const CYW43_LED: u32 = 0;

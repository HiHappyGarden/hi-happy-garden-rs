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


//! GPIO tests on the board pin map: inputs read their idle level, the ADC
//! answers and every configured output accepts writes.
//!
//! Nobody must touch the button or the encoder while these run.

use core::str::FromStr;
use core::time::Duration;

use osal_rs::log_debug;
use osal_rs::os::System;
use osal_rs::utils::{AsSyncStr, Error, OsalRsBool, Result};

use super::Gpio;
use crate::drivers::platform::GpioPeripheral;
use crate::tests::{TestStats, hardware, run_tests, test_assert, test_assert_eq};
use crate::traits::hardware::HardwareFn;

const TAG: &str = "GpioTests";

fn test_buttons_idle() -> Result<()> {
    let gpio = Gpio::shared();
    // Pull-up inputs, active low: released reads 1
    test_assert_eq!(gpio.read(&GpioPeripheral::Btn)?, 1);
    test_assert_eq!(gpio.read(&GpioPeripheral::EncoderBtn)?, 1);
    // Encoder phases rest on either level depending on the detent
    test_assert!(gpio.read(&GpioPeripheral::EncoderCW)? <= 1);
    test_assert!(gpio.read(&GpioPeripheral::EncoderCCW)? <= 1);
    Ok(())
}

fn test_adc_range() -> Result<()> {
    let gpio = Gpio::shared();
    for _ in 0..10 {
        let raw = gpio.read(&GpioPeripheral::InternalTemp)?;
        test_assert!(raw > 0 && raw < 4_096, "ADC out of 12-bit range: {raw}");
    }
    Ok(())
}

fn test_valve_current_adc() -> Result<()> {
    let gpio = Gpio::shared();
    for _ in 0..10 {
        // No current sense on the board yet: GP26 floats, so only the 12-bit
        // range is checked, not a value
        let raw = gpio.read(&GpioPeripheral::ValveCurrent)?;
        test_assert!(raw < 4_096, "ValveCurrent out of 12-bit range: {raw}");
        log_debug!(TAG, "ValveCurrent raw: {raw}");

        // Channel 0 must not stay selected for the next InternalTemp read
        let temp = gpio.read(&GpioPeripheral::InternalTemp)?;
        test_assert!(temp > 0 && temp < 4_096, "InternalTemp after ValveCurrent: {temp}");
    }
    // Analog input: writes are refused
    test_assert_eq!(gpio.write(&GpioPeripheral::ValveCurrent, 1), OsalRsBool::False);
    Ok(())
}

fn test_supply_sense_adc() -> Result<()> {
    let gpio = Gpio::shared();
    for _ in 0..10 {
        // Without the shield GP28 floats: only the 12-bit range is checked
        let raw = gpio.read(&GpioPeripheral::SupplySense)?;
        test_assert!(raw < 4_096, "SupplySense out of 12-bit range: {raw}");
        log_debug!(TAG, "SupplySense raw: {raw}");

        // Channel 2 must not stay selected for the next InternalTemp read
        let temp = gpio.read(&GpioPeripheral::InternalTemp)?;
        test_assert!(temp > 0 && temp < 4_096, "InternalTemp after SupplySense: {temp}");
    }
    // Analog input: writes are refused
    test_assert_eq!(gpio.write(&GpioPeripheral::SupplySense, 1), OsalRsBool::False);
    Ok(())
}

fn test_oc_fault_input() -> Result<()> {
    let gpio = Gpio::shared();
    // No internal pull: the level depends on the shield (pull-up, high at
    // rest) and is undefined without it, so only a valid digital read is checked
    let level = gpio.read(&GpioPeripheral::OcFault)?;
    test_assert!(level <= 1, "OcFault not a digital level: {level}");
    log_debug!(TAG, "OcFault level: {level}");
    // Input: writes are refused
    test_assert_eq!(gpio.write(&GpioPeripheral::OcFault, 0), OsalRsBool::False);
    Ok(())
}

fn test_fault_back_enabled_input() -> Result<()> {
    let gpio = Gpio::shared();
    // Pull-down: low with the relay feedback logic (GP5 free), high on a
    // shield without it (GP5 shorted high), so only a valid digital read is
    // checked
    let level = gpio.read(&GpioPeripheral::FaultBackEnabled)?;
    test_assert!(level <= 1, "FaultBackEnabled not a digital level: {level}");
    log_debug!(TAG, "FaultBackEnabled level: {level}");
    // Input: writes are refused
    test_assert_eq!(gpio.write(&GpioPeripheral::FaultBackEnabled, 1), OsalRsBool::False);
    Ok(())
}

fn test_master_relay() -> Result<()> {
    // Same pulse as the zone relays: with the shield K5 clicks
    let gpio = Gpio::shared();
    test_assert_eq!(gpio.write(&GpioPeripheral::RelayMaster, 1), OsalRsBool::True);
    System::delay_with_to_tick(Duration::from_millis(300));
    test_assert_eq!(gpio.write(&GpioPeripheral::RelayMaster, 0), OsalRsBool::True);
    // Output: it cannot be read back
    test_assert!(gpio.read(&GpioPeripheral::RelayMaster).is_err());
    Ok(())
}

fn test_relay_feedback_inputs() -> Result<()> {
    let gpio = Gpio::shared();
    // No internal pull: high at rest with the shield (external pull-up, all
    // relays open), undefined without it, so only a valid digital read is checked
    for feedback in [GpioPeripheral::RelayFb0, GpioPeripheral::RelayFb1, GpioPeripheral::RelayFb2, GpioPeripheral::RelayFb3] {
        let level = gpio.read(&feedback)?;
        test_assert!(level <= 1, "{feedback:?} not a digital level: {level}");
        log_debug!(TAG, "{feedback:?} level: {level}");
        test_assert_eq!(gpio.write(&feedback, 0), OsalRsBool::False);
    }
    Ok(())
}

fn test_peripheral_names() -> Result<()> {
    use GpioPeripheral::*;
    // Every peripheral of the pin map, plus NoUsed
    let all = [
        NoUsed, EncoderCCW, EncoderCW, EncoderBtn, Btn, LedRed, LedGreen, LedBlue, Cyw43Led, InternalTemp,
        RelayMaster, Relay0, Relay1, Relay2, Relay3, RelayFb0, RelayFb1, RelayFb2, RelayFb3,
        ValveCurrent, OcFault, SupplySense, FaultBackEnabled,
    ];
    for peripheral in all {
        let parsed = GpioPeripheral::from_str(peripheral.as_str());
        test_assert!(matches!(parsed, Ok(p) if p == peripheral), "{peripheral:?} does not parse back from {:?}", peripheral.as_str());
    }
    test_assert!(GpioPeripheral::from_str("Nope").is_err());
    Ok(())
}

fn test_temperature() -> Result<()> {
    let temperature = hardware().get_temperature();
    log_debug!(TAG, "chip temperature: {temperature:.1} C");
    test_assert!(temperature > 0.0 && temperature < 85.0, "implausible chip temperature: {temperature}");
    Ok(())
}

fn test_temperature_conversion() -> Result<()> {
    // 0.706 V is 27 C by the RP2350 datasheet formula
    let raw_27c = (0.706f32 / 3.3f32 * 4_096f32) as u32;
    let temperature = <crate::drivers::platform::Hardware as HardwareFn>::temperature_conversion(raw_27c);
    test_assert!((temperature - 27.0).abs() < 1.0, "27 C converted to {temperature}");
    Ok(())
}

fn test_wrong_io_type() -> Result<()> {
    let gpio = Gpio::shared();
    // Writes on inputs and reads on outputs are refused, not forwarded to the pin
    test_assert_eq!(gpio.write(&GpioPeripheral::Btn, 1), OsalRsBool::False);
    test_assert!(matches!(gpio.read(&GpioPeripheral::LedRed), Err(Error::InvalidType)));
    test_assert_eq!(gpio.set_pwm(&GpioPeripheral::Relay0, 10), OsalRsBool::False);
    // NoUsed has no entry in the pin map
    test_assert!(matches!(gpio.read(&GpioPeripheral::NoUsed), Err(Error::NotFound)));
    test_assert_eq!(gpio.write(&GpioPeripheral::NoUsed, 1), OsalRsBool::False);
    Ok(())
}

fn test_rgb_led_pwm() -> Result<()> {
    let gpio = Gpio::shared();
    let leds = [GpioPeripheral::LedRed, GpioPeripheral::LedGreen, GpioPeripheral::LedBlue];
    for led in leds {
        test_assert_eq!(gpio.set_pwm(&led, 255), OsalRsBool::True);
        System::delay_with_to_tick(Duration::from_millis(150));
        test_assert_eq!(gpio.set_pwm(&led, 0), OsalRsBool::True);
    }
    Ok(())
}

fn test_cyw43_led() -> Result<()> {
    let gpio = Gpio::shared();
    test_assert_eq!(gpio.write(&GpioPeripheral::Cyw43Led, 1), OsalRsBool::True);
    System::delay_with_to_tick(Duration::from_millis(150));
    test_assert_eq!(gpio.write(&GpioPeripheral::Cyw43Led, 0), OsalRsBool::True);
    Ok(())
}

pub(crate) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_buttons_idle,
        test_adc_range,
        test_valve_current_adc,
        test_supply_sense_adc,
        test_oc_fault_input,
        test_fault_back_enabled_input,
        test_master_relay,
        test_relay_feedback_inputs,
        test_peripheral_names,
        test_temperature_conversion,
        test_temperature,
        test_wrong_io_type,
        test_rgb_led_pwm,
        test_cyw43_led,
    );
}

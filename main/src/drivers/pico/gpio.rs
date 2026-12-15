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

use core::str::FromStr;

use alloc::str;

use osal_rs::utils::{AsSyncStr, Error, OsalRsBool, Ptr, Result};

use crate::drivers::gpio::GpioConfigs;
use crate::drivers::pico::ffi::{GPIO_IN, GPIO_OUT, gpio_function_type, hhg_adc_init, hhg_adc_read, hhg_adc_set_temp_sensor_enabled, hhg_cyw43_arch_gpio_get, hhg_cyw43_arch_gpio_put, hhg_gpio_get, hhg_gpio_init, hhg_gpio_pull_down, hhg_gpio_pull_up, hhg_gpio_put, hhg_gpio_set_dir, hhg_gpio_set_function, hhg_gpio_set_irq_enabled, hhg_gpio_set_irq_enabled_with_callback, hhg_pwm_config_set_clkdiv, hhg_pwm_config_set_wrap, hhg_pwm_get_default_config, hhg_pwm_gpio_to_slice_num, hhg_pwm_init, hhg_pwm_set_gpio_level, hhg_adc_gpio_init, hhg_adc_select_input};
use crate::drivers::gpio::{GpioFn, GpioConfig, GpioInputType, InterruptCallback, InterruptConfig, InterruptType::{self, *}, GpioType};
use GpioPeripheral::*;

pub(crate) const GPIO_CONFIG_SIZE: usize = 22;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum GpioPeripheral {
    NoUsed,
    EncoderCCW,
    EncoderCW,
    EncoderBtn,
    Btn,
    LedRed,
    LedGreen,
    LedBlue,
    Cyw43Led,
    InternalTemp,
    RelayMaster,
    Relay0,
    Relay1,
    Relay2,
    Relay3,
    RelayFb0,
    RelayFb1,
    RelayFb2,
    RelayFb3,
    ValveCurrent,
    OcFault,
    SupplySense,
    FaultBackEnabled
}
 
impl AsSyncStr for GpioPeripheral {
    fn as_str(&self) -> &str {
        match self {
            NoUsed => "NoUsed",
            EncoderCCW => "EncoderCCw",
            EncoderCW => "EncoderCW",
            EncoderBtn => "EncoderBtn",
            Btn => "Btn",
            LedRed => "LedRed",
            LedGreen => "LedGreen",
            LedBlue => "LedBlue",
            Cyw43Led => "Cyw43Led",
            InternalTemp => "InternalTemp",
            RelayMaster => "RelayMaster",
            Relay0 => "Relay1",
            Relay1 => "Relay2",
            Relay2 => "Relay3",
            Relay3 => "Relay4",
            RelayFb0 => "RelayFeedBack1",
            RelayFb1 => "RelayFeedBack2",
            RelayFb2 => "RelayFeedBack3",
            RelayFb3 => "RelayFeedBack4",
            ValveCurrent => "ValveCurrent",
            OcFault => "OcFault",
            SupplySense => "SupplySense",
            FaultBackEnabled => "FaultBackEnabled"
        }
    }
}

impl FromStr for GpioPeripheral {
    type Err = Error<'static>;

    fn from_str(s: &str) -> core::result::Result<Self, Self::Err> {
        match s {
            "NoUsed" => Ok(NoUsed),
            "EncoderCCw" => Ok(EncoderCCW),
            "EncoderCW" => Ok(EncoderCW),
            "EncoderBtn" => Ok(EncoderBtn),
            "Btn" => Ok(Btn),
            "LedRed" => Ok(LedRed),
            "LedGreen" => Ok(LedGreen),
            "LedBlue" => Ok(LedBlue),
            "Cyw43Led" => Ok(Cyw43Led),
            "InternalTemp" => Ok(InternalTemp),
            "RelayMaster" => Ok(RelayMaster),
            "Relay1" => Ok(Relay0),
            "Relay2" => Ok(Relay1),
            "Relay3" => Ok(Relay2),
            "Relay4" => Ok(Relay3),
            "RelayFeedBack1" => Ok(RelayFb0),
            "RelayFeedBack2" => Ok(RelayFb1),
            "RelayFeedBack3" => Ok(RelayFb2),
            "RelayFeedBack4" => Ok(RelayFb3),
            "ValveCurrent" => Ok(ValveCurrent),
            "OcFault" => Ok(OcFault),
            "SupplySense" => Ok(SupplySense),
            "FaultBackEnabled" => Ok(FaultBackEnabled),
            _ => Err(Error::NotFound)
        }
    }
}

 
pub(in crate::drivers) static mut GPIO_CONFIGS: GpioConfigs<'static, GPIO_CONFIG_SIZE> = GpioConfigs::new_with_array([
        Some(GpioConfig::new(&EncoderCCW, GpioType::Input(None, 20, GpioInputType::PullDown, 0))),
        Some(GpioConfig::new(&EncoderCW, GpioType::Input(None, 21, GpioInputType::PullDown, 0))),
        Some(GpioConfig::new(&EncoderBtn, GpioType::Input(None, 19, GpioInputType::PullUp, 0))),
        Some(GpioConfig::new(&Btn, GpioType::Input(None, 18, GpioInputType::PullUp, 0))),
        Some(GpioConfig::new(&LedRed, GpioType::OutputPWM(None, 13, 0))),
        Some(GpioConfig::new(&LedGreen, GpioType::OutputPWM(None, 14, 0))),
        Some(GpioConfig::new(&LedBlue, GpioType::OutputPWM(None, 15, 0))),
        Some(GpioConfig::new(&Cyw43Led, GpioType::Output(None, 0, 0))),
        Some(GpioConfig::new(&InternalTemp, GpioType::InputAnalog(None, 0, 4, 0))),
        Some(GpioConfig::new(&RelayMaster, GpioType::Output(None, 4, 0))),
        Some(GpioConfig::new(&Relay0, GpioType::Output(None, 6, 0))),
        Some(GpioConfig::new(&Relay1, GpioType::Output(None, 7, 0))),
        Some(GpioConfig::new(&Relay2, GpioType::Output(None, 8, 0))),
        Some(GpioConfig::new(&Relay3, GpioType::Output(None, 9, 0))),
        Some(GpioConfig::new(&RelayFb0, GpioType::Input(None, 10, GpioInputType::NoPull, 0))),
        Some(GpioConfig::new(&RelayFb1, GpioType::Input(None, 11, GpioInputType::NoPull, 0))),
        Some(GpioConfig::new(&RelayFb2, GpioType::Input(None, 12, GpioInputType::NoPull, 0))),
        Some(GpioConfig::new(&RelayFb3, GpioType::Input(None, 22, GpioInputType::NoPull, 0))),
        Some(GpioConfig::new(&ValveCurrent, GpioType::InputAnalog(None, 26, 0, 0))),
        Some(GpioConfig::new(&OcFault, GpioType::Input(None, 27, GpioInputType::NoPull, 0))),
        Some(GpioConfig::new(&SupplySense, GpioType::InputAnalog(None, 28, 2, 0))),
        Some(GpioConfig::new(&FaultBackEnabled, GpioType::Input(None, 5, GpioInputType::PullDown, 0))),
]);


pub(in crate::drivers) const GPIO_FN : GpioFn = GpioFn {
    init: Some(init),
    input: Some(input),
    input_analog: Some(input_analog),
    output: Some(output),
    output_pwm: Some(output_pwm),
    peripheral: None,
    deinit: None,
    read: Some(read),
    write: Some(write),
    set_pwm: Some(set_pwm),
    set_interrupt: Some(set_interrupt),
    enable_interrupt: Some(enable_interrupt)
};

fn init() -> Result<()> {

    unsafe {
        hhg_adc_init();
        hhg_adc_set_temp_sensor_enabled(true);
    }

    Ok(())
}

fn input(_: &GpioConfig, _: Option<Ptr>, pin: u32, input_type: GpioInputType, default_value: u32) -> Result<()> {

    unsafe {
        hhg_gpio_init(pin);   
        hhg_gpio_set_dir(pin, GPIO_IN);

        use GpioInputType::*;
        match input_type {
            NoPull => (),
            PullUp => hhg_gpio_pull_up(pin),
            PullDown => hhg_gpio_pull_down(pin),
        }

        hhg_gpio_put(pin, default_value != 0);
    }

    Ok(())
}

fn input_analog(config: &GpioConfig, _base: Option<Ptr>, pin: u32, _channel: u32, _rank: u32) -> Result<()> {
    if config.get_name() == InternalTemp.as_str() {
        return Ok(());
    }
    if unsafe { hhg_adc_gpio_init(pin) } { 
        Ok(()) 
    } else { 
        Err(Error::InvalidType) 
    }
}

fn output(config: &GpioConfig, _: Option<Ptr>, pin: u32, default_value: u32) -> Result<()> {

    if config.get_name() == Cyw43Led.as_str() {
        
        unsafe {
            hhg_cyw43_arch_gpio_put(pin, default_value != 0);
        }
        
    } else {
        unsafe {
            hhg_gpio_init(pin);   
            hhg_gpio_set_dir(pin, GPIO_OUT);
            hhg_gpio_put(pin, default_value != 0);
        }
    }



    Ok(())
}


fn output_pwm(config: &GpioConfig, ptr: Option<Ptr>, pin: u32, default_value: u32) -> Result<()> {

    unsafe {
        hhg_gpio_set_function(pin, gpio_function_type::GPIO_FUNC_PWM as u32);
        let slice_num = hhg_pwm_gpio_to_slice_num(pin);
        let mut pwm_config = hhg_pwm_get_default_config();
        hhg_pwm_config_set_clkdiv(&mut pwm_config, 1.0);
        hhg_pwm_config_set_wrap(&mut pwm_config, 255); 
        hhg_pwm_init(slice_num, &mut pwm_config, true);

        set_pwm(config, ptr, pin, default_value);
    }

    Ok(())
}

fn read(config: &GpioConfig, _: Option<Ptr>, input: u32) -> Result<u32> {
    match config.get_io_type() {
        GpioType::InputAnalog(..) => unsafe {
            hhg_adc_select_input(input);
            Ok(hhg_adc_read() as u32)
        },
        _ if config.get_name() == Cyw43Led.as_str() =>
            Ok(unsafe { hhg_cyw43_arch_gpio_get(input) } as u32),
        _ => Ok(unsafe { hhg_gpio_get(input) } as u32),
    }
}

fn write(config: &GpioConfig, _: Option<Ptr>, pin: u32, state: u32) -> OsalRsBool {
    if config.get_name() == Cyw43Led.as_str() {
        unsafe {
            hhg_cyw43_arch_gpio_put(pin, state != 0);
        }
    } else {
        unsafe {
            hhg_gpio_put(pin, state != 0);
        }
    }
    OsalRsBool::True
}

fn set_pwm(_: &GpioConfig, _: Option<Ptr>, pin: u32, value: u32) -> OsalRsBool {
    unsafe {
        let corrected = (value as u32 * value as u32) / 255; // gamma ~2.0, senza float
        hhg_pwm_set_gpio_level(pin, corrected as u16);
    }
    OsalRsBool::True
}

fn set_interrupt(_: &GpioConfig, _: Option<Ptr>, pin: u32, irq_type: InterruptType, callback: InterruptCallback, enable: bool) -> OsalRsBool { 
    use super::ffi::gpio_irq_level::*;
    unsafe {
        match &irq_type {
            RisingEdge => hhg_gpio_set_irq_enabled_with_callback(pin, GPIO_IRQ_EDGE_RISE as u32, enable, callback),
            FallingEdge => hhg_gpio_set_irq_enabled_with_callback(pin, GPIO_IRQ_EDGE_FALL as u32, enable, callback),
            BothEdge => hhg_gpio_set_irq_enabled_with_callback(pin, GPIO_IRQ_EDGE_RISE as u32 | GPIO_IRQ_EDGE_FALL as u32, enable, callback),
            HighLevel => hhg_gpio_set_irq_enabled_with_callback(pin, GPIO_IRQ_LEVEL_HIGH as u32, enable, callback),
            LowLevel => hhg_gpio_set_irq_enabled_with_callback(pin, GPIO_IRQ_LEVEL_LOW as u32, enable, callback),
        }
    }
    OsalRsBool::True
}

fn enable_interrupt(config: &GpioConfig, _: Option<Ptr>, pin: u32, enable: bool) -> OsalRsBool {
    use super::ffi::gpio_irq_level::*;

    let InterruptConfig{irq_type, ..}  = if let Some(irq_config) = &config.irq {
        irq_config.clone()
    } else {
        return OsalRsBool::False
    };

    unsafe {
        match &irq_type {
            RisingEdge => hhg_gpio_set_irq_enabled(pin, GPIO_IRQ_EDGE_RISE as u32, enable),
            FallingEdge => hhg_gpio_set_irq_enabled(pin, GPIO_IRQ_EDGE_FALL as u32, enable),
            BothEdge => hhg_gpio_set_irq_enabled(pin, GPIO_IRQ_EDGE_RISE as u32 | GPIO_IRQ_EDGE_FALL as u32, enable),
            HighLevel => hhg_gpio_set_irq_enabled(pin, GPIO_IRQ_LEVEL_HIGH as u32, enable),
            LowLevel => hhg_gpio_set_irq_enabled(pin, GPIO_IRQ_LEVEL_LOW as u32, enable),
        }
    }
    OsalRsBool::True
}
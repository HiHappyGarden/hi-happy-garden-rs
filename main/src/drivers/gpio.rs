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
 
 #![allow(dead_code)]

#[cfg(feature = "tests")]
pub(super) mod tests;

use core::any::Any; 
use core::ops::{Index, IndexMut};

use alloc::str;
use alloc::sync::Arc;

use osal_rs::os::RawMutex;
use osal_rs::os::RawMutexGuard;
use osal_rs::{log_info, log_warning};
use osal_rs::utils::{AsSyncStr, Error, OnceBox, OsalRsBool, Ptr, Result};


use crate::traits::state::{Deinitializable, Initializable};
use crate::drivers::platform::{GPIO_CONFIG_SIZE, GPIO_CONFIGS, GPIO_FN};

const APP_TAG: &str = "GPIO";

//// Interrupt Configuration ////

pub(in crate::drivers) type InterruptCallback = extern "C" fn();

#[derive(Clone, PartialEq, Eq, Debug)]
pub(in crate::drivers) enum InterruptType
{
	RisingEdge,
	FallingEdge,
	BothEdge,
	HighLevel,
	LowLevel,
}

//// GPIO ////

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::drivers) enum GpioInputType
{
	NoPull,
	PullUp,
	PullDown
}

#[derive(Clone, Debug)]
pub(in crate::drivers) struct InterruptConfig {
    pub(in crate::drivers) irq_type: InterruptType,
    pub(in crate::drivers) enable: bool,
    pub(in crate::drivers) callback: InterruptCallback,
}

impl InterruptConfig {
    pub(in crate::drivers) const fn new(
        irq_type: InterruptType,
        enable: bool,
        callback: InterruptCallback,
    ) -> Self {
        Self {
            irq_type,
            enable,
            callback,
        }
    }   
}

pub(in crate::drivers) type GpioPeripheralData = Arc<dyn Any + Send + Sync>;

#[derive(Clone, Debug)]
pub(in crate::drivers) enum GpioType {
    NotInitialized,
    Input(Option<Ptr>, u32, GpioInputType, u32), //base, pin, gpioInputType, default value
    InputAnalog(Option<Ptr>, u32, u32, u32), //base, pin, channel, rank
    Output(Option<Ptr>, u32, u32), //base, pin, default value
    OutputPWM(Option<Ptr>, u32, u32), //base, pin, default value
    Peripheral(Option<Ptr>, u32, GpioPeripheralData) //base, pin, peripheral data
}



enum GpioNameEmpty { Empty }

impl AsSyncStr for GpioNameEmpty {
    fn as_str(&self) -> &str {
        ""
    }
}


#[derive(Clone)]
pub(in crate::drivers) struct GpioFn {
    pub(in crate::drivers) init: Option<fn() -> Result<()>>,
    pub(in crate::drivers) input: Option<fn(&GpioConfig, Option<Ptr>, u32, GpioInputType, u32) -> Result<()>>,
    pub(in crate::drivers) input_analog: Option<fn(&GpioConfig, Option<Ptr>, u32, u32, u32) -> Result<()>>,
    pub(in crate::drivers) output: Option<fn(&GpioConfig, Option<Ptr>, u32, u32) -> Result<()>>,
    pub(in crate::drivers) output_pwm: Option<fn(&GpioConfig, Option<Ptr>, u32, u32) -> Result<()>>,
    pub(in crate::drivers) peripheral: Option<fn(&GpioConfig, Option<Ptr>, u32, GpioPeripheralData) -> Result<()>>,
    pub(in crate::drivers) deinit: Option<fn() -> Result<()>>,
    pub(in crate::drivers) read: Option<fn(&GpioConfig, Option<Ptr>, u32) -> Result<u32>>,
    pub(in crate::drivers) write: Option<fn(&GpioConfig, Option<Ptr>, u32, u32) -> OsalRsBool>,
    pub(in crate::drivers) set_pwm: Option<fn(&GpioConfig, Option<Ptr>, u32, u32) -> OsalRsBool>,
    pub(in crate::drivers) set_interrupt: Option<fn(&GpioConfig, Option<Ptr>, u32, InterruptType, InterruptCallback, bool) -> OsalRsBool>,
    pub(in crate::drivers) enable_interrupt: Option<fn(&GpioConfig, Option<Ptr>, u32, bool) -> OsalRsBool>,
}

unsafe impl Send for GpioFn {}
unsafe impl Sync for GpioFn {}

// Single mutex shared by every Gpio instance: it protects the global
// GPIO_CONFIGS, so a per-instance mutex would not provide mutual exclusion.
static MUTEX: OnceBox<RawMutex> = OnceBox::new();

pub(in crate::drivers) struct Gpio<const GPIO_CONFIG_SIZE: usize> {
    configs: &'static mut GpioConfigs<'static, GPIO_CONFIG_SIZE>,
}

unsafe impl<const GPIO_CONFIG_SIZE: usize> Send for Gpio<GPIO_CONFIG_SIZE> {}
unsafe impl<const GPIO_CONFIG_SIZE: usize> Sync for Gpio<GPIO_CONFIG_SIZE> {}


impl<const GPIO_CONFIG_SIZE: usize> Initializable for Gpio<GPIO_CONFIG_SIZE> {
    fn init(&mut self) -> Result<()> {
        
        log_info!(APP_TAG, "Init GPIO");

        let _lock = RawMutexGuard::acquire(MUTEX.get().unwrap())?;

        if let Some(init) = &GPIO_FN.init {
            init()?;
        }

        for i in 0..=self.configs.idx() {

            match self.configs[i] {

                Some(ref config) => {

                    match &config.get_io_type() {
                        GpioType::NotInitialized => log_info!(APP_TAG, "Not Initialized:{}", config.get_name()),
                        GpioType::Input(base, pin, input_type, default_value) => 
                            
                            if let Some(input) = &GPIO_FN.input {
                                log_info!(APP_TAG, "Input:{}", config.get_name());

                                input(&config, *base, *pin, *input_type, *default_value)?;

                            } else {
                                log_warning!(APP_TAG, "Input function not defined for: {}", config.get_name());
                            }
                        ,

                        GpioType::InputAnalog(base, pin, channel, ranck) => 
                            
                            if let Some(input_analog) = &GPIO_FN.input_analog {
                                log_info!(APP_TAG, "Input Analog:{}", config.get_name());
                                input_analog(&config, *base, *pin, *channel, *ranck)?;
                            } else {
                                log_warning!(APP_TAG, "Input Analog function not defined for: {}", config.get_name());
                            }

                        ,
                        
                        GpioType::Output(base, pin, default_value) => 
    
                            if let Some(output) = &GPIO_FN.output {
                                log_info!(APP_TAG, "Output:{}", config.get_name());
                                output(&config, *base, *pin, *default_value)?;
                            } else {
                                log_warning!(APP_TAG, "Output function not defined for: {}", config.get_name());
                            }
                        ,
                    
                        GpioType::OutputPWM(base, pin, default_value) => 
                            
                            if let Some(output_pwm) = &GPIO_FN.output_pwm {
                                log_info!(APP_TAG, "Output PWM:{}", config.get_name());
                                output_pwm(&config, *base, *pin, *default_value)?;
                            } else {
                                log_warning!(APP_TAG, "Output PWM function not defined for: {}", config.get_name());
                            }
                        ,

                        GpioType::Peripheral(base, pin, peripheral_data) =>

                            if let Some(peripheral) = &GPIO_FN.peripheral {
                                log_info!(APP_TAG, "Peripheral:{}", config.get_name());
                                peripheral(&config, *base, *pin, peripheral_data.clone())?;
                            } else {
                                log_warning!(APP_TAG, "Peripheral function not defined for: {}", config.get_name());
                            }
                        
                    
                    }
                
                },
                None => return Err(Error::NotFound)
                
            }
        }

        Ok(())
    }
}

impl<const GPIO_CONFIG_SIZE: usize> Deinitializable for Gpio<GPIO_CONFIG_SIZE> {

    fn deinit(&mut self) -> Result<()> {

        let _lock = RawMutexGuard::acquire(MUTEX.get().unwrap())?;

        if let Some(deinit) = &GPIO_FN.deinit {
            deinit()?;
        } else {
            log_warning!(APP_TAG, "Deinit function not defined");
        } 
        Ok(())
    }
}



impl Gpio<{GPIO_CONFIG_SIZE}> {
    pub(in crate::drivers) fn shared() -> Self {

        // First call happens during single-threaded hardware init,
        // before any other task can contend on the mutex creation.
        MUTEX.get_or_try_init(RawMutex::new).expect("Failed to create GPIO mutex");

        Self {
            configs:  unsafe { &mut *(&raw mut GPIO_CONFIGS ) },
        }
    }
}

impl<const GPIO_CONFIG_SIZE: usize> Gpio<GPIO_CONFIG_SIZE> {


    pub(in crate::drivers) fn write(&self, name: &dyn AsSyncStr, state: u32) -> OsalRsBool {
        let Ok(_lock) = RawMutexGuard::acquire(MUTEX.get().unwrap()) else {
            return OsalRsBool::False;
        };

        if let Some(config) = &self.configs[name] {
            match &config.get_io_type() {
                GpioType::Output(base, pin, _) =>

                    match &GPIO_FN.write {
                        Some(write) => write(&config, *base, *pin, state),
                        None => OsalRsBool::False,
                    }

                ,
                _ => OsalRsBool::False,
            }
        } else {
            OsalRsBool::False
        }

    }

    /// As [`Gpio::write`], for an interrupt handler: the driver mutex is not
    /// taken, as a FreeRTOS mutex cannot be taken from an ISR and the task
    /// the ISR preempted may be holding it.
    ///
    /// Sound only for an `Output` whose platform `write` is a plain register
    /// write (on the Pico every pin but `Cyw43Led`, which goes through the
    /// CYW43 driver), and only after `Gpio::init`: the config table is read
    /// unlocked, which holds as name and type of an entry never change
    /// after init.
    pub(in crate::drivers) fn write_from_isr(&self, name: &dyn AsSyncStr, state: u32) -> OsalRsBool {
        match &self.configs[name] {
            Some(config) => match (&config.get_io_type(), &GPIO_FN.write) {
                (GpioType::Output(base, pin, _), Some(write)) => write(config, *base, *pin, state),
                _ => OsalRsBool::False,
            },
            None => OsalRsBool::False,
        }
    }

    pub(in crate::drivers) fn read(&self, name: &dyn AsSyncStr) -> Result<u32> {
        let _lock = RawMutexGuard::acquire(MUTEX.get().unwrap())?;

        if let Some(config) = &self.configs[name] {
            match &config.get_io_type() {
                GpioType::Input(base, pin, _, _) => {
                    if let Some(read) = &GPIO_FN.read {
                        read(&config, *base, *pin).map_err(|_| Error::Unhandled("GPIO Read Error"))
                    } else {
                        Err(Error::NotFound)
                    }
                }
                GpioType::InputAnalog(base, _, channel, _) => {
                    if let Some(read) = &GPIO_FN.read {
                        read(&config, *base, *channel).map_err(|_| Error::Unhandled("GPIO Read Error"))
                    } else {
                        Err(Error::NotFound)
                    }
                }
                _ => Err(Error::InvalidType),
            }
        } else {
            Err(Error::NotFound)
        }

    }

    pub(in crate::drivers) fn set_pwm(&self, name: &dyn AsSyncStr, pwm_duty_cycle: u16) -> OsalRsBool {
        let Ok(_lock) = RawMutexGuard::acquire(MUTEX.get().unwrap()) else {
            return OsalRsBool::False;
        };

        if let Some(config) = &self.configs[name] {

            match &config.get_io_type() {
                GpioType::OutputPWM(base, pin,_) =>
                    if let Some(set_pwm) = &GPIO_FN.set_pwm {
                        set_pwm(&config, *base, *pin, pwm_duty_cycle as u32)
                    } else {
                        OsalRsBool::False
                    }
                ,
                _ => OsalRsBool::False,
            }
        } else {
            OsalRsBool::False
        }

    }

    pub(in crate::drivers) fn set_interrupt(
        &mut self, 
        name: &dyn AsSyncStr,
        irq_type: InterruptType,
        enable: bool,
        callback: InterruptCallback
    ) -> OsalRsBool {

        let Ok(_lock) = RawMutexGuard::acquire(MUTEX.get().unwrap()) else {
            return OsalRsBool::False;
        };

        if let Some(config) = &mut self.configs[name] {
            match &config.get_io_type() {
                GpioType::Input(base, pin, _, _) => {

                    let ret = if let Some(set_interrupt) = &GPIO_FN.set_interrupt {
                        log_info!(APP_TAG, "Interrupt:{} type:{:?} enabled:{enable}", name.as_str(), irq_type);
                        set_interrupt(&config, *base, *pin, irq_type.clone(), callback, enable)
                    } else {
                        OsalRsBool::False
                    };

                    if ret == OsalRsBool::False {
                        ret
                    } else {
                        config.irq = Some(InterruptConfig::new(irq_type, enable, callback));
                        OsalRsBool::True
                    }
                },
                _ => OsalRsBool::False,
            }
        } else {
            OsalRsBool::False
        }

    }

    pub(in crate::drivers) fn enable_interrupt(&mut self, name: &dyn AsSyncStr, enable: bool) -> OsalRsBool {
        let Ok(_lock) = RawMutexGuard::acquire(MUTEX.get().unwrap()) else {
            return OsalRsBool::False;
        };

        if let Some(config) = &mut self.configs[name] {
            match &config.get_io_type() {
                GpioType::Input(base, pin, _, _) => {

                    let config_clone = config.clone();
                    match &mut config.irq {
                        Some(irq) => {

                            log_info!(APP_TAG, "Interrupt: {} enabled:{enable}", name.as_str());

                            let ret = if let Some(enable_interrupt) = &GPIO_FN.enable_interrupt {
                                enable_interrupt(&config_clone, *base, *pin, enable)
                            } else {
                                OsalRsBool::False
                            };

                            if ret == OsalRsBool::False {
                                ret
                            } else {
                                irq.enable = enable;
                                OsalRsBool::True
                            }
                        }
                        None => OsalRsBool::False,
                    }


                },
                _ => OsalRsBool::False,
            }
        } else {
            OsalRsBool::False
        }

    }
}


// //// GPIO Configuration ////

#[derive(Clone)]
pub(in crate::drivers) struct GpioConfig<'a> {
    name : &'a dyn AsSyncStr,
    io_type: GpioType,
    pub(in crate::drivers) irq: Option<InterruptConfig>,
} 

unsafe impl Sync for GpioConfig<'_> {}
unsafe impl Send for GpioConfig<'_> {}


impl PartialEq for GpioConfig<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.name.as_str() == other.name.as_str()
    }
}

impl Default for GpioConfig<'_> {
    fn default() -> Self {
        Self { 
            name: &GpioNameEmpty::Empty, 
            io_type: GpioType::NotInitialized, 
            irq: None,        
        }
    }
}

impl<'a> GpioConfig<'a> {
    
    pub(in crate::drivers) const fn new (
        name : &'a dyn AsSyncStr,
        io_type: GpioType,
    ) -> Self {

        Self {
            name: name,
            io_type,
            irq: None
        }
    }

    #[inline]
    pub(in crate::drivers) fn get_io_type(&self) -> GpioType {
        self.io_type.clone()
    }

    #[inline]
    pub(in crate::drivers) fn get_name(&self) -> &str {
        self.name.as_str()
    }
}

//// GPIO Configuration Constainer ////

#[derive(Clone)]
pub(in crate::drivers) struct GpioConfigs<'a, const GPIO_CONFIG_SIZE: usize> {
    array: [Option<GpioConfig<'a>>; GPIO_CONFIG_SIZE],
    index: isize,
}

impl<'a, const GPIO_CONFIG_SIZE: usize> Index<&dyn AsSyncStr> for GpioConfigs<'a, GPIO_CONFIG_SIZE> {
    type Output = Option<GpioConfig<'a>>;

    fn index(&self, name: &dyn AsSyncStr) -> &Self::Output {
        
        self.array.iter()
            .find(|it| {
                if let Some(config) = it {
                    config.name.as_str() == name.as_str()
                } else {
                    false
                }
            })
            .unwrap_or(&None)
    }
}

impl<'a, const GPIO_CONFIG_SIZE: usize> Index<usize> for GpioConfigs<'a, GPIO_CONFIG_SIZE> {
    type Output = Option<GpioConfig<'a>>;

    fn index(&self, idx: usize) -> &Self::Output {
        if idx > self.index as usize {
            return &None;
        }
        
        &self.array[idx]
    }
}

impl<'a, const GPIO_CONFIG_SIZE: usize> IndexMut<&dyn AsSyncStr> for GpioConfigs<'a, GPIO_CONFIG_SIZE> {

    fn index_mut(&mut self, name: &dyn AsSyncStr) -> &mut Self::Output {
        
        let mut index_find = -1isize;

        for (idx, it ) in &mut self.array.iter().enumerate() {
            if let Some(config) = it {
                if config.name.as_str() == name.as_str() {
                    index_find = idx as isize;  
                }
            }
        }
        
        if index_find > -1 {
            &mut self.array[index_find as usize]
        } else {
            let ret = &mut self.array[self.index as usize];
            self.index += 1;
            ret
        }
    }
}


impl<'a, const GPIO_CONFIG_SIZE: usize> GpioConfigs<'a, GPIO_CONFIG_SIZE> {

    pub(in crate::drivers) const fn new() -> Self {
        Self{
            array: [const { None }; GPIO_CONFIG_SIZE],
            index: 0,
        }
    }

    pub(in crate::drivers) const fn new_with_array(array: [Option<GpioConfig<'a>>; GPIO_CONFIG_SIZE]) -> Self {
        let index = array.len();
        let index = if index > GPIO_CONFIG_SIZE { GPIO_CONFIG_SIZE } else { index };
        let index = index as isize - 1;

        Self{
            array,
            index,
        }
    }

    pub(in crate::drivers) fn push(&mut self, config: GpioConfig<'a>) -> Result<&'a str> {

        if self.index >= GPIO_CONFIG_SIZE as isize {
            return Err(Error::OutOfIndex)
        }

        for (i, it) in self.array.iter().enumerate() {
            if let Some(c) = it {
                if c.name.as_str() == config.name.as_str() {
                     self.array[i] = Some(config.clone());
                     return Ok(config.name.as_str())
                }
            }
        }

        self.array[self.index as usize] = Some(config.clone());
        self.index += 1;
        

        Ok(config.name.as_str())
    }


    #[inline]
    pub(in crate::drivers) fn idx(&self) -> usize {
        if self.index < 0 {
            0usize
        } else {    
            self.index as usize
        }
    }
}


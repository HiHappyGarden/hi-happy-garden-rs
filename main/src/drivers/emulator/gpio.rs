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

//! GPIO, PWM and ADC of the RP2350, plus the CYW43 wireless GPIOs.
//!
//! Twin of `src/pico/hhg-gpio-wrapper.c`. Nothing is wired to the pins, so an
//! input reads its pull unless a test or a developer drives it with
//! [`drive_input`], which also raises the configured interrupts. The ADC
//! pins read mid-scale unless a voltage is put on them with [`drive_adc`].
//!
//! The valve side of the shield is the [`shield`] model: on every relay
//! output or supply change it sets the zone feedback and `OcFault` pins, and
//! it gives the valve current reading. A zone output is live only with its
//! relay and the master relay both closed and the 24 V present, and the
//! LTV-814 then pulls its feedback low. The supply sense reads the nominal
//! DC bus unless a voltage is put on it.

use core::ffi::c_uint;
use core::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use crate::drivers::pico::ffi::gpio_function_type::{GPIO_FUNC_NULL, GPIO_FUNC_SIO};
use crate::drivers::pico::ffi::pwm_config;

use super::shield::{self, Outputs};
use super::{board, lock};

/// RP2350B pin count
const GPIO_COUNT: usize = 48;

// pico-sdk `gpio_irq_level` bits
const GPIO_IRQ_LEVEL_LOW: u32 = 0x1;
const GPIO_IRQ_LEVEL_HIGH: u32 = 0x2;
const GPIO_IRQ_EDGE_FALL: u32 = 0x4;
const GPIO_IRQ_EDGE_RISE: u32 = 0x8;

/// ADC channel of the internal temperature sensor
const ADC_TEMP_CHANNEL: u32 = 4;

/// 0.706 V on the 3.3 V / 12 bit ADC: 27 C by the RP2350 datasheet formula
const ADC_TEMP_27C: u16 = 876;

/// A floating ADC pin reads mid-scale
const ADC_FLOATING: u16 = 2_048;

/// RP2350A (QFN-60, Pico 2 W): ADC0-ADC3 on GPIO 26-29, pico-sdk `ADC_BASE_PIN`
const ADC_BASE_PIN: u32 = 26;

/// ADC channels wired to a pin, `NUM_ADC_CHANNELS` minus the temperature sensor
const ADC_PIN_COUNT: usize = 4;

/// Full scale of the 12 bit ADC
pub(super) const ADC_MAX: u16 = 4_095;

/// CYW43 wireless GPIOs: WL_GPIO0 (LED), WL_GPIO1, WL_GPIO2
const WL_GPIO_COUNT: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pull {
    None,
    Up,
    Down,
}

#[derive(Clone, Copy)]
struct Pin {
    function: u32,
    output: bool,
    out_level: bool,
    pull: Pull,
    /// Level forced from outside the board, `None` when nothing drives the pin
    driven: Option<bool>,
    /// Level the shield circuit puts on the pin, `None` when nothing is wired
    wired: Option<bool>,
    pwm_level: u16,
    irq_events: u32,
    callback: Option<extern "C" fn()>,
}

impl Pin {
    /// RP2350 reset state: input, pull-down enabled, no function selected
    const RESET: Pin = Pin {
        function: GPIO_FUNC_NULL,
        output: false,
        out_level: false,
        pull: Pull::Down,
        driven: None,
        wired: None,
        pwm_level: 0,
        irq_events: 0,
        callback: None,
    };

    fn level(&self) -> bool {
        if self.output {
            return self.out_level;
        }
        self.driven.or(self.wired).unwrap_or(self.pull == Pull::Up)
    }

    /// The interrupt the move of the pin from `before` to `after` raises
    fn irq(&self, before: bool, after: bool) -> Option<extern "C" fn()> {
        let events = self.irq_events;
        let triggered = (!before && after && events & GPIO_IRQ_EDGE_RISE != 0)
            || (before && !after && events & GPIO_IRQ_EDGE_FALL != 0)
            || (after && events & GPIO_IRQ_LEVEL_HIGH != 0)
            || (!after && events & GPIO_IRQ_LEVEL_LOW != 0);
        if triggered { self.callback } else { None }
    }
}

/// Recomputes the shield inputs (zone feedback, `OcFault`) from the relay
/// outputs and the supply, after any change of either. Feedback interrupts
/// are not raised, the firmware polls these pins; the `OcFault` one is
/// returned, to be raised once the pins are unlocked.
fn wire_shield(pins: &mut [Pin; GPIO_COUNT]) -> Option<extern "C" fn()> {
    let closed = |gpio: u32| {
        let pin = &pins[gpio as usize];
        pin.output && pin.out_level
    };
    let outputs = Outputs {
        master: closed(board::RELAY_MASTER),
        zones: board::RELAYS.map(closed),
    };
    let supply = adc_level(board::SUPPLY_SENSE).unwrap_or(ADC_FLOATING);
    let wiring = shield::update(&outputs, supply);

    for (&feedback, level) in board::RELAY_FEEDBACK.iter().zip(wiring.feedback) {
        pins[feedback as usize].wired = Some(level);
    }

    let oc = &mut pins[board::OC_FAULT as usize];
    let before = oc.level();
    oc.wired = Some(wiring.oc);
    oc.irq(before, oc.level())
}

/// Raises an interrupt the shield model triggered. On its own thread, as the
/// IO_IRQ_BANK0 handler preempting the firmware: the GPIO write that closed
/// a shorted zone still holds the driver lock the handler takes.
fn raise(callback: Option<extern "C" fn()>) {
    if let Some(callback) = callback {
        let _ = std::thread::Builder::new().name("emu_gpio_irq".into()).spawn(move || callback());
    }
}

/// Recomputes the shield inputs after a fault, a load or the supply changed.
pub(super) fn rewire() {
    let callback = wire_shield(&mut lock(&PINS));
    raise(callback);
}

static PINS: Mutex<[Pin; GPIO_COUNT]> = Mutex::new({
    let mut pins = [Pin::RESET; GPIO_COUNT];
    // All relays open at power up: every feedback rests high
    let mut i = 0;
    while i < board::RELAY_FEEDBACK.len() {
        pins[board::RELAY_FEEDBACK[i] as usize].wired = Some(true);
        i += 1;
    }
    // No short at power up: the comparator output rests on its pull-up
    pins[board::OC_FAULT as usize].wired = Some(true);
    pins
});

static WL_GPIOS: Mutex<[bool; WL_GPIO_COUNT]> = Mutex::new([false; WL_GPIO_COUNT]);

static ADC_INPUT: AtomicU32 = AtomicU32::new(0);

/// Raw value forced on each ADC pin, `None` while the pin floats
static ADC_DRIVEN: Mutex<[Option<u16>; ADC_PIN_COUNT]> = Mutex::new([None; ADC_PIN_COUNT]);

/// ADC channel of `gpio`, `None` when the pin has no ADC input
fn adc_channel(gpio: u32) -> Option<usize> {
    let channel = gpio.checked_sub(ADC_BASE_PIN)? as usize;
    (channel < ADC_PIN_COUNT).then_some(channel)
}

fn with_pin<R>(gpio: u32, f: impl FnOnce(&mut Pin) -> R) -> Option<R> {
    let mut pins = lock(&PINS);
    pins.get_mut(gpio as usize).map(f)
}

/// As [`with_pin`], for changes that can move an output
fn with_output_pin(gpio: u32, f: impl FnOnce(&mut Pin)) {
    let callback = {
        let mut pins = lock(&PINS);
        let Some(pin) = pins.get_mut(gpio as usize) else {
            return;
        };
        f(pin);
        wire_shield(&mut pins)
    };
    raise(callback);
}

/// Drives an input pin from outside the board, as a pressed button or a
/// turning encoder would; `None` releases it back to its pull.
///
/// Edge and level interrupts enabled on the pin fire on the calling thread,
/// which plays the role of the IO_IRQ_BANK0 handler.
pub(crate) fn drive_input(gpio: u32, level: Option<bool>) {
    let fire = with_pin(gpio, |pin| {
        let before = pin.level();
        pin.driven = level;
        pin.irq(before, pin.level())
    });

    // Called with the lock released: the handler reads the pins back
    if let Some(Some(callback)) = fire {
        callback();
    }
}

/// Puts a voltage on an ADC pin from outside the board, over what the shield
/// wires to it; `raw` is the 12 bit reading it gives (clamped to full scale),
/// `None` leaves the pin floating. False when `gpio` has no ADC input.
pub(crate) fn drive_adc(gpio: u32, raw: Option<u16>) -> bool {
    let Some(channel) = adc_channel(gpio) else {
        return false;
    };
    lock(&ADC_DRIVEN)[channel] = raw.map(|raw| raw.min(ADC_MAX));
    if gpio == board::SUPPLY_SENSE {
        rewire();
    }
    true
}

/// Reading the ADC gives on `gpio`, `None` when the pin has no ADC input:
/// the voltage put on it, or else what the shield wires to it.
pub(super) fn adc_level(gpio: u32) -> Option<u16> {
    let channel = adc_channel(gpio)?;
    // Released before the shield model is asked: it is locked after the ADC
    // inputs on the relay write path
    let driven = lock(&ADC_DRIVEN)[channel];
    Some(driven.unwrap_or_else(|| match gpio {
        board::VALVE_CURRENT => shield::valve_current_raw(),
        board::SUPPLY_SENSE => shield::SUPPLY_NOMINAL,
        _ => ADC_FLOATING,
    }))
}

/// Whether a voltage is put on the ADC pin `gpio` from outside the board.
pub(super) fn adc_driven(gpio: u32) -> bool {
    adc_channel(gpio).is_some_and(|channel| lock(&ADC_DRIVEN)[channel].is_some())
}

/// Whether the input pin `gpio` is driven from outside the board.
pub(super) fn input_driven(gpio: u32) -> bool {
    with_pin(gpio, |pin| pin.driven.is_some()).unwrap_or(false)
}

/// Level on the pad of an output pin, `None` while the pin is an input.
pub(super) fn output_level(gpio: u32) -> Option<bool> {
    with_pin(gpio, |pin| pin.output.then_some(pin.out_level)).flatten()
}

/// Level on the pad of a pin, input or output.
pub(super) fn level(gpio: u32) -> bool {
    with_pin(gpio, |pin| pin.level()).unwrap_or(false)
}

/// PWM compare level last set on the pin (0-255 with the firmware wrap).
pub(super) fn pwm_level(gpio: u32) -> u16 {
    with_pin(gpio, |pin| pin.pwm_level).unwrap_or(0)
}

/// State of a CYW43 wireless GPIO.
pub(super) fn wl_gpio(wl_gpio: u32) -> bool {
    lock(&WL_GPIOS).get(wl_gpio as usize).copied().unwrap_or(false)
}

pub(in crate::drivers) unsafe fn hhg_gpio_init(gpio: u32) {
    with_output_pin(gpio, |pin| {
        pin.function = GPIO_FUNC_SIO;
        pin.output = false;
        pin.out_level = false;
    });
}

pub(in crate::drivers) unsafe fn hhg_gpio_set_dir(gpio: u32, out: bool) {
    with_output_pin(gpio, |pin| pin.output = out);
}

pub(in crate::drivers) unsafe fn hhg_gpio_put(gpio: u32, value: bool) {
    // As on the RP2350 the output latch is written on inputs too, it just
    // does not reach the pad until the pin turns into an output
    with_output_pin(gpio, |pin| pin.out_level = value);
}

pub(in crate::drivers) unsafe fn hhg_gpio_get(gpio: u32) -> bool {
    with_pin(gpio, |pin| pin.level()).unwrap_or(false)
}

pub(in crate::drivers) unsafe fn hhg_gpio_pull_up(gpio: u32) {
    with_pin(gpio, |pin| pin.pull = Pull::Up);
}

pub(in crate::drivers) unsafe fn hhg_gpio_pull_down(gpio: u32) {
    with_pin(gpio, |pin| pin.pull = Pull::Down);
}

pub(in crate::drivers) unsafe fn hhg_gpio_disable_pulls(gpio: u32) {
    with_pin(gpio, |pin| pin.pull = Pull::None);
}

pub(in crate::drivers) unsafe fn hhg_gpio_set_function(gpio: u32, fn_: u32) {
    with_pin(gpio, |pin| pin.function = fn_);
}

pub(in crate::drivers) unsafe fn hhg_pwm_gpio_to_slice_num(gpio: u32) -> u32 {
    // RP2350: GPIO 0..31 on slices 0..7, GPIO 32..47 on slices 8..11
    if gpio < 32 {
        (gpio >> 1) & 7
    } else {
        8 + ((gpio >> 1) & 3)
    }
}

pub(in crate::drivers) unsafe fn hhg_pwm_get_default_config() -> pwm_config {
    // pico-sdk defaults: free running, divider 1.0 (8.4 fixed point), wrap 0xffff
    pwm_config {
        csr: 0,
        div: 1 << 4,
        top: 0xffff,
    }
}

pub(in crate::drivers) unsafe fn hhg_pwm_config_set_clkdiv(c: *mut pwm_config, div: f32) {
    if let Some(c) = unsafe { c.as_mut() } {
        c.div = (div * 16.0) as u32;
    }
}

pub(in crate::drivers) unsafe fn hhg_pwm_config_set_wrap(c: *mut pwm_config, wrap: u16) {
    if let Some(c) = unsafe { c.as_mut() } {
        c.top = wrap as u32;
    }
}

pub(in crate::drivers) unsafe fn hhg_pwm_init(_slice_num: u32, _c: *mut pwm_config, _start: bool) {}

pub(in crate::drivers) unsafe fn hhg_pwm_set_gpio_level(gpio: u32, level: u16) {
    with_pin(gpio, |pin| pin.pwm_level = level);
}

pub(in crate::drivers) unsafe fn hhg_gpio_set_irq_enabled_with_callback(gpio: u32, events: u32, enabled: bool, callback: extern "C" fn()) {
    with_pin(gpio, |pin| {
        pin.callback = Some(callback);
        if enabled {
            pin.irq_events |= events;
        } else {
            pin.irq_events &= !events;
        }
    });
}

pub(in crate::drivers) unsafe fn hhg_gpio_set_irq_enabled(gpio: u32, events: u32, enabled: bool) {
    with_pin(gpio, |pin| {
        if enabled {
            pin.irq_events |= events;
        } else {
            pin.irq_events &= !events;
        }
    });
}

pub(in crate::drivers) unsafe fn hhg_adc_gpio_init(gpio: c_uint) -> bool {
    if adc_channel(gpio).is_none() {
        return false;
    }
    // As pico-sdk `adc_gpio_init`: no function, no pulls, digital input off
    with_pin(gpio, |pin| {
        pin.function = GPIO_FUNC_NULL;
        pin.output = false;
        pin.pull = Pull::None;
    });
    true
}

pub(in crate::drivers) unsafe fn hhg_adc_init() {}

pub(in crate::drivers) unsafe fn hhg_adc_set_temp_sensor_enabled(_enable: bool) {}

pub(in crate::drivers) unsafe fn hhg_adc_select_input(input: c_uint) {
    ADC_INPUT.store(input, Ordering::Relaxed);
}

pub(in crate::drivers) unsafe fn hhg_adc_read() -> u16 {
    let channel = ADC_INPUT.load(Ordering::Relaxed);
    if channel == ADC_TEMP_CHANNEL {
        return ADC_TEMP_27C;
    }
    adc_level(ADC_BASE_PIN + channel).unwrap_or(ADC_FLOATING)
}

pub(in crate::drivers) unsafe fn hhg_cyw43_arch_gpio_put(wl_gpio: u32, value: bool) {
    if let Some(level) = lock(&WL_GPIOS).get_mut(wl_gpio as usize) {
        *level = value;
    }
}

pub(in crate::drivers) unsafe fn hhg_cyw43_arch_gpio_get(wl_gpio: u32) -> bool {
    self::wl_gpio(wl_gpio)
}

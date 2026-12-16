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

//! Emulator only tests: the models agree with the firmware on how the board
//! is wired, the control channel acts on what the firmware sees, and the
//! network path works end to end on the host network.
//!
//! Run after the driver tests, on the board `Hardware::init` brought up.

use alloc::format;
use core::sync::atomic::{AtomicU32, Ordering};
use core::time::Duration;
use std::net::UdpSocket;
use std::time::{SystemTime, UNIX_EPOCH};

use osal_rs::log_debug;
use osal_rs::os::System;
use osal_rs::utils::{Bytes, Error, OsalRsBool, Result};

use super::{board, control, cyw43, ds3231, gpio, i2c, sh1106, shield};
use crate::drivers::gpio::{Gpio, InterruptType};
use crate::drivers::network::Network;
use crate::drivers::platform::GpioPeripheral;
use crate::drivers::relays::Relays;
use crate::drivers::i2c::I2C;
use crate::drivers::platform::{I2C0_INSTANCE, I2C_BAUDRATE};
use crate::drivers::rtc::RTC;
use crate::traits::state::Initializable;
use crate::tests::{TestStats, hardware, run_tests, test_assert, test_assert_eq};
use crate::traits::lcd_display::{LCDDisplayFn, LCDWriteMode};
use crate::traits::relays::Relays as RelaysFn;

const TAG: &str = "EmulatorTests";

/// Seconds between the NTP epoch (1900) and the Unix one
const NTP_DELTA: u64 = 2_208_988_800;

fn test_input_pin_map() -> Result<()> {
    let gpio = Gpio::shared();

    // Pull-up buttons: driven low they read 0, released the pull-up wins
    for (peripheral, pin) in [(GpioPeripheral::Btn, board::BTN), (GpioPeripheral::EncoderBtn, board::ENCODER_BTN)] {
        gpio::drive_input(pin, Some(false));
        let pressed = gpio.read(&peripheral)?;
        gpio::drive_input(pin, None);
        test_assert_eq!(pressed, 0, "{peripheral:?} not on GPIO {pin}");
        test_assert_eq!(gpio.read(&peripheral)?, 1, "{peripheral:?} not released");
        // Past the button debounce before the next edge
        System::delay_with_to_tick(Duration::from_millis(60));
    }

    // Pull-down encoder phases: driven high they read 1
    for (peripheral, pin) in [(GpioPeripheral::EncoderCCW, board::ENCODER_CCW), (GpioPeripheral::EncoderCW, board::ENCODER_CW)] {
        gpio::drive_input(pin, Some(true));
        let high = gpio.read(&peripheral)?;
        gpio::drive_input(pin, None);
        test_assert_eq!(high, 1, "{peripheral:?} not on GPIO {pin}");
        test_assert_eq!(gpio.read(&peripheral)?, 0, "{peripheral:?} not released");
        System::delay_with_to_tick(Duration::from_millis(10));
    }

    // Pull-down: left free it reads low, the board with the shield
    let pin = board::FAULT_BACK_ENABLED;
    test_assert_eq!(gpio.read(&GpioPeripheral::FaultBackEnabled)?, 0, "FaultBackEnabled not low while floating");
    gpio::drive_input(pin, Some(true));
    let high = gpio.read(&GpioPeripheral::FaultBackEnabled)?;
    gpio::drive_input(pin, None);
    test_assert_eq!(high, 1, "FaultBackEnabled not on GPIO {pin}");
    test_assert_eq!(gpio.read(&GpioPeripheral::FaultBackEnabled)?, 0, "FaultBackEnabled not released");
    Ok(())
}

fn test_output_pin_map() -> Result<()> {
    let relays = Relays::shared();
    let peripherals = [GpioPeripheral::Relay0, GpioPeripheral::Relay1, GpioPeripheral::Relay2, GpioPeripheral::Relay3];
    for (peripheral, pin) in peripherals.into_iter().zip(board::RELAYS) {
        test_assert_eq!(relays.set_relay_state(peripheral, true), OsalRsBool::True);
        let on = gpio::output_level(pin);
        relays.set_relay_state(peripheral, false);
        test_assert_eq!(on, Some(true), "{peripheral:?} not on GPIO {pin}");
        test_assert_eq!(gpio::output_level(pin), Some(false));
    }

    let gpio_driver = Gpio::shared();
    for (peripheral, pin) in [(GpioPeripheral::LedRed, board::LED_RED), (GpioPeripheral::LedGreen, board::LED_GREEN), (GpioPeripheral::LedBlue, board::LED_BLUE)] {
        test_assert_eq!(gpio_driver.set_pwm(&peripheral, 255), OsalRsBool::True);
        let level = gpio::pwm_level(pin);
        gpio_driver.set_pwm(&peripheral, 0);
        test_assert_eq!(level, 255, "{peripheral:?} not on GPIO {pin}");
    }

    test_assert_eq!(gpio_driver.write(&GpioPeripheral::RelayMaster, 1), OsalRsBool::True);
    let master = gpio::output_level(board::RELAY_MASTER);
    gpio_driver.write(&GpioPeripheral::RelayMaster, 0);
    test_assert_eq!(master, Some(true), "RelayMaster not on GPIO {}", board::RELAY_MASTER);
    test_assert_eq!(gpio::output_level(board::RELAY_MASTER), Some(false));

    test_assert_eq!(gpio_driver.write(&GpioPeripheral::Cyw43Led, 1), OsalRsBool::True);
    let led = gpio::wl_gpio(board::CYW43_LED);
    gpio_driver.write(&GpioPeripheral::Cyw43Led, 0);
    test_assert!(led, "Cyw43Led not on WL_GPIO{}", board::CYW43_LED);
    Ok(())
}

fn test_relay_feedback() -> Result<()> {
    // Through the GPIO driver: the wiring is under test, not the Relays logic
    let gpio_driver = Gpio::shared();
    let zones = [GpioPeripheral::Relay0, GpioPeripheral::Relay1, GpioPeripheral::Relay2, GpioPeripheral::Relay3];
    let feedbacks = [GpioPeripheral::RelayFb0, GpioPeripheral::RelayFb1, GpioPeripheral::RelayFb2, GpioPeripheral::RelayFb3];
    let read_all = || -> Result<[u32; 4]> {
        let mut levels = [0; 4];
        for (level, feedback) in levels.iter_mut().zip(&feedbacks) {
            *level = gpio_driver.read(feedback)?;
        }
        Ok(levels)
    };

    // Everything open: every feedback rests high on its pull-up
    test_assert_eq!(read_all()?, [1, 1, 1, 1]);

    for (zone, (&relay, pin)) in zones.iter().zip(board::RELAY_FEEDBACK).enumerate() {
        // Zone relay alone: the valve bus is not fed, the output stays dead
        gpio_driver.write(&relay, 1);
        let without_master = read_all()?;

        gpio_driver.write(&GpioPeripheral::RelayMaster, 1);
        let live = read_all()?;
        gpio_driver.write(&GpioPeripheral::RelayMaster, 0);
        gpio_driver.write(&relay, 0);

        let mut expected = [1; 4];
        test_assert_eq!(without_master, expected, "zone {} live without master", zone + 1);
        expected[zone] = 0;
        test_assert_eq!(live, expected, "{relay:?} feedback not on GPIO {pin}");
    }

    // Master alone feeds no zone
    gpio_driver.write(&GpioPeripheral::RelayMaster, 1);
    let master_only = read_all()?;
    gpio_driver.write(&GpioPeripheral::RelayMaster, 0);
    test_assert_eq!(master_only, [1, 1, 1, 1]);

    // A welded contact is a feedback driven low with the relays open
    gpio::drive_input(board::RELAY_FEEDBACK[0], Some(false));
    let welded = gpio_driver.read(&GpioPeripheral::RelayFb0)?;
    gpio::drive_input(board::RELAY_FEEDBACK[0], None);
    test_assert_eq!(welded, 0);
    test_assert_eq!(gpio_driver.read(&GpioPeripheral::RelayFb0)?, 1);
    Ok(())
}

fn test_adc_pin_map() -> Result<()> {
    let gpio_driver = Gpio::shared();
    // Every load off: the valve current sense rests on its offset
    for relay in [GpioPeripheral::RelayMaster, GpioPeripheral::Relay0, GpioPeripheral::Relay1, GpioPeripheral::Relay2, GpioPeripheral::Relay3] {
        gpio_driver.write(&relay, 0);
    }

    test_assert!(gpio::drive_adc(board::VALVE_CURRENT, Some(1_234)));
    let driven = gpio_driver.read(&GpioPeripheral::ValveCurrent)?;
    // The temperature channel is selected again on its own read
    let temp = gpio_driver.read(&GpioPeripheral::InternalTemp)?;
    gpio::drive_adc(board::VALVE_CURRENT, None);
    test_assert_eq!(driven, 1_234, "ValveCurrent not on ADC GPIO {}", board::VALVE_CURRENT);
    test_assert_eq!(temp, 876, "InternalTemp read the valve channel");
    test_assert_eq!(gpio_driver.read(&GpioPeripheral::ValveCurrent)?, 2_048, "ValveCurrent not back on the shield offset");

    // Out of full scale is clamped, pins without ADC refused
    test_assert!(gpio::drive_adc(board::VALVE_CURRENT, Some(u16::MAX)));
    let clamped = gpio_driver.read(&GpioPeripheral::ValveCurrent)?;
    gpio::drive_adc(board::VALVE_CURRENT, None);
    test_assert_eq!(clamped, 4_095);
    test_assert!(!gpio::drive_adc(board::BTN, Some(0)));

    // Supply sense on its own channel, apart from the valve current
    test_assert!(gpio::drive_adc(board::SUPPLY_SENSE, Some(2_600)));
    test_assert!(gpio::drive_adc(board::VALVE_CURRENT, Some(1_000)));
    let supply = gpio_driver.read(&GpioPeripheral::SupplySense)?;
    let valve = gpio_driver.read(&GpioPeripheral::ValveCurrent)?;
    gpio::drive_adc(board::SUPPLY_SENSE, None);
    gpio::drive_adc(board::VALVE_CURRENT, None);
    test_assert_eq!(supply, 2_600, "SupplySense not on ADC GPIO {}", board::SUPPLY_SENSE);
    test_assert_eq!(valve, 1_000, "ValveCurrent read the supply channel");
    test_assert_eq!(gpio_driver.read(&GpioPeripheral::SupplySense)?, 3_200, "SupplySense not back on the DC bus");
    Ok(())
}

static OC_FAULT_IRQS: AtomicU32 = AtomicU32::new(0);

extern "C" fn oc_fault_isr() {
    OC_FAULT_IRQS.fetch_add(1, Ordering::Relaxed);
}

fn test_oc_fault() -> Result<()> {
    let mut gpio_driver = Gpio::shared();

    // External pull-up: no short reads high
    test_assert_eq!(gpio_driver.read(&GpioPeripheral::OcFault)?, 1, "OcFault active at rest");

    OC_FAULT_IRQS.store(0, Ordering::Relaxed);
    test_assert_eq!(gpio_driver.set_interrupt(&GpioPeripheral::OcFault, InterruptType::FallingEdge, true, oc_fault_isr), OsalRsBool::True);

    // A short pulls the comparator output low: one falling edge, one interrupt
    gpio::drive_input(board::OC_FAULT, Some(false));
    let fault = gpio_driver.read(&GpioPeripheral::OcFault)?;
    let on_fault = OC_FAULT_IRQS.load(Ordering::Relaxed);
    gpio::drive_input(board::OC_FAULT, None);
    let on_release = OC_FAULT_IRQS.load(Ordering::Relaxed);

    gpio_driver.set_interrupt(&GpioPeripheral::OcFault, InterruptType::FallingEdge, false, oc_fault_isr);

    test_assert_eq!(fault, 0, "OcFault not on GPIO {}", board::OC_FAULT);
    test_assert_eq!(on_fault, 1, "OcFault falling edge not raised");
    test_assert_eq!(on_release, 1, "OcFault raised on the rising edge");
    test_assert_eq!(gpio_driver.read(&GpioPeripheral::OcFault)?, 1, "OcFault not released");

    // Disabled: a new short raises nothing
    gpio::drive_input(board::OC_FAULT, Some(false));
    gpio::drive_input(board::OC_FAULT, None);
    test_assert_eq!(OC_FAULT_IRQS.load(Ordering::Relaxed), 1, "OcFault raised while disabled");
    Ok(())
}

fn test_control_commands() -> Result<()> {
    let ok = |command: &str| control::execute(command).map_err(|e| Error::UnhandledOwned(format!("{command}: {e}")));

    test_assert!(ok("help")?.contains("enc cw|ccw"));

    ok("btn press")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::Btn)?, 0);
    ok("btn release")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::Btn)?, 1);

    // Two edges per detent: a full turn of steps lands back on the rest state
    ok("enc cw 2")?;
    test_assert_eq!((gpio::level(board::ENCODER_CCW), gpio::level(board::ENCODER_CW)), (false, false));
    ok("enc ccw")?;
    test_assert_eq!((gpio::level(board::ENCODER_CCW), gpio::level(board::ENCODER_CW)), (true, true));
    ok("enc ccw")?;

    test_assert!(ok("status")?.contains("relays     1:off 2:off 3:off 4:off"));
    test_assert!(ok("status")?.contains("master     off"));
    test_assert!(ok("status")?.contains("feedback   1:off 2:off 3:off 4:off"));

    ok("adc 26 300")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::ValveCurrent)?, 300);
    test_assert!(ok("status")?.contains("valve adc  300"));
    ok("adc 26 float")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::ValveCurrent)?, 2_048);
    ok("valve 700")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::ValveCurrent)?, 700);
    ok("valve float")?;
    ok("adc 28 2600")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::SupplySense)?, 2_600);
    test_assert!(ok("status")?.contains("supply adc 2600"));
    ok("adc 28 float")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::SupplySense)?, 3_200);
    ok("supply 900")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::SupplySense)?, 900);
    ok("supply float")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::SupplySense)?, 3_200);

    ok("fb 4 live")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::RelayFb3)?, 0);
    test_assert!(ok("status")?.contains("feedback   1:off 2:off 3:off 4:LIVE!"));
    ok("fb 4 float")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::RelayFb3)?, 1);

    test_assert!(ok("status")?.contains("overcurrent off"));
    ok("oc fault")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::OcFault)?, 0);
    test_assert!(ok("status")?.contains("overcurrent FAULT"));
    ok("oc clear")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::OcFault)?, 1);

    test_assert!(ok("help")?.contains("fault <load> <kind>"));
    test_assert!(ok("status")?.contains("faults     master:- 1:- 2:- 3:- 4:-"));
    test_assert!(ok("status")?.contains("bus        off"));
    ok("fault 2 welded")?;
    ok("load master 250")?;
    test_assert!(ok("status")?.contains("faults     master:- 1:- 2:welded 3:- 4:-"));
    test_assert!(ok("status")?.contains("loads      master:250 1:300 2:300 3:300 4:300 (mA)"));
    ok("fault clear")?;
    test_assert!(ok("status")?.contains("loads      master:250"));
    ok("supply off")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::SupplySense)?, 0);
    ok("supply on")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::SupplySense)?, 3_200);
    ok("fb 1 dead")?;
    ok("valve 10")?;
    test_assert!(ok("status")?.contains("relay fb   enabled\n"));
    ok("gpio 5 high")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::FaultBackEnabled)?, 1);
    test_assert!(ok("status")?.contains("relay fb   DISABLED (GPIO 5 high) forced"));
    ok("shield reset")?;
    test_assert_eq!(Gpio::shared().read(&GpioPeripheral::FaultBackEnabled)?, 0, "shield reset left the relay feedback logic pin driven");
    test_assert!(ok("status")?.contains("loads      master:300"));
    test_assert!(!ok("status")?.contains("forced"));
    test_assert!(!ok("status")?.contains('!'));

    for bad in ["", "nope", "btn twist", "enc cw 0", "enc cw 1000", "gpio x high", "adc 18 100", "adc 26 4096", "adc 26 x",
                "fb 0 live", "fb 5 live", "fb 1 on", "valve 5000",
                "oc", "oc on", "oc fault 1",
                "supply", "supply 5000", "supply x",
                "fault", "fault 0 short", "fault 5 short", "fault master melted", "fault 1",
                "load 1", "load 1 x", "load 1 6000", "load x 100", "shield", "shield on"] {
        test_assert!(control::execute(bad).is_err(), "{bad:?} accepted");
    }
    Ok(())
}

static SHIELD_OC_IRQS: AtomicU32 = AtomicU32::new(0);

extern "C" fn shield_oc_isr() {
    SHIELD_OC_IRQS.fetch_add(1, Ordering::Relaxed);
}

/// What the firmware sees of the shield, written and read through the GPIO
/// driver only: the Relays driver is kept out, its logic is not under test.
struct Bench(Gpio<{crate::drivers::platform::GPIO_CONFIG_SIZE}>);

impl Bench {
    const ZONES: [GpioPeripheral; 4] = [GpioPeripheral::Relay0, GpioPeripheral::Relay1, GpioPeripheral::Relay2, GpioPeripheral::Relay3];
    const FEEDBACKS: [GpioPeripheral; 4] = [GpioPeripheral::RelayFb0, GpioPeripheral::RelayFb1, GpioPeripheral::RelayFb2, GpioPeripheral::RelayFb3];

    fn master(&self, on: bool) {
        self.0.write(&GpioPeripheral::RelayMaster, on as u32);
    }

    /// Zone 1-4
    fn zone(&self, zone: usize, on: bool) {
        self.0.write(&Self::ZONES[zone - 1], on as u32);
    }

    fn all_off(&self) {
        Self::ZONES.iter().for_each(|zone| { self.0.write(zone, 0); });
        self.master(false);
    }

    fn feedback(&self) -> Result<[u32; 4]> {
        let mut levels = [0; 4];
        for (level, feedback) in levels.iter_mut().zip(&Self::FEEDBACKS) {
            *level = self.0.read(feedback)?;
        }
        Ok(levels)
    }

    fn oc(&self) -> Result<u32> {
        self.0.read(&GpioPeripheral::OcFault)
    }

    /// RMS of the valve current in ADC counts, offset subtracted, sampled
    /// over 100 ms as the firmware will (§7.1)
    fn rms_counts(&self) -> Result<u32> {
        let mut sum = 0.0;
        let mut samples = 0u32;
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(100) {
            let raw = self.0.read(&GpioPeripheral::ValveCurrent)? as f64 - shield::CURRENT_OFFSET as f64;
            sum += raw * raw;
            samples += 1;
            std::thread::sleep(std::time::Duration::from_micros(250));
        }
        Ok((sum / samples.max(1) as f64).sqrt() as u32)
    }

    /// Past the valve inrush and the feedback filter
    fn settle(&self) {
        System::delay_with_to_tick(Duration::from_millis(200));
    }
}

fn test_shield_model() -> Result<()> {
    let ok = |command: &str| control::execute(command).map_err(|e| Error::UnhandledOwned(format!("{command}: {e}")));
    let bench = Bench(Gpio::shared());
    ok("shield reset")?;
    bench.all_off();

    let ret = (|| -> Result<()> {
        // At rest: nothing fed, nothing drawn, the supply on the DC bus
        test_assert_eq!(bench.feedback()?, [1, 1, 1, 1]);
        test_assert_eq!(bench.oc()?, 1);
        test_assert_eq!(shield::current_rms_ma(), 0);
        test_assert_eq!(bench.0.read(&GpioPeripheral::SupplySense)?, 3_200);

        // K5 alone: only MV draws, no zone output live
        bench.master(true);
        test_assert_eq!(bench.feedback()?, [1, 1, 1, 1]);
        test_assert!(shield::current_rms_ma() > 300, "no MV inrush");
        bench.settle();
        test_assert_eq!(shield::current_rms_ma(), 300);
        let mv = bench.rms_counts()?;
        test_assert!((88..=108).contains(&mv), "MV alone reads {mv} counts RMS, expected ~98");

        // Zone 1 on: feedback live, zone plus MV is the 0.6 A of §7.1
        bench.zone(1, true);
        test_assert_eq!(bench.feedback()?, [0, 1, 1, 1]);
        test_assert_eq!(shield::current_rms_ma(), 300 + 750, "no valve inrush");
        bench.settle();
        let both = bench.rms_counts()?;
        test_assert!((177..=217).contains(&both), "zone and MV read {both} counts RMS, expected ~197");
        bench.zone(1, false);
        test_assert_eq!(bench.feedback()?, [1, 1, 1, 1]);
        bench.all_off();
        test_assert_eq!(shield::current_rms_ma(), 0);

        // Short on zone 2: harmless until fed, then OcFault low with one
        // interrupt, the bus collapses and every feedback goes dead
        SHIELD_OC_IRQS.store(0, Ordering::Relaxed);
        let mut irq = Gpio::shared();
        irq.set_interrupt(&GpioPeripheral::OcFault, InterruptType::FallingEdge, true, shield_oc_isr);
        ok("fault 2 short")?;
        test_assert_eq!(bench.oc()?, 1, "short trips with the zone off");
        bench.master(true);
        bench.zone(1, true);
        test_assert_eq!(bench.feedback()?, [0, 1, 1, 1]);
        bench.zone(2, true);
        let short = (bench.feedback()?, bench.oc()?, shield::current_rms_ma());
        System::delay_with_to_tick(Duration::from_millis(50));
        let irqs = SHIELD_OC_IRQS.load(Ordering::Relaxed);
        bench.zone(2, false);
        let cleared = (bench.feedback()?, bench.oc()?);
        bench.all_off();
        irq.set_interrupt(&GpioPeripheral::OcFault, InterruptType::FallingEdge, false, shield_oc_isr);
        test_assert_eq!(short.0, [1, 1, 1, 1], "feedback live on a collapsed bus");
        test_assert_eq!(short.1, 0, "OcFault not tripped by the short");
        test_assert!(short.2 > 1_000, "short draws {} mA", short.2);
        test_assert_eq!(irqs, 1, "OcFault interrupt not raised once");
        test_assert_eq!(cleared, ([0, 1, 1, 1], 1), "bus not back after the shorted zone opened");

        // Short on MV: trips as soon as K5 closes
        ok("fault clear")?;
        ok("fault master short")?;
        bench.master(true);
        let mv_short = bench.oc()?;
        bench.all_off();
        test_assert_eq!(mv_short, 0, "MV short not tripped");
        test_assert_eq!(bench.oc()?, 1);

        // Open valve on zone 3: feedback live, only MV draws
        ok("fault clear")?;
        ok("fault 3 open")?;
        bench.master(true);
        bench.zone(3, true);
        bench.settle();
        let open = (bench.feedback()?, shield::current_rms_ma());
        bench.all_off();
        test_assert_eq!(open, ([1, 1, 0, 1], 300));

        // MV disconnected: the zone alone, no MV base
        ok("fault clear")?;
        ok("fault master open")?;
        bench.master(true);
        bench.zone(1, true);
        bench.settle();
        let mv_open = shield::current_rms_ma();
        bench.all_off();
        test_assert_eq!(mv_open, 300);

        // Zone 4 relay not closing: feedback dead, only MV draws
        ok("fault clear")?;
        ok("fault 4 noclose")?;
        bench.master(true);
        bench.zone(4, true);
        bench.settle();
        let noclose = (bench.feedback()?, shield::current_rms_ma());
        bench.all_off();
        test_assert_eq!(noclose, ([1, 1, 1, 1], 300));

        // K5 not closing: no zone gets fed
        ok("fault clear")?;
        ok("fault master noclose")?;
        bench.master(true);
        bench.zone(1, true);
        let master_noclose = (bench.feedback()?, shield::current_rms_ma());
        bench.all_off();
        test_assert_eq!(master_noclose, ([1, 1, 1, 1], 0));

        // Zone 1 welded: invisible with K5 open, live and drawing with K5 on
        // and the zone commanded off
        ok("fault clear")?;
        ok("fault 1 welded")?;
        test_assert_eq!(bench.feedback()?, [1, 1, 1, 1]);
        bench.master(true);
        bench.settle();
        let welded = (bench.feedback()?, shield::current_rms_ma());
        bench.all_off();
        test_assert_eq!(welded, ([0, 1, 1, 1], 600));

        // K5 welded too: current at rest with every relay commanded off
        ok("fault master welded")?;
        bench.settle();
        let rest = (bench.feedback()?, shield::current_rms_ma());
        test_assert_eq!(rest, ([0, 1, 1, 1], 600));

        // K5 welded alone: a zone gets fed without K5
        ok("fault 1 none")?;
        bench.zone(2, true);
        let master_welded = bench.feedback()?;
        bench.all_off();
        test_assert_eq!(master_welded, [1, 0, 1, 1]);

        // No 24 V: K5 and the zone closed, the outputs stay dead; back on,
        // the zone comes alive without touching the relays
        ok("fault clear")?;
        ok("supply off")?;
        bench.master(true);
        bench.zone(1, true);
        let no_supply = (bench.feedback()?, bench.oc()?, shield::current_rms_ma());
        test_assert!(ok("status")?.contains("bus        NO SUPPLY"));
        ok("supply on")?;
        let back = bench.feedback()?;
        test_assert!(ok("status")?.contains("bus        live"));
        // Below the 20 V threshold is no supply as well
        ok("supply 1800")?;
        let low = bench.feedback()?;
        bench.all_off();
        ok("supply on")?;
        test_assert_eq!(no_supply, ([1, 1, 1, 1], 1, 0));
        test_assert_eq!(back, [0, 1, 1, 1]);
        test_assert_eq!(low, [1, 1, 1, 1]);

        // Configured loads
        ok("load 2 500")?;
        ok("load master 0")?;
        bench.master(true);
        bench.zone(2, true);
        bench.settle();
        let loaded = shield::current_rms_ma();
        bench.all_off();
        test_assert_eq!(loaded, 500);

        // Manual overrides win over the model
        ok("shield reset")?;
        bench.master(true);
        bench.zone(1, true);
        ok("valve 700")?;
        let valve = bench.0.read(&GpioPeripheral::ValveCurrent)?;
        ok("fb 1 dead")?;
        let fb = bench.feedback()?;
        ok("oc fault")?;
        let oc = bench.oc()?;
        test_assert!(ok("status")?.contains("overcurrent FAULT forced"));
        bench.all_off();
        test_assert_eq!(valve, 700);
        test_assert_eq!(fb, [1, 1, 1, 1]);
        test_assert_eq!(oc, 0);
        Ok(())
    })();

    bench.all_off();
    let _ = control::execute("shield reset");
    ret
}

fn test_display_render() -> Result<()> {
    let mut display = hardware().get_lcd_display();
    display.clear();
    // Buffer column 2 is the first visible one: the controller RAM is 132
    // columns wide, the panel 128
    display.draw_pixel(2, 0, LCDWriteMode::ADD)?;
    display.draw_pixel(129, 63, LCDWriteMode::ADD)?;
    display.draw()?;

    let lit = sh1106::lit_pixels();
    let text = sh1106::render_text();
    let pbm = sh1106::render_pbm();

    display.clear();
    display.draw()?;

    log_debug!(TAG, "display:\n{text}");
    test_assert_eq!(lit, 2);
    // The pixels land in the panel corners, upright as the firmware sets it up
    let rows: alloc::vec::Vec<&str> = text.lines().collect();
    test_assert_eq!(rows.len(), sh1106::PANEL_HEIGHT / 2 + 2);
    test_assert!(rows[1].chars().nth(1) == Some('▀'), "top-left pixel missing: {:?}", rows[1]);
    test_assert!(rows[rows.len() - 2].chars().nth(sh1106::PANEL_WIDTH) == Some('▄'), "bottom-right pixel missing");
    test_assert!(pbm.starts_with(b"P4\n128 64\n"));
    test_assert_eq!(pbm.len(), b"P4\n128 64\n".len() + sh1106::PANEL_WIDTH / 8 * sh1106::PANEL_HEIGHT);
    test_assert_eq!(sh1106::lit_pixels(), 0);
    Ok(())
}

/// Associates the emulated radio, as the WiFi driver does on connect.
fn join() -> Result<()> {
    unsafe {
        super::cyw43::hhg_cyw43_arch_enable_sta_mode();
        let ret = super::cyw43::hhg_cyw43_arch_wifi_connect(core::ptr::null(), core::ptr::null(), 0);
        if ret != 0 {
            return Err(Error::ReturnWithCode(ret));
        }
    }
    Ok(())
}

fn leave() {
    unsafe { super::cyw43::hhg_cyw43_arch_disable_sta_mode() };
}

/// A one shot NTP server on localhost answering with `unix_time`.
fn fake_ntp_server(unix_time: u64) -> Result<u16> {
    let socket = UdpSocket::bind("127.0.0.1:0").map_err(|e| Error::UnhandledOwned(format!("{e}")))?;
    let port = socket.local_addr().map_err(|e| Error::UnhandledOwned(format!("{e}")))?.port();
    let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(5)));

    std::thread::spawn(move || {
        let mut request = [0u8; 48];
        let Ok((_, client)) = socket.recv_from(&mut request) else {
            return;
        };
        let mut reply = [0u8; 48];
        reply[0] = 0x24; // LI 0, version 4, mode 4 (server)
        reply[1] = 1; // stratum 1
        reply[40..44].copy_from_slice(&((unix_time + NTP_DELTA) as u32).to_be_bytes());
        let _ = socket.send_to(&reply, client);
    });
    Ok(port)
}

fn test_network_offline() -> Result<()> {
    cyw43::set_online(false);
    let joined = join();
    let link = Network::is_link_up();
    let dns = Network::dns_resolve_addrress(&Bytes::from("localhost")).is_ok();
    leave();
    cyw43::set_online(true);

    test_assert!(joined.is_err(), "joined with no access point");
    test_assert!(!link);
    test_assert!(!dns, "DNS answered with no link");
    Ok(())
}

fn test_network_ntp() -> Result<()> {
    join()?;
    let ret = (|| {
        test_assert!(Network::is_link_up());
        test_assert!(Network::dhcp_supplied_address());
        test_assert!(Network::dhcp_get_binary_ip_address() != 0);

        let ip = Network::dns_resolve_addrress(&Bytes::from("localhost"))?;
        // lwIP layout: network byte order in memory
        test_assert_eq!(ip.addr, u32::from_ne_bytes([127, 0, 0, 1]));
        test_assert_eq!(format!("{ip}"), "127.0.0.1");

        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let port = fake_ntp_server(now)?;
        let ip = Network::dns_resolve_addrress(&Bytes::from("localhost"))?;
        let timestamp = Network::ntp_request(ip, port, 48)?;
        log_debug!(TAG, "NTP from localhost:{port}: {timestamp}");
        test_assert_eq!(timestamp, now as i64);
        Ok(())
    })();
    leave();
    ret
}

/// A missing or dead DS3231 is not a clock to copy into POWMAN: the boot
/// flags the RTC and goes on instead of aborting on the failed read.
fn test_rtc_missing() -> Result<()> {
    let mut i2c = I2C::<{I2C0_INSTANCE}, {I2C_BAUDRATE}>::new();
    i2c.init()?;
    let mut rtc = RTC::shared();
    rtc.set_i2c(i2c);
    rtc.init()?;

    test_assert!(rtc.is_to_synch(), "DS3231 model not readable before unplugging it");
    i2c::with_detached(0, ds3231::Ds3231::I2C_ADDRESS, || {
        test_assert!(rtc.get_rtc_timestamp().is_err(), "read from an unplugged DS3231");
        test_assert!(!rtc.is_to_synch(), "unplugged DS3231 taken as a clock to sync");
        // POWMAN keeps running on its own
        test_assert!(rtc.get_timestamp()? > RTC::MINIMUM_DATE as u64);
        Ok(())
    })?;
    test_assert!(rtc.is_to_synch(), "DS3231 model not plugged back");
    Ok(())
}

pub(crate) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_input_pin_map,
        test_output_pin_map,
        test_relay_feedback,
        test_adc_pin_map,
        test_oc_fault,
        test_rtc_missing,
        test_control_commands,
        test_shield_model,
        test_display_render,
        test_network_offline,
        test_network_ntp,
    );
}

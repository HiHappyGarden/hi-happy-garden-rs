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

use core::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use core::time::Duration;

use osal_rs::log_info;
use osal_rs::os::{System, Thread, ThreadFn};
use osal_rs::os::types::{EventBits, StackType};
use osal_rs::utils::Result;

use crate::apps::sprinkler::DISBURSEMENT_MASK;
use crate::drivers::platform::ThreadPriority;
use crate::drivers::rgb_led::RgbLed;
use crate::apps::config::config_shared;
use crate::traits::rgb_led::{Color, RgbLed as _};
use crate::traits::signal::Signal;
use crate::traits::state::Initializable;

use crate::apps::signals::status::{StatusFlag::*, StatusSignal};
use crate::apps::signals::display::{DisplayFlag, DisplaySignal};


macro_rules! blink_led {
    ($rgb_led:expr, $color:expr) => {

        let time = TIMER.load(Ordering::SeqCst);
        if (time % BLINK_INTERVAL_MS) == 0 {
            BLINK.fetch_xor(true, Ordering::SeqCst);
            TIMER.store(0, Ordering::SeqCst);
        }
        
        if BLINK.load(Ordering::SeqCst) {
             $rgb_led.set_color(&$color);
        } else {
             $rgb_led.set_color(&COLOR_OFF);
        }
    };
}

const APP_TAG: &str = "AppSystemLed";
const THREAD_NAME: &str = "system_led_thr";
const STACK_SIZE: StackType = 512;
const BLINK_INTERVAL_MS: u16 = 500;
const TICK_INTERVAL_MS: u16 = 100; 
static TIMER: AtomicU16 = AtomicU16::new(0);
static BLINK: AtomicBool = AtomicBool::new(false);

/// Status bits of a relay fault, master and system ones included: the LED blinks red.
const ERROR_ZONE_MASK: EventBits = ErrorZoneMaster as EventBits
                | ErrorZoneRelay0 as EventBits
                | ErrorZoneRelay1 as EventBits
                | ErrorZoneRelay2 as EventBits
                | ErrorZoneRelay3 as EventBits
                | ErrorZoneSystem as EventBits;

const COLOR_RED: Color = Color::new(255, 0, 0);
const COLOR_ORANGE: Color = Color::new(255, 165, 0);
const COLOR_GREEN: Color = Color::new(0, 255, 0);
const COLOR_YELLOW: Color = Color::new(255, 128, 0);
const COLOR_BLUE: Color = Color::new(0, 0, 255);
const COLOR_OFF: Color = Color::new(0, 0, 0);

 pub struct SystemLed{
    thread: Thread,  
 }


 impl Initializable for SystemLed {
    fn init(&mut self) -> Result<()> {
        log_info!(APP_TAG, "Init system led");

        self.thread = self.thread.spawn_simple( move || {

            let rgb_led = RgbLed::new();
            rgb_led.set_color(&COLOR_OFF);

            let mut disbursement_visible = false;

            loop {
                let status = StatusSignal::get();
                
                let disbursement_active: bool = status & DISBURSEMENT_MASK != 0;
                let system_ready = Ready.check_signal(status);
                let wifi_ready = config_shared!().get_wifi_config().is_enabled() 
                                        && (WifiReady.check_signal(status) || NtpError.check_signal(status));
                let error = Error.check_signal(status) || status & ERROR_ZONE_MASK != 0;


                let disbursement_permitted = match (system_ready, wifi_ready, disbursement_active, error) {

                    (_, _, _, true) => {
                        blink_led!(rgb_led, COLOR_RED);
                        false
                    }
                    (_, _, true, _) => {
                        blink_led!(rgb_led, COLOR_BLUE);
                        true
                    }
                    (true, false, ..) => {
                        blink_led!(rgb_led, COLOR_YELLOW);
                        false
                    }
                    (true, ..) => {
                        rgb_led.set_color(&COLOR_GREEN);
                        TIMER.store(0, Ordering::SeqCst);
                        false
                    }
                    _ => {
                        //println!(r#"WiFi not ready, blinking orange LED"#);
                        blink_led!(rgb_led, COLOR_ORANGE);
                        false
                    }
                };

                if disbursement_permitted {
                    // sync the disbursement text blink with the LED: Disbursement is a level
                    // flag (set = text visible); on every phase change wake the display now
                    let visible =  disbursement_active && BLINK.load(Ordering::SeqCst);
                    if visible != disbursement_visible {
                        disbursement_visible = visible;
                        if visible {
                            DisplaySignal::set(DisplayFlag::Disbursement as EventBits);
                        } else {
                            DisplaySignal::clear(DisplayFlag::Disbursement as EventBits);
                        }
                        DisplaySignal::set(DisplayFlag::DrawInternal as EventBits);
                    }
                } else {
                    disbursement_visible = false;
                    DisplaySignal::clear(DisplayFlag::Disbursement as EventBits);   
                }

                System::delay_with_to_tick(Duration::from_millis(TICK_INTERVAL_MS as u64));
                TIMER.fetch_add(TICK_INTERVAL_MS as u16, Ordering::SeqCst);
            }
        })?;


        Ok(())
    }
 }

 impl SystemLed {
    pub fn new() -> Self {
        Self {
            thread: Thread::new_with_to_priority(THREAD_NAME, STACK_SIZE, ThreadPriority::Normal),
        }
    }

 }
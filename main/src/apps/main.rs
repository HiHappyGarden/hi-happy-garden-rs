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

#[cfg(feature = "tests")]
pub(super) mod tests;

use core::time::Duration;

use alloc::boxed::Box;
use alloc::sync::Arc;
use osal_rs::{log_debug, log_info};
use osal_rs::os::types::{EventBits, StackType};
use osal_rs::os::{Mutex, MutexFn as _, System, Thread, ThreadFn, ThreadParam};
use osal_rs::utils::{Error, Result};

use crate::apps::config::Config;
use crate::apps::display::{DISPLAY_INPUT, Display};
use crate::apps::parser::Parser;
use crate::apps::signals::display::DisplaySignal;
use crate::apps::signals::error::ErrorSignal;
use crate::apps::signals::status::{StatusFlag, StatusSignal};
use crate::apps::sprinkler::Sprinkler;
use crate::apps::system_led::SystemLed;
use crate::apps::wifi::Wifi;
use crate::apps::config::config_shared;
use crate::drivers::date_time::DateTime;
use crate::drivers::platform::{GpioPeripheral, Hardware, LCDDisplay, ThreadPriority};
use crate::drivers::signals::relay::{shared_mut_relay_signal, shared_relay_signal};
use crate::traits::hardware::HardwareFn;
use crate::traits::relays::ZoneFault;
use crate::traits::rx_tx::SetOnReceive;
use crate::traits::signal::Signal;
use crate::traits::state::Initializable;
use crate::traits::wifi::SetOnWifiChangeStatus;

const APP_TAG: &str = "AppMain";

const THREAD_NAME: &str = "app_main_thr";
const STACK_SIZE: StackType = 1_024 * 2; // 2KB stack size for the main thread
const TICK_INTERVAL_MS: u16 = 100;

macro_rules! set_current_status {
    ($status_old:expr, $status_current:expr, $status:expr) => {
        log_debug!(APP_TAG, "Status change: {:?} -> {:?}", $status_current, $status);
        StatusSignal::clear(StatusFlag::from($status_current).into());
        $status_old = $status_current;
        $status_current = $status;
        StatusSignal::set(StatusFlag::from($status).into());
    };
}

/// States of the main FSM. Plain values, not bits: only the ones other
/// modules look at are published on [`StatusSignal`], see the conversion
/// to [`StatusFlag`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MainState {
    None,
    Startup,
    EnableSystemHandler,
    EnableSession,
    EnableParser,
    EnableDisplay,
    CheckConfig,
    EnableWifi,
    Ready,
    #[allow(dead_code)] // not entered yet
    Error,
    #[allow(dead_code)] // not entered yet
    Reset,
}

impl From<MainState> for StatusFlag {
    /// `StatusFlag::None` (no bit) for the states private to the FSM.
    fn from(state: MainState) -> Self {
        match state {
            MainState::None
            | MainState::Startup
            | MainState::EnableSystemHandler
            | MainState::EnableSession
            | MainState::EnableParser
            | MainState::EnableDisplay => Self::None,
            MainState::CheckConfig => Self::CheckConfig,
            MainState::EnableWifi => Self::EnableWifi,
            MainState::Ready => Self::Ready,
            MainState::Error => Self::Error,
            MainState::Reset => Self::Reset,
        }
    }
}

#[derive(Clone, Copy)]
struct AppMainPtr(usize);

pub(crate) struct AppMain {
    hardware: &'static mut Hardware,
    display: Display<LCDDisplay>,
    wifi: Wifi,
    parser: Parser,
    system_led: SystemLed,
    sprinkler: Sprinkler,
}

unsafe impl Sync for AppMain {}
unsafe impl Send for AppMain {}


impl Initializable for AppMain{
    fn init(&mut self) -> Result<()> {
        log_info!(APP_TAG, "Init app main");

        StatusSignal::init()?;
        ErrorSignal::init()?;
        DisplaySignal::init()?;

        // The callbacks write on the signals above
        Self::set_relay_callbacks();

        Config::shared().get_or_try_init(|| Ok::<_, Error>(Mutex::new(Config::default())))?;


        config_shared!(Error::NullPtr).init()?;
        self.sprinkler.init()?;
        self.system_led.init()?;
        self.parser.init()?;
        self.wifi.init()?;
        self.display.set_enabled_wifi(config_shared!(Error::NullPtr).get_wifi_config().is_enabled());
        self.display.init()?;

        //main FSM thread
        let app_param = AppMainPtr(self as *mut Self as usize); // Pass AppMain pointer as usize to thread
        let mut thread = Thread::new_with_to_priority(THREAD_NAME, STACK_SIZE, ThreadPriority::BelowHigh);

        thread.spawn(Some(Arc::new(app_param)), Self::thread_handler)?;

        Ok(())
    }
}

impl AppMain {
    pub(crate) fn new(hardware: &'static mut Hardware) -> Self {
        
        let display = Display::new( hardware.get_lcd_display(), hardware.get_rtc());
        Self {
            hardware,
            display,
            wifi: Wifi::shared(),
            parser: Parser::new(),
            system_led: SystemLed::new(),
            sprinkler: Sprinkler::new(),
        }
    }

    fn fault_flag(relay: Option<GpioPeripheral>, fault: ZoneFault) -> StatusFlag {
        match (fault.level(), relay) {
            (ZoneFault::WARNING, _) => StatusFlag::None,
            (ZoneFault::ZONE, Some(GpioPeripheral::Relay0)) => StatusFlag::ErrorZoneRelay0,
            (ZoneFault::ZONE, Some(GpioPeripheral::Relay1)) => StatusFlag::ErrorZoneRelay1,
            (ZoneFault::ZONE, Some(GpioPeripheral::Relay2)) => StatusFlag::ErrorZoneRelay2,
            (ZoneFault::ZONE, Some(GpioPeripheral::Relay3)) => StatusFlag::ErrorZoneRelay3,
            (ZoneFault::ZONE, Some(GpioPeripheral::RelayMaster)) => StatusFlag::ErrorZoneMaster,
            _ => StatusFlag::ErrorZoneSystem,
        }
    }

    fn set_relay_callbacks() {
        shared_mut_relay_signal().set_callbacks(
            |relay, fault| {
                log_debug!(APP_TAG, "RelaySignal set callback: relay={:?}, fault={:?}", relay, fault);
                if let Some(fault) = fault {
                    ErrorSignal::set(fault as EventBits);
                    StatusSignal::set(Self::fault_flag(relay, fault).into());
                }
            },
            |relay, fault| {
                if let Some(fault) = fault {
                    let _ = ErrorSignal::set_from_isr(fault as EventBits);
                    let _ = StatusSignal::set_from_isr(Self::fault_flag(relay, fault).into());
                }
            },
            |relay, fault| {
                log_debug!(APP_TAG, "RelaySignal clear callback: relay={:?}, fault={:?}", relay, fault);
                if let Some(fault) = fault {
                    // Shared by the zones: it stays while another one has it
                    if !shared_relay_signal().has_fault(fault) {
                        ErrorSignal::clear(fault as EventBits);
                    }
                    StatusSignal::clear(Self::fault_flag(relay, fault).into());
                }
            },
            |relay, fault| {
                if let Some(fault) = fault {
                    // Shared by the zones: it stays while another one has it
                    if !shared_relay_signal().has_fault(fault) {
                        let _ = ErrorSignal::clear_from_isr(fault as EventBits);
                    }
                    let _ = StatusSignal::clear_from_isr(Self::fault_flag(relay, fault).into());
                }
            },
            |relay, fault| {
                log_debug!(APP_TAG, "RelaySignal clear_all callback: relay={}, fault={}", relay, fault);
                if fault {
                    // Only the relay bits: both signals carry other errors too
                    let faults = ZoneFault::faults(usize::MAX)
                        .into_iter()
                        .flatten()
                        .fold(0, |mask, fault| mask | fault as EventBits);
                    ErrorSignal::clear(faults);
                    StatusSignal::clear(
                        StatusFlag::ErrorZoneMaster as EventBits
                            | StatusFlag::ErrorZoneRelay0 as EventBits
                            | StatusFlag::ErrorZoneRelay1 as EventBits
                            | StatusFlag::ErrorZoneRelay2 as EventBits
                            | StatusFlag::ErrorZoneRelay3 as EventBits
                            | StatusFlag::ErrorZoneSystem as EventBits,
                    );
                }
            },
        );
    }

    fn check_config(status_current: &mut MainState, status_old: &mut MainState) {
        if !config_shared!().get_serial().is_empty() {
            set_current_status!(*status_old, *status_current, MainState::EnableWifi);
        }
    }

    fn thread_handler(_: Box<dyn ThreadFn>, param: Option<ThreadParam>) -> Result<ThreadParam> {
        
        // SAFETY: AppMain lives in static mut APP_MAIN, initialized once at startup. We use raw pointers to avoid borrow checker issues, then convert to 'static refs.
        let me = unsafe { &mut *param // Get the thread parameter
        .as_deref() // Defrence the Option<Arc<dyn Any + Send + Sync>> to Option<&(dyn Any + Send + Sync)>
        .and_then(|param| param.downcast_ref::<AppMainPtr>()) // Option<&(dyn Any + Send + Sync)> to Option<&AppMainPtr>
        .map(|param| param.0 as *mut AppMain) // Get from Option<&AppMainPtr> the usize pointer and convert to *mut AppMain
        .ok_or(Error::Unhandled("Missing AppMain thread param"))? }; // Extract AppMain pointer or return error if missing

        let rtc = me.hardware.get_rtc();

        let mut status_current = MainState::None;
        let mut status_old = MainState::None;


        // SAFETY: AppMain lives in static mut APP_MAIN, initialized once at startup.
        // We use raw pointers to avoid borrow checker issues, then convert to 'static refs.
        unsafe {
            let display_ptr = &raw mut me.display;
            let wifi_ptr = &raw mut me.wifi;
            let hardware_ptr = &raw mut me.hardware;

            loop {
                match status_current {
                    MainState::None => {
                        set_current_status!(status_old, status_current, MainState::Startup);
                    }
                    MainState::Startup => {
                        log_debug!(APP_TAG, "Start MAIN FSM");
                        
                        set_current_status!(status_old, status_current, MainState::EnableSystemHandler);
                    }
                    MainState::EnableSystemHandler => {
                        
                        // (*hardware_ptr).set_on_scheduler_trig(Sprinkler::trigger_handler())?;

                        set_current_status!(status_old, status_current, MainState::EnableSession);
                    }
                    MainState::EnableSession => {
                        set_current_status!(status_old, status_current, MainState::EnableParser);
                    }
                    MainState::EnableParser => {
                        // Set transmit function pointer on parser 
                        Parser::set_uart_transmit(Hardware::uart_transmitter());

                        (*hardware_ptr).set_on_receive(&me.parser);

                        set_current_status!(status_old, status_current, MainState::EnableDisplay);
                    }
                    MainState::EnableDisplay => {
                        // The board keeps these for ever: a ZST forwarder, not `&me.display`
                        (*hardware_ptr).set_button_handler(&DISPLAY_INPUT);
                        (*hardware_ptr).set_encoder_handler(&DISPLAY_INPUT);
                        
                        (&mut *display_ptr).set_on_receive(&me.parser);
                        set_current_status!(status_old, status_current, MainState::CheckConfig);
                    }
                    MainState::CheckConfig => Self::check_config(&mut status_current, &mut status_old),
                    MainState::EnableWifi => {
                        if !config_shared!(Error::NullPtr).get_wifi_config().is_enabled() {
                            log_info!(APP_TAG, "Wifi disabled in config");
                            set_current_status!(status_old, status_current, MainState::Ready);
                            continue;
                        }
                        // Set RTC for wifi
                        (*wifi_ptr).set_rtc((*hardware_ptr).get_rtc());

                        // Set wifi configuration change callback
                        (*hardware_ptr).set_on_wifi_change_status(&mut *wifi_ptr);

                        set_current_status!(status_old, status_current, MainState::Ready);
                    }
                    MainState::Ready => {

                        let now: DateTime = DateTime::from_timestamp_locale(rtc.lock()?.get_timestamp()?, true)?;

                        me.sprinkler.check(now);

                        StatusSignal::set(StatusFlag::Ready.into());
                    },
                    MainState::Error => todo!("handle error, maybe set status to Error and log it"),
                    MainState::Reset => todo!("handle reset, maybe set status to Reset and log it"),
                
                }
                System::delay_with_to_tick(Duration::from_millis(TICK_INTERVAL_MS.into()));
            }
        
        }

    }

}
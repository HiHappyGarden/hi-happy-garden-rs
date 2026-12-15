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
pub(in crate::apps) mod tests;

pub(in crate::apps) mod commons;
pub(in crate::apps) mod zone;
pub(in crate::apps) mod schedule;

use core::mem::self;
use core::sync::atomic::AtomicUsize;
use core::time::Duration;
use core::fmt::Write;

use alloc::vec::Vec;
use at_parser_rs::AtError;
use at_parser_rs::context::AtContext;
use osal_rs::{log_error, log_info};
use osal_rs::os::types::{EventBits, StackType, UBaseType};
use osal_rs::os::{BytesHasLen, QueueStreamed, QueueStreamedFn as _, Thread, ThreadFn as _, ToTick, Mutex, MutexFn as _, System};
use osal_rs::utils::{Error, OnceBox, OsalRsBool, Result};
use osal_rs_serde::{Deserialize, Serialize};
use osal_rs::utils::Bytes;

use crate::apps::DISPLAY_INPUT_MAX_SIZE;
use crate::apps::parser::{Parser, at_cmd_response};
use crate::apps::signals::status::{StatusFlag, StatusSignal};
use crate::apps::sprinkler::commons::Status;
use crate::apps::sprinkler::schedule::{Schedule, ScheduleController, ScheduleZone};
use crate::apps::sprinkler::zone::{Zone, ZoneController, ZoneRelay};
use crate::drivers::date_time::DateTime;
use crate::drivers::platform::{GpioPeripheral, ThreadPriority};
use crate::drivers::relays::Relays;
use crate::traits::relays::Relays as _;
use crate::traits::signal::Signal;
use crate::traits::state::Initializable;

const APP_TAG: &str = "AppSprinkler";

static SELECTED_SCHEDULE: AtomicUsize = AtomicUsize::new(0);

static QUEUE_ZONES: OnceBox<QueueStreamed<SprinklerTriggerData>> = OnceBox::new();

static DATETIME_NOW: OnceBox<Mutex<DateTime>> = OnceBox::new();

static mut CONTROLLER: SprinklerController = SprinklerController;

const THREAD_NAME: &str = "app_sprinkler_thr";
const STACK_SIZE: StackType = 1_024;
const SLEEP_PERIOD: Duration = Duration::from_millis(1_000);
/// Longest wait of `AT+SPK=sp` for the thread: one fetch timeout plus
/// switching the relays off
const FORCED_STOP_TIMEOUT: Duration = Duration::from_millis(3_000);
const FORCED_STOP_POLL: Duration = Duration::from_millis(50);

pub (super) const DISBURSEMENT_MASK: EventBits = 
                StatusFlag::DisbursementZoneRelay0 as EventBits
                | StatusFlag::DisbursementZoneRelay1 as EventBits
                | StatusFlag::DisbursementZoneRelay2 as EventBits
                | StatusFlag::DisbursementZoneRelay3 as EventBits;

#[derive(Debug)]
pub(in crate::apps) struct Sprinkler {
    schedule_controller: &'static mut ScheduleController,
    zone_controller: &'static mut ZoneController,
    thread: Thread,
}

impl Initializable for Sprinkler {
    fn init(&mut self) -> Result<()> {
        log_info!(APP_TAG, "Init app sprinkler");
        
        QUEUE_ZONES.get_or_try_init(|| {
            QueueStreamed::<SprinklerTriggerData>::new(
                (ScheduleController::SIZE * ZoneController::SIZE) as UBaseType,
                SprinklerTriggerData::SERIALIZED_SIZE as UBaseType)
        })?;



        let _ = DATETIME_NOW.get_or_try_init(|| {
            Ok::<_, Error<'static>>(
                Mutex::new(DateTime::from_timestamp(0)?)
            )
        });
        


        self.zone_controller.init()?;
        self.schedule_controller.init()?;

           
        self.thread = self.thread.spawn_simple( || {

            let mut sprinkler_trigger_data_vector: Vec::<SprinklerTriggerData> = Vec::<SprinklerTriggerData>::new();

            loop {
                let mut data = SprinklerTriggerData::default();
                let fetched = QUEUE_ZONES.get().unwrap().fetch(&mut data, SLEEP_PERIOD.to_ticks()).is_ok();

                if StatusSignal::get() & StatusFlag::DisbursementForcedStop as EventBits != 0 {
                    // the item just fetched (if any) is dropped together with the others
                    Self::forced_stop(&mut sprinkler_trigger_data_vector);
                    continue;
                }

                if fetched && data.status == Status::ACTIVE && data.duration > 0 {
                    sprinkler_trigger_data_vector.push(data);
                }

                // a full SLEEP_PERIOD has elapsed only when fetch timed out
                Self::step(&mut sprinkler_trigger_data_vector, !fetched);
            }
        })?;


        Ok(())
    }
}

impl Default for Sprinkler {

    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl Sprinkler {
    const FILE_NAME: &'static str = "sprinkler.json";

    pub(in crate::apps) fn new() -> Self {
        Self {
            schedule_controller: ScheduleController::shared(),
            zone_controller: ZoneController::shared(),
            thread: Thread::new_with_to_priority(THREAD_NAME, STACK_SIZE, ThreadPriority::High)
        }
    }

    pub(in crate::apps) fn check(&mut self, now: DateTime) {

        let status = StatusSignal::get();

    
        let Some(datetime) = DATETIME_NOW.get() else {
            return;
        };

        *datetime.lock().unwrap() = now;
        

        if (status & DISBURSEMENT_MASK) != 0 {
            return;
        }

        // re-arm the schedules that ran (or were stopped) once their time
        // window is over: inside it they would start again
        for schedule in self.schedule_controller.into_iter() {
            if schedule.status == Status::RUN && !schedule.matches(&now) {
                schedule.status = Status::ACTIVE;
            }
        }

        'main_loop: for schedule in self.schedule_controller.into_iter() {
            if schedule.executable(&now) {
                if schedule.status == Status::ACTIVE {

                    if !Self::handle_schedule_not_running(schedule, now) {
                        continue 'main_loop;
                    }

                }
                
                break;
            }
        }
    }


    /// Waters `zone` for `minutes` from the manual screen: queued like a
    /// schedule zone, so it waits for the zones already running. Zero
    /// minutes does nothing; an inactive zone is refused, as the schedules
    /// skip it.
    pub(in crate::apps) fn start_manual(zone_relay: ZoneRelay, minutes: u8, now: DateTime) -> Result<()> {
        if minutes == 0 {
            return Ok(());
        }

        let zone = &ZoneController::shared()[u8::from(zone_relay) as usize];
        if zone.zone_relay != zone_relay || zone.status != Status::ACTIVE {
            log_error!(APP_TAG, "Manual watering: zone {:?} not active", zone_relay);
            return Err(Error::Unhandled("zone not active"));
        }

        let data = SprinklerTriggerData {
            zone: zone.clone(),
            start: now,
            duration: minutes as u16 * DateTime::SECONDS_PER_MINUTE as u16,
            status: Status::ACTIVE,
            weight: zone.weight,
        };
        log_info!(APP_TAG, "Manual watering: zone {:?} for {} min", zone_relay, minutes);
        QUEUE_ZONES.get().ok_or(Error::NullPtr)?.post(&data, Duration::from_millis(100).to_ticks())
    }

    fn handle_schedule_not_running(schedule: &mut Schedule, now: DateTime) -> bool{
        //let zones = &mut QUEUE_ZONES.get().unwrap().lock().unwrap();

        let mut sprinkler_trigger_data_vector = Vec::<SprinklerTriggerData>::new();

        for (i, ScheduleZone { relay: zone_relay, minutes }) in schedule.into_iter().enumerate() {

            let zone = &mut ZoneController::shared()[i];

            if zone.zone_relay != zone_relay {
                return false;
            }

            if minutes > 0 && zone.status == Status::ACTIVE {
                sprinkler_trigger_data_vector.push(SprinklerTriggerData {
                    zone: zone.clone(),
                    start: now.clone(),
                    duration: minutes as u16 * DateTime::SECONDS_PER_MINUTE as u16,
                    status: Status::ACTIVE,
                    weight: zone.weight
                });
            }
        }

        sprinkler_trigger_data_vector.sort_by(|a, b| a.weight.cmp(&b.weight));

        for data in sprinkler_trigger_data_vector.iter() {
            let _ = QUEUE_ZONES.get().unwrap().post(&data.clone(), Duration::from_millis(100).to_ticks());
        }

        schedule.status = Status::RUN;
        true
    }

    /// Advances the disbursement FIFO by one loop: only its head is watered.
    /// A finished zone is removed and the next one is opened in the same
    /// step, so `DISBURSEMENT_MASK` never drops to zero in between (`check`
    /// relies on it) and two valves are never open together.
    fn step(fifo: &mut Vec<SprinklerTriggerData>, elapsed: bool) {
        let Some(current) = fifo.first_mut() else {
            return;
        };

        if current.status == Status::ACTIVE {
            Self::start_head(fifo);
            return;
        }

        if elapsed {
            current.duration = current.duration.saturating_sub(SLEEP_PERIOD.as_secs() as u16);
        }

        if current.duration > 0 {
            return;
        }

        let finished = fifo.remove(0).zone.zone_relay;

        match fifo.first_mut() {
            // Same relay: it stays closed
            Some(next) if next.zone.zone_relay == finished => next.status = Status::RUN,
            Some(next) => {
                // Closed first, its flag still up: switching off takes the
                // feedback check, and DISBURSEMENT_MASK must not drop to zero.
                // Then the flags swap, next raised first, overlapping only
                // between two calls
                Self::switch_relay(finished, false);
                StatusSignal::set(Self::relay_flag(next.zone.zone_relay) as EventBits);
                StatusSignal::clear(Self::relay_flag(finished) as EventBits);
                Self::start_head(fifo);
            }
            None => {
                Self::set_relay(finished, false);
            }
        }
    }

    /// Opens the zone at the head of the FIFO. A zone `Relays` refuses to
    /// open (a fault of documents/hardware_shield.md §7, or no 24 V) is
    /// dropped and the next one is tried, so one faulty zone does not stop
    /// the rest of the schedule.
    fn start_head(fifo: &mut Vec<SprinklerTriggerData>) {
        while let Some(head) = fifo.first_mut() {
            head.status = Status::RUN;
            let relay = head.zone.zone_relay;
            if Self::set_relay(relay, true) {
                return;
            }
            log_error!(APP_TAG, "Zone {:?} not started, skipped", relay);
            fifo.remove(0);
        }
    }

    #[inline]
    fn relay_flag(relay: ZoneRelay) -> StatusFlag {
        match relay {
            ZoneRelay::Relay0 => StatusFlag::DisbursementZoneRelay0,
            ZoneRelay::Relay1 => StatusFlag::DisbursementZoneRelay1,
            ZoneRelay::Relay2 => StatusFlag::DisbursementZoneRelay2,
            ZoneRelay::Relay3 => StatusFlag::DisbursementZoneRelay3,
        }
    }

    /// Drives one zone relay and its `Disbursement*` status flag together,
    /// so the flags always mirror the GPIO outputs. Returns whether
    /// `Relays` did it: a zone that does not open keeps its flag down.
    fn set_relay(relay: ZoneRelay, on: bool) -> bool {
        let flag = Self::relay_flag(relay);

        if on {
            StatusSignal::set(flag as EventBits);
            let done = Self::switch_relay(relay, true);
            if !done {
                StatusSignal::clear(flag as EventBits);
            }
            done
        } else {
            // Down whatever happens: a relay that does not open (welded) has
            // already made Relays cut K5 off
            let done = Self::switch_relay(relay, false);
            StatusSignal::clear(flag as EventBits);
            done
        }
    }

    /// The relay alone, flags untouched: whether `Relays` did it.
    fn switch_relay(relay: ZoneRelay, on: bool) -> bool {
        let gpio = match relay {
            ZoneRelay::Relay0 => GpioPeripheral::Relay0,
            ZoneRelay::Relay1 => GpioPeripheral::Relay1,
            ZoneRelay::Relay2 => GpioPeripheral::Relay2,
            ZoneRelay::Relay3 => GpioPeripheral::Relay3,
        };
        Relays::shared().set_relay_state(gpio, on) == OsalRsBool::True
    }

    /// Handles [`StatusFlag::DisbursementForcedStop`]: closes every relay,
    /// drops the running and the still queued zones, then acknowledges the
    /// request by clearing the flag.
    fn forced_stop(running: &mut Vec<SprinklerTriggerData>) {
        log_info!(APP_TAG, "Disbursement forced stop");

        for relay in [ZoneRelay::Relay0, ZoneRelay::Relay1, ZoneRelay::Relay2, ZoneRelay::Relay3] {
            Self::set_relay(relay, false);
        }

        running.clear();

        let queue = QUEUE_ZONES.get().unwrap();
        let mut data = SprinklerTriggerData::default();
        while queue.fetch(&mut data, 0).is_ok() {}

        StatusSignal::clear(StatusFlag::DisbursementForcedStop as EventBits);
    }

}


#[derive(Clone, Debug, Serialize, Deserialize)]
struct SprinklerTriggerData {
    zone: Zone,
    start: DateTime,
    duration: u16,
    weight: u8,
    status: Status
}

impl BytesHasLen for SprinklerTriggerData {
    #[inline]
    fn len(&self) -> usize {
        Self::SERIALIZED_SIZE
    }
}

impl SprinklerTriggerData {
    /// Worst-case size on the osal-rs-serde binary wire format, used as fixed
    /// queue message size. `size_of::<Self>()` is not enough: `Bytes<N>` is
    /// sent as u32 length + up to N bytes.
    ///
    /// * `zone`: u32 len + description + zone_relay + weight + status (u8)
    /// * `start`: year (i32) + month, mday, wday, hour, minute, second (u8)
    ///   + millis (u16) + 2 bool
    /// * `duration` (u16) + `weight` + `status` (u8)
    const SERIALIZED_SIZE: usize =
        (mem::size_of::<u32>() + DISPLAY_INPUT_MAX_SIZE + 3)
        + (mem::size_of::<i32>() + 6 + mem::size_of::<u16>() + 2)
        + (mem::size_of::<u16>() + 2);
}

impl Default for SprinklerTriggerData {
    fn default() -> Self {
        Self {
            zone: Zone::new(ZoneRelay::Relay0),
            start: DateTime::default(),
            duration: 0,
            weight: 0,
            status: Status::UNACTIVE,
        }
    }
}


pub(in crate::apps)  struct SprinklerController;

impl AtContext<{Parser::CMD_SIZE}> for SprinklerController {
    //AT+SPK?
    fn query(&mut self, at_response: &'static str) -> at_parser_rs::AtResult<'_, {Parser::CMD_SIZE}> {
        
        let status = StatusSignal::get();

        let ret =  match (
            StatusFlag::DisbursementZoneRelay0.check_signal(status),
            StatusFlag::DisbursementZoneRelay1.check_signal(status),
            StatusFlag::DisbursementZoneRelay2.check_signal(status),
            StatusFlag::DisbursementZoneRelay3.check_signal(status)
        ) {
            (true, false, false, false) => 0,
            (false, true, false, false) => 1,
            (false, false, true, false) => 2,
            (false, false, false, true) => 3,
            (..) => -1,
        };

        let mut response = Bytes::<{Parser::CMD_SIZE}>::new();
        let _ = write!(response, "{ret}\r\n");

        Ok((at_response, response))
    }

    //AT+SPK=?
    #[inline]
    fn test(&mut self, at_response: &'static str) -> at_parser_rs::AtResult<'_, {Parser::CMD_SIZE}> {
        Ok(at_cmd_response!(at_response; "st,<value>,<minutes> | sp")) 
    }

    //AT+SPK=st,<zone_relay>,<minutes> | AT+SPK=sp
    fn set(&mut self, at_response: &'static str, args: at_parser_rs::Args) -> at_parser_rs::AtResult<'_, {Parser::CMD_SIZE}> {
        if StatusSignal::get() & <StatusFlag as Into<EventBits>>::into(StatusFlag::UserLogged) == 0 {
            return Err((at_response, AtError::Unhandled(Parser::NOT_LOGGED_RESPONSE)));
        }

        let cmd = args.get(0).ok_or((at_response, AtError::InvalidArgs))?;

        match cmd.as_ref() {
            "st" => { // start
                let zone_relay: u8 = args.get(1).ok_or((at_response, AtError::InvalidArgs))?
                    .parse().map_err(|_| (at_response, AtError::InvalidArgs))?;

                if zone_relay >= ZoneController::SIZE as u8 {
                    return Err((at_response, AtError::InvalidArgs));
                }

                let minutes: u8 = args.get(2).ok_or((at_response, AtError::InvalidArgs))?
                    .parse().map_err(|_| (at_response, AtError::InvalidArgs))?;

                let zone = ZoneRelay::from(zone_relay as u8);
                let now =  *DATETIME_NOW.get().unwrap().lock().unwrap();
                Sprinkler::start_manual(zone, minutes, now).map_err(|_| (at_response, AtError::InvalidArgs))?;

                Ok(at_cmd_response!(at_response; ""))
            }
            "sp" => { // stop
                // Handled by the sprinkler thread, the owner of the FIFO:
                // stopping from here would leave the running zone in it
                let stop = StatusFlag::DisbursementForcedStop as EventBits;
                StatusSignal::set(stop);

                let mut waited = Duration::ZERO;
                while StatusSignal::get() & stop != 0 {
                    if waited >= FORCED_STOP_TIMEOUT {
                        log_error!(APP_TAG, "Forced stop not acknowledged");
                        return Err((at_response, AtError::Unhandled("stop not acknowledged")));
                    }
                    System::delay_with_to_tick(FORCED_STOP_POLL);
                    waited += FORCED_STOP_POLL;
                }

                Ok(at_cmd_response!(at_response; ""))
            }
            _ => Err((at_response, AtError::InvalidArgs)),
        }

    }
}


impl SprinklerController {
    pub(in crate::apps) const AT_CMD: &'static str = "AT+SPK";
    pub(in crate::apps) const AT_RESP: &'static str = "+SPK: ";


    pub(in crate::apps) const fn shared() -> &'static mut Self {
        unsafe {&mut * &raw mut CONTROLLER }
    }
}
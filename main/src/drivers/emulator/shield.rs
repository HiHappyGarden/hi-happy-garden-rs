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

//! The valve side of the shield (`documents/hardware_shield.md` §5.2–5.5,
//! §7): the master relay K5 feeding the valve bus, the zone relays K1–K4,
//! the valves on their outputs, the Hall current sensor on the common return
//! and the overcurrent comparator.
//!
//! [`update`] is called by the GPIO model on every relay output or supply
//! change and gives back what the shield puts on the feedback and `OcFault`
//! pins; [`valve_current_raw`] is the ADC0 reading at the time of the call,
//! a 50 Hz sine around the offset, so a firmware sampling 100 ms gets the
//! RMS of the loads that are drawing.
//!
//! Faults are injected per load (a zone or K5 with the master valve) and
//! act only when they make sense: a shorted valve trips the comparator when
//! its output gets live, not before.

use alloc::format;
use alloc::string::String;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::lock;

/// Zones on the shield, K1–K4
pub(super) const ZONES: usize = 4;

/// ADC offset of the current sensor at 0 A: 1.65 V on the 3.3 V / 12 bit ADC
pub(super) const CURRENT_OFFSET: u16 = 2_048;

/// ACS724 ±5 A, 400 mV/A, through the ×0.66 divider: 264 mV/A
const COUNTS_PER_AMP: f64 = 328.0;

/// DC bus at 34 V through the 100k / 8.2k divider (§5.5)
pub(super) const SUPPLY_NOMINAL: u16 = 3_200;

/// 20 V, the lowest input of the buck (§4.1): below it the valve bus is
/// taken as unpowered
pub(super) const SUPPLY_MIN: u16 = 1_880;

/// Holding current of a valve, and of the master valve: one zone plus MV
/// is the 0.6 A of §7.1
pub(super) const DEFAULT_LOAD_MA: u32 = 300;

/// Upper bound of a configured load
pub(super) const MAX_LOAD_MA: u32 = 5_000;

/// A solenoid draws more until its plunger pulls in
const INRUSH_FACTOR: f64 = 2.5;
const INRUSH_TIME: Duration = Duration::from_millis(150);

/// Through a shorted output, limited by the wiring and the PTC: well past
/// the 1.5 A peak of the comparator
const SHORT_CURRENT_MA: u32 = 3_000;

/// Mains frequency of the 24 VAC valve supply
const MAINS_HZ: f64 = 50.0;

/// What can go wrong with a load
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Fault {
    None,
    /// The valve, or its wiring, shorts the output once it is fed
    Short,
    /// Valve disconnected: voltage on the output, no current
    Open,
    /// The relay contact never closes (dead coil, burnt contact)
    NoClose,
    /// The relay contact never opens
    Welded,
}

impl Fault {
    pub(super) fn parse(word: &str) -> Option<Self> {
        match word {
            "none" => Some(Fault::None),
            "short" => Some(Fault::Short),
            "open" => Some(Fault::Open),
            "noclose" => Some(Fault::NoClose),
            "welded" => Some(Fault::Welded),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Fault::None => "-",
            Fault::Short => "short",
            Fault::Open => "open",
            Fault::NoClose => "noclose",
            Fault::Welded => "welded",
        }
    }
}

/// A zone (0-based) or K5 with the master valve on its output
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Load {
    Zone(usize),
    Master,
}

impl Load {
    /// `master` or a zone number, 1-based as on the control channel
    pub(super) fn parse(word: &str) -> Option<Self> {
        if word == "master" {
            return Some(Load::Master);
        }
        let zone = word.parse::<usize>().ok()?.checked_sub(1)?;
        (zone < ZONES).then_some(Load::Zone(zone))
    }
}

#[derive(Clone, Copy)]
struct LoadState {
    fault: Fault,
    load_ma: u32,
    /// Since when the load draws current, `None` while it does not
    drawing_since: Option<Instant>,
}

impl LoadState {
    const DEFAULT: LoadState = LoadState { fault: Fault::None, load_ma: DEFAULT_LOAD_MA, drawing_since: None };

    /// The contact, whatever the coil is told
    fn closed(&self, commanded: bool) -> bool {
        match self.fault {
            Fault::Welded => true,
            Fault::NoClose => false,
            _ => commanded,
        }
    }

    fn set_drawing(&mut self, drawing: bool, now: Instant) {
        if !drawing {
            self.drawing_since = None;
        } else if self.drawing_since.is_none() {
            self.drawing_since = Some(now);
        }
    }

    fn current_ma(&self, now: Instant) -> f64 {
        let Some(since) = self.drawing_since else {
            return 0.0;
        };
        let inrush = if now.duration_since(since) < INRUSH_TIME { INRUSH_FACTOR } else { 1.0 };
        self.load_ma as f64 * inrush
    }
}

/// State of the valve bus, after K5
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Bus {
    /// K5 open
    Off,
    /// K5 closed but no 24 V
    NoSupply,
    /// Fed, the voltage collapsed on a short
    Short,
    /// Fed and healthy
    Live,
}

struct Shield {
    master: LoadState,
    zones: [LoadState; ZONES],
    bus: Bus,
    /// K5 coil as last commanded
    master_on: bool,
    /// Times the K5 coil was energized since power up
    master_closings: u32,
}

static SHIELD: Mutex<Shield> = Mutex::new(Shield {
    master: LoadState::DEFAULT,
    zones: [LoadState::DEFAULT; ZONES],
    bus: Bus::Off,
    master_on: false,
    master_closings: 0,
});

impl Shield {
    fn load(&mut self, load: Load) -> &mut LoadState {
        match load {
            Load::Master => &mut self.master,
            Load::Zone(zone) => &mut self.zones[zone],
        }
    }
}

/// Relay coils as the firmware drives them
pub(super) struct Outputs {
    pub(super) master: bool,
    pub(super) zones: [bool; ZONES],
}

/// Levels the shield puts on the input pins
pub(super) struct Wiring {
    /// Zone feedback, active low: false while the zone output is live
    pub(super) feedback: [bool; ZONES],
    /// Overcurrent comparator, active low: false on a short
    pub(super) oc: bool,
}

/// Recomputes the shield from the relay coils and the supply reading.
pub(super) fn update(outputs: &Outputs, supply_raw: u16) -> Wiring {
    let now = Instant::now();
    let mut shield = lock(&SHIELD);

    if outputs.master && !shield.master_on {
        shield.master_closings += 1;
    }
    shield.master_on = outputs.master;

    let master_closed = shield.master.closed(outputs.master);
    let zone_closed: [bool; ZONES] = core::array::from_fn(|zone| shield.zones[zone].closed(outputs.zones[zone]));

    let fed = master_closed && supply_raw >= SUPPLY_MIN;
    // MV sits on the K5 output, each valve on its zone output
    let shorted = fed
        && (shield.master.fault == Fault::Short
            || shield.zones.iter().zip(zone_closed).any(|(zone, closed)| closed && zone.fault == Fault::Short));

    shield.bus = match (master_closed, fed, shorted) {
        (false, _, _) => Bus::Off,
        (true, false, _) => Bus::NoSupply,
        (true, true, true) => Bus::Short,
        (true, true, false) => Bus::Live,
    };
    let live = shield.bus == Bus::Live;

    let mv_drawing = live && shield.master.fault != Fault::Open;
    shield.master.set_drawing(mv_drawing, now);
    for (zone, closed) in shield.zones.iter_mut().zip(zone_closed) {
        zone.set_drawing(live && closed && zone.fault != Fault::Open, now);
    }

    Wiring {
        // 10k pull-up to 3V3, LTV-814 to ground while the zone output is live
        feedback: core::array::from_fn(|zone| !(live && zone_closed[zone])),
        oc: !shorted,
    }
}

/// RMS current through the sensor, in mA.
pub(super) fn current_rms_ma() -> u32 {
    let now = Instant::now();
    let shield = lock(&SHIELD);
    if shield.bus == Bus::Short {
        return SHORT_CURRENT_MA;
    }
    let total = shield.master.current_ma(now) + shield.zones.iter().map(|zone| zone.current_ma(now)).sum::<f64>();
    total as u32
}

/// ADC0 reading at this instant: the offset plus the 50 Hz current.
pub(super) fn valve_current_raw() -> u16 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let t = EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64();

    let peak = current_rms_ma() as f64 / 1_000.0 * core::f64::consts::SQRT_2 * COUNTS_PER_AMP;
    let raw = CURRENT_OFFSET as f64 + peak * (2.0 * core::f64::consts::PI * MAINS_HZ * t).sin();
    raw.round().clamp(0.0, 4_095.0) as u16
}

/// Injects `fault` on `load`; `Fault::None` repairs it.
pub(super) fn set_fault(load: Load, fault: Fault) {
    lock(&SHIELD).load(load).fault = fault;
}

/// Holding current of the valve on `load`.
pub(super) fn set_load(load: Load, load_ma: u32) {
    lock(&SHIELD).load(load).load_ma = load_ma.min(MAX_LOAD_MA);
}

pub(super) fn fault(load: Load) -> Fault {
    lock(&SHIELD).load(load).fault
}

/// Times the firmware closed K5 since power up, however briefly.
#[cfg(feature = "tests")]
pub(super) fn master_closings() -> u32 {
    lock(&SHIELD).master_closings
}

pub(super) fn bus() -> Bus {
    lock(&SHIELD).bus
}

/// Repairs every load.
pub(super) fn reset_faults() {
    let mut shield = lock(&SHIELD);
    shield.master.fault = Fault::None;
    shield.zones.iter_mut().for_each(|zone| zone.fault = Fault::None);
}

/// Repairs every load and puts back the default valves.
pub(super) fn reset() {
    let mut shield = lock(&SHIELD);
    let reset = |load: &mut LoadState| {
        load.fault = Fault::None;
        load.load_ma = DEFAULT_LOAD_MA;
    };
    reset(&mut shield.master);
    shield.zones.iter_mut().for_each(reset);
}

/// Faults and loads, one line each, for the status command.
pub(super) fn describe() -> String {
    let shield = lock(&SHIELD);
    let faults = shield
        .zones
        .iter()
        .enumerate()
        .map(|(zone, load)| format!(" {}:{}", zone + 1, load.fault.name()))
        .collect::<String>();
    let loads = shield
        .zones
        .iter()
        .enumerate()
        .map(|(zone, load)| format!(" {}:{}", zone + 1, load.load_ma))
        .collect::<String>();
    let bus = match shield.bus {
        Bus::Off => "off",
        Bus::NoSupply => "NO SUPPLY",
        Bus::Short => "SHORT",
        Bus::Live => "live",
    };
    format!(
        "faults     master:{}{faults}\nloads      master:{}{loads} (mA)\nbus        {bus}",
        shield.master.fault.name(),
        shield.master.load_ma
    )
}

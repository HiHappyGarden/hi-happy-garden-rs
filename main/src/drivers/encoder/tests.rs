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

//! Encoder driver tests: the quadrature decoding and the interrupt handlers,
//! called directly. `Hardware::init` created the event group; nobody waits
//! on it while the tests run.

use core::sync::atomic::Ordering;

use osal_rs::os::types::EventBits;
use osal_rs::os::{EventGroupFn, System, SystemFn};
use osal_rs::utils::{Error, Result};

use super::{
    BUTTON_DEBOUNCE_TIME, BUTTON_IS_PRESSED, DEBOUNCE_TIME, ENCODER_STATE, EVENT_HANDLER, Encoder,
    LAST_BUTTON_INTERRUPT_TIME, LAST_CCW_INTERRUPT_TIME, LAST_CW_INTERRUPT_TIME, encoder_button_isr, encoder_ccw_isr,
    encoder_cw_isr, encoder_events::*, quadrature_delta,
};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::button::ButtonState;
use crate::traits::encoder::SetRotatableAndClickable;

const TAG: &str = "EncoderTests";

const EVENTS: EventBits = ENCODER_PRESSED | ENCODER_RELEASED | ENCODER_CCW_RISE | ENCODER_CCW_FALL | ENCODER_CW_RISE | ENCODER_CW_FALL;

/// Phases as `(CCW << 1) | CW`, one detent (two edges) per pair.
const CW_CYCLE: [u8; 5] = [0b00, 0b01, 0b11, 0b10, 0b00];
const CCW_CYCLE: [u8; 5] = [0b00, 0b10, 0b11, 0b01, 0b00];

/// Runs `test` from an idle encoder, then puts the driver state back.
fn with_encoder_restored(test: impl FnOnce() -> Result<()>) -> Result<()> {
    let events = EVENT_HANDLER.get().ok_or(Error::NullPtr)?;
    let state = ENCODER_STATE.load(Ordering::Relaxed);
    let pressed = BUTTON_IS_PRESSED.load(Ordering::Relaxed);
    let last = [&LAST_BUTTON_INTERRUPT_TIME, &LAST_CCW_INTERRUPT_TIME, &LAST_CW_INTERRUPT_TIME].map(|t| t.load(Ordering::Relaxed));
    ENCODER_STATE.store(ENCODER_NONE, Ordering::Relaxed);
    BUTTON_IS_PRESSED.store(false, Ordering::Relaxed);
    for t in [&LAST_BUTTON_INTERRUPT_TIME, &LAST_CCW_INTERRUPT_TIME, &LAST_CW_INTERRUPT_TIME] {
        t.store(0, Ordering::Relaxed);
    }
    events.clear(EVENTS);
    // The handler takes an edge as a bounce until BUTTON_DEBOUNCE_TIME ticks after the
    // last one, stored as 0: the emulator clock starts at 0 on its first read
    if System::get_tick_count() < BUTTON_DEBOUNCE_TIME {
        System::delay(BUTTON_DEBOUNCE_TIME);
    }

    let ret = test();

    ENCODER_STATE.store(state, Ordering::Relaxed);
    BUTTON_IS_PRESSED.store(pressed, Ordering::Relaxed);
    for (t, v) in [&LAST_BUTTON_INTERRUPT_TIME, &LAST_CCW_INTERRUPT_TIME, &LAST_CW_INTERRUPT_TIME].into_iter().zip(last) {
        t.store(v, Ordering::Relaxed);
    }
    events.clear(EVENTS);
    ret
}

/// Bits raised from the interrupt reach the event group through the timer
/// task: give it time to run.
fn raised() -> Result<EventBits> {
    System::delay(5);
    let events = EVENT_HANDLER.get().ok_or(Error::NullPtr)?;
    let bits = events.get() & EVENTS;
    events.clear(EVENTS);
    Ok(bits)
}

fn total(cycle: &[u8]) -> i8 {
    cycle.windows(2).map(|w| quadrature_delta(w[0], w[1])).sum()
}

fn test_quadrature_delta() -> Result<()> {
    for w in CW_CYCLE.windows(2) {
        test_assert_eq!(quadrature_delta(w[0], w[1]), 1, "{:02b} -> {:02b} not clockwise", w[0], w[1]);
    }
    for w in CCW_CYCLE.windows(2) {
        test_assert_eq!(quadrature_delta(w[0], w[1]), -1, "{:02b} -> {:02b} not counter-clockwise", w[0], w[1]);
    }
    // A full cycle is two detents (the thread emits a step every 2 edges)
    test_assert_eq!(total(&CW_CYCLE), 4);
    test_assert_eq!(total(&CCW_CYCLE), -4);

    // No change and skipped states (both phases flipped) count nothing
    for state in 0..4 {
        test_assert_eq!(quadrature_delta(state, state), 0);
        test_assert_eq!(quadrature_delta(state, state ^ 0b11), 0, "{state:02b}: skipped state counted");
    }
    // A bounce back and forth cancels out
    test_assert_eq!(total(&[0b00, 0b01, 0b00, 0b01, 0b00]), 0);
    Ok(())
}

fn test_button_isr() -> Result<()> {
    with_encoder_restored(|| {
        let encoder = Encoder::shared();
        // A press, then a bounce within the debounce time
        encoder_button_isr();
        encoder_button_isr();
        test_assert!(encoder.get_state() == ButtonState::Pressed, "no press, or the bounce taken as a release");
        test_assert_eq!(raised()?, ENCODER_PRESSED);

        System::delay(BUTTON_DEBOUNCE_TIME);
        encoder_button_isr();
        test_assert!(encoder.get_state() == ButtonState::Released);
        test_assert_eq!(raised()?, ENCODER_RELEASED);
        Ok(())
    })
}

/// Each phase alternates fall and rise, and leaves the other bits alone.
fn test_phase_isr() -> Result<()> {
    with_encoder_restored(|| {
        encoder_button_isr();
        raised()?;

        for (isr, fall, rise) in [
            (encoder_cw_isr as extern "C" fn(), ENCODER_CW_FALL, ENCODER_CW_RISE),
            (encoder_ccw_isr as extern "C" fn(), ENCODER_CCW_FALL, ENCODER_CCW_RISE),
        ] {
            // An edge, then a bounce within the debounce time
            isr();
            isr();
            test_assert_eq!(raised()?, fall, "first edge is not a fall, or the bounce raised a rise");
            test_assert!(ENCODER_STATE.load(Ordering::Relaxed) & fall != 0);

            System::delay(DEBOUNCE_TIME);
            isr();
            test_assert_eq!(raised()?, rise, "second edge is not a rise");
            let state = ENCODER_STATE.load(Ordering::Relaxed);
            test_assert!(state & rise != 0 && state & fall == 0, "state {state:#x}");
            test_assert!(state & ENCODER_PRESSED != 0, "rotation dropped the button state");
            System::delay(DEBOUNCE_TIME);
        }
        Ok(())
    })
}

pub(in crate::drivers) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_quadrature_delta,
        test_button_isr,
        test_phase_isr,
    );
}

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

//! Button driver tests: the interrupt handler, called directly, alternates
//! press and release and drops the bounces. `Hardware::init` created the
//! event group; nobody waits on it while the tests run.

use core::sync::atomic::Ordering;

use osal_rs::os::types::EventBits;
use osal_rs::os::{EventGroupFn, System, SystemFn};
use osal_rs::utils::{Error, Result};

use super::{BUTTON_STATE, Button, DEBOUNCE_TIME, EVENT_HANDLER, LAST_INTERRUPT_TIME, button_isr, button_events::*};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::button::{ButtonState, SetClickable};

const TAG: &str = "ButtonTests";

const EVENTS: EventBits = BUTTON_PRESSED | BUTTON_RELEASED;

/// Runs `test` from a released button, then puts the driver state back.
fn with_button_restored(test: impl FnOnce() -> Result<()>) -> Result<()> {
    let events = EVENT_HANDLER.get().ok_or(Error::NullPtr)?;
    let state = BUTTON_STATE.load(Ordering::Relaxed);
    let last = LAST_INTERRUPT_TIME.load(Ordering::Relaxed);
    BUTTON_STATE.store(BUTTON_NONE, Ordering::Relaxed);
    LAST_INTERRUPT_TIME.store(0, Ordering::Relaxed);
    events.clear(EVENTS);
    // The handler takes an edge as a bounce until DEBOUNCE_TIME ticks after the
    // last one, stored as 0: the emulator clock starts at 0 on its first read
    if System::get_tick_count() < DEBOUNCE_TIME {
        System::delay(DEBOUNCE_TIME);
    }

    let ret = test();

    BUTTON_STATE.store(state, Ordering::Relaxed);
    LAST_INTERRUPT_TIME.store(last, Ordering::Relaxed);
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

fn test_press_release() -> Result<()> {
    with_button_restored(|| {
        let button = Button::shared();
        test_assert!(button.get_state() == ButtonState::None);

        button_isr();
        test_assert!(button.get_state() == ButtonState::Pressed, "first edge is not a press");
        test_assert_eq!(raised()?, BUTTON_PRESSED);

        System::delay(DEBOUNCE_TIME);
        button_isr();
        test_assert!(button.get_state() == ButtonState::Released, "second edge is not a release");
        test_assert_eq!(raised()?, BUTTON_RELEASED);

        System::delay(DEBOUNCE_TIME);
        button_isr();
        test_assert!(button.get_state() == ButtonState::Pressed, "a press does not follow a release");
        Ok(())
    })
}

/// Edges closer than the debounce time are contact bounces.
fn test_debounce() -> Result<()> {
    with_button_restored(|| {
        let button = Button::shared();
        button_isr();
        button_isr();
        test_assert!(button.get_state() == ButtonState::Pressed, "bounce taken as a release");
        test_assert_eq!(raised()?, BUTTON_PRESSED, "bounce raised an event");
        Ok(())
    })
}

pub(in crate::drivers) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_press_release,
        test_debounce,
    );
}

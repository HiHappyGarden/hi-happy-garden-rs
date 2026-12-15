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

//! User screen tests: the local user saved from the email and password.

use osal_rs::utils::Result;

use super::{FSMState, ScreenUser};
use crate::apps::config::config_shared;
use crate::apps::session::User;
use crate::apps::test_helpers::{
    MockLcd, TEST_EMAIL, TEST_PASSWORD, cancel_input, confirm_input, mock_rtc, type_text, with_config_restored,
    with_draw_restored, with_test_user,
};
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::screen::Nav;

const TAG: &str = "UserScreenTests";

fn local_user() -> User {
    config_shared!().get_session().get_user_local()
}

/// The email starts on the saved one; the new password replaces the old.
fn test_user_saved() -> Result<()> {
    with_config_restored(|| with_test_user(|| with_draw_restored(|| {
        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(0);
        let mut screen = ScreenUser::new();

        let nav = confirm_input(&mut screen, &mut lcd, &rtc)?;
        test_assert!(matches!(nav, Nav::Stay));
        test_assert!(screen.fsm_state == FSMState::Passwd, "email confirmed, password not asked");

        type_text(&mut screen, &mut lcd, &rtc, "ab")?;
        let nav = confirm_input(&mut screen, &mut lcd, &rtc)?;
        test_assert!(matches!(nav, Nav::Pop(false)), "password confirmed, screen not closed");

        let expected = User::from_credentials(TEST_EMAIL, "ab")?;
        let user = local_user();
        test_assert_eq!(user.get_email().as_str(), TEST_EMAIL, "email changed");
        test_assert!(user.get_password() == expected.get_password(), "new password not saved");
        Ok(())
    })))
}

/// Back on the password returns to the email, back on the email leaves;
/// the user is never touched.
fn test_user_back() -> Result<()> {
    with_test_user(|| with_draw_restored(|| {
        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(0);
        let mut screen = ScreenUser::new();

        confirm_input(&mut screen, &mut lcd, &rtc)?;
        type_text(&mut screen, &mut lcd, &rtc, "ab")?;
        let nav = cancel_input(&mut screen, &mut lcd, &rtc)?;
        test_assert!(matches!(nav, Nav::Stay));
        test_assert!(screen.fsm_state == FSMState::Email, "back on the password did not return to the email");

        let nav = cancel_input(&mut screen, &mut lcd, &rtc)?;
        test_assert!(matches!(nav, Nav::Pop(false)), "back on the email did not leave the screen");

        let expected = User::from_credentials(TEST_EMAIL, TEST_PASSWORD)?;
        test_assert!(local_user().get_password() == expected.get_password(), "user changed without confirm");
        Ok(())
    }))
}

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_user_saved,
        test_user_back,
    );
}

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

//! WiFi screen tests: the credentials saved in the config, WiFi on and off.

use osal_rs::utils::{Bytes, Result};

use super::{FSMState, ScreenWifi};
use crate::apps::config::config_shared;
use crate::apps::signals::display::DisplayFlag::{self, ButtonReleased, EncoderButtonReleased, EncoderRotatedClockwise};
use crate::apps::test_helpers::{
    MockLcd, confirm_input, frame, mock_rtc, type_text, with_config_restored, with_draw_restored,
};
use crate::drivers::wifi::Auth;
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::screen::Nav;

const TAG: &str = "WifiScreenTests";

fn set_wifi(ssid: &str, password: &str, auth: Auth, enabled: bool) {
    let mut config = config_shared!();
    let wifi = config.get_wifi_config();
    wifi.set_ssid(ssid);
    wifi.set_password(password);
    wifi.set_auth(auth);
    wifi.set_enabled(enabled);
}

/// `(ssid, password, auth, enabled)` of the saved config.
fn wifi() -> (Bytes<32>, Bytes<32>, Auth, bool) {
    let mut config = config_shared!();
    let wifi = config.get_wifi_config();
    (wifi.get_ssid(), wifi.get_password(), wifi.get_auth(), wifi.is_enabled())
}

fn test_wifi_enable() -> Result<()> {
    with_config_restored(|| with_draw_restored(|| {
        set_wifi("home", "", Auth::Wpa2, false);
        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(0);
        let mut screen = ScreenWifi::new();

        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        frame(&mut screen, &mut lcd, &rtc, EncoderRotatedClockwise)?;
        frame(&mut screen, &mut lcd, &rtc, EncoderButtonReleased)?;
        test_assert!(screen.fsm_state == FSMState::Ssid, "WiFi on, SSID not asked");

        // The SSID starts on the saved one
        confirm_input(&mut screen, &mut lcd, &rtc)?;
        test_assert!(screen.fsm_state == FSMState::Passwd, "SSID confirmed, password not asked");
        type_text(&mut screen, &mut lcd, &rtc, "pw")?;
        confirm_input(&mut screen, &mut lcd, &rtc)?;
        test_assert!(screen.fsm_state == FSMState::AuthType, "password confirmed, auth not asked");

        // The auth starts on the saved one: one step on is the next entry
        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        frame(&mut screen, &mut lcd, &rtc, EncoderRotatedClockwise)?;
        let nav = frame(&mut screen, &mut lcd, &rtc, EncoderButtonReleased)?;
        test_assert!(matches!(nav, Nav::Pop(false)), "auth confirmed, screen not closed");

        let (ssid, password, auth, enabled) = wifi();
        test_assert!(enabled, "WiFi not enabled");
        test_assert_eq!(ssid.as_str(), "home");
        test_assert_eq!(password.as_str(), "pw");
        test_assert_eq!(auth, Auth::Wpa2Mixed);
        Ok(())
    }))
}

/// WiFi off asks nothing more and forgets the credentials.
fn test_wifi_disable() -> Result<()> {
    with_config_restored(|| with_draw_restored(|| {
        set_wifi("home", "pw", Auth::Wpa2, true);
        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(0);
        let mut screen = ScreenWifi::new();

        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        frame(&mut screen, &mut lcd, &rtc, EncoderRotatedClockwise)?;
        let nav = frame(&mut screen, &mut lcd, &rtc, EncoderButtonReleased)?;
        test_assert!(matches!(nav, Nav::Pop(false)), "WiFi off, screen not closed");

        let (ssid, password, auth, enabled) = wifi();
        test_assert!(!enabled, "WiFi left enabled");
        test_assert_eq!(ssid.as_str(), "");
        test_assert_eq!(password.as_str(), "");
        test_assert_eq!(auth, Auth::Open);
        Ok(())
    }))
}

fn test_wifi_back() -> Result<()> {
    with_config_restored(|| with_draw_restored(|| {
        set_wifi("home", "pw", Auth::Wpa2, true);
        let mut lcd = MockLcd::new();
        let rtc = mock_rtc(0);
        let mut screen = ScreenWifi::new();

        frame(&mut screen, &mut lcd, &rtc, DisplayFlag::None)?;
        let nav = frame(&mut screen, &mut lcd, &rtc, ButtonReleased)?;
        test_assert!(matches!(nav, Nav::Pop(false)), "back did not leave the screen");
        let (ssid, password, auth, enabled) = wifi();
        test_assert!(enabled && auth == Auth::Wpa2, "config changed on back");
        test_assert_eq!(ssid.as_str(), "home");
        test_assert_eq!(password.as_str(), "pw");
        Ok(())
    }))
}

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_wifi_enable,
        test_wifi_disable,
        test_wifi_back,
    );
}

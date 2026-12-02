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

//! Header tests: clock, admin icon and WiFi signal, each redrawn only when
//! it changes.

use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;

use osal_rs::os::{Mutex, MutexFn};
use osal_rs::os::types::EventBits;
use osal_rs::utils::Result;

use super::Header;
use crate::apps::signals::display::DisplayFlag;
use crate::apps::signals::status::StatusFlag;
use crate::apps::test_helpers::{DRAW_INTERNAL, MockLcd, mock_rtc};
use crate::assets::ic_administrator::IC_ADMINISTRATOR;
use crate::assets::ic_wifi_good::IC_WIFI_GOOD;
use crate::assets::ic_wifi_no_signal::IC_WIFI_NO_SIGNAL;
use crate::drivers::date_time::DateTime;
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::lcd_display::LCDWriteMode;
use crate::traits::rtc::RTC;

const TAG: &str = "HeaderTests";

/// 2026-10-14 00:00:00 UTC
const NOW: i64 = 1_791_936_000;

/// Row of the clock and the icons.
const CLOCK_Y: u8 = 1;

/// One header draw with `display` and `status` signals; returns the display signal after it.
fn draw(header: &mut Header, lcd: &mut MockLcd, rtc: &Arc<Mutex<dyn RTC + 'static>>, display: EventBits, status: EventBits) -> Result<EventBits> {
    let mut signal = display;
    header.draw(lcd, &mut signal, &status, rtc, true)?;
    Ok(signal)
}

/// The clock as the header shows it, local time.
fn clock(timestamp: i64) -> Result<String> {
    let dt = DateTime::from_timestamp_locale(timestamp, true)?;
    Ok(format!("{:04}-{:02}-{:02}  {:02}:{:02}", dt.year, dt.month, dt.mday, dt.hour, dt.minute))
}

fn bitmap_at(lcd: &MockLcd, x: u8) -> Option<&[u8]> {
    lcd.bitmaps.iter().rev().find(|b| b.0 == x).map(|b| b.4.as_slice())
}

fn test_header_first_draw() -> Result<()> {
    let mut header = Header::new();
    let mut lcd = MockLcd::new();
    let rtc = mock_rtc(NOW);
    let signal = draw(&mut header, &mut lcd, &rtc, 0, 0)?;

    test_assert!(signal & DRAW_INTERNAL != 0, "header drawn without asking for the panel update");
    // 11 px header: cleared, then the separator on its last row
    test_assert!(lcd.rects.contains(&(0, 0, MockLcd::WIDTH, 10, LCDWriteMode::REMOVE)), "header not cleared");
    test_assert!(lcd.rects.contains(&(0, 10, MockLcd::WIDTH, 1, LCDWriteMode::ADD)), "separator not drawn");
    test_assert_eq!(lcd.last_text_at(CLOCK_Y), clock(NOW)?);
    test_assert!(bitmap_at(&lcd, Header::SECOND_ICON_X).is_none(), "admin icon with nobody logged");
    Ok(())
}

/// Same minute: nothing drawn; next minute: the clock again.
fn test_header_redraw_on_minute() -> Result<()> {
    let mut header = Header::new();
    let mut lcd = MockLcd::new();
    let rtc = mock_rtc(NOW);
    draw(&mut header, &mut lcd, &rtc, 0, 0)?;

    lcd.reset();
    rtc.lock()?.set_timestamp(NOW + 59)?;
    let signal = draw(&mut header, &mut lcd, &rtc, 0, 0)?;
    test_assert!(lcd.texts.is_empty() && lcd.rects.is_empty(), "header redrawn within the same minute");
    test_assert_eq!(signal & DRAW_INTERNAL, 0, "panel update asked for nothing");

    rtc.lock()?.set_timestamp(NOW + 60)?;
    let signal = draw(&mut header, &mut lcd, &rtc, 0, 0)?;
    test_assert!(signal & DRAW_INTERNAL != 0);
    test_assert_eq!(lcd.last_text_at(CLOCK_Y), clock(NOW + 60)?);
    Ok(())
}

fn test_header_admin_icon() -> Result<()> {
    let mut header = Header::new();
    let mut lcd = MockLcd::new();
    let rtc = mock_rtc(NOW);
    let logged = StatusFlag::UserLogged as EventBits;

    let signal = draw(&mut header, &mut lcd, &rtc, 0, logged)?;
    test_assert!(signal & DRAW_INTERNAL != 0);
    test_assert!(bitmap_at(&lcd, Header::SECOND_ICON_X) == Some(&IC_ADMINISTRATOR.2[..]), "admin icon not drawn on login");

    lcd.reset();
    draw(&mut header, &mut lcd, &rtc, 0, logged)?;
    test_assert!(lcd.bitmaps.is_empty() && lcd.rects.is_empty(), "admin icon redrawn while still logged");

    let signal = draw(&mut header, &mut lcd, &rtc, 0, 0)?;
    test_assert!(signal & DRAW_INTERNAL != 0);
    let (width, height) = (IC_ADMINISTRATOR.0, IC_ADMINISTRATOR.1);
    test_assert!(lcd.rects.contains(&(Header::SECOND_ICON_X, 0, width, height, LCDWriteMode::REMOVE)), "admin icon not removed on logout");
    test_assert!(bitmap_at(&lcd, Header::SECOND_ICON_X).is_none(), "admin icon drawn after logout");
    Ok(())
}

/// The RSSI rides bits 6..=8 of the display signal, whatever else is set.
fn test_header_rssi() -> Result<()> {
    let mut header = Header::new();
    let mut lcd = MockLcd::new();
    let rtc = mock_rtc(NOW);

    let good = DisplayFlag::WifiStatusGood as EventBits | DisplayFlag::Sleep as EventBits | DisplayFlag::Disbursement as EventBits;
    draw(&mut header, &mut lcd, &rtc, good, 0)?;
    test_assert!(bitmap_at(&lcd, Header::FIRST_ICON_X) == Some(&IC_WIFI_GOOD.2[..]), "good signal icon not drawn");

    lcd.reset();
    draw(&mut header, &mut lcd, &rtc, DisplayFlag::WifiStatusGood as EventBits, 0)?;
    test_assert!(lcd.bitmaps.is_empty(), "signal icon redrawn without a change");

    draw(&mut header, &mut lcd, &rtc, DisplayFlag::WifiStatusNoSignal as EventBits, 0)?;
    test_assert!(bitmap_at(&lcd, Header::FIRST_ICON_X) == Some(&IC_WIFI_NO_SIGNAL.2[..]), "no signal icon not drawn");

    // No RSSI in the signal: the last one stays
    lcd.reset();
    draw(&mut header, &mut lcd, &rtc, 0, 0)?;
    test_assert!(lcd.bitmaps.is_empty(), "signal icon changed without an RSSI");
    Ok(())
}

pub(in crate::apps) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_header_first_draw,
        test_header_redraw_on_minute,
        test_header_admin_icon,
        test_header_rssi,
    );
}

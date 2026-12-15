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

//! SH1106 driver tests: the frame buffer the drawing primitives fill. No
//! I2C: nothing reaches the panel.

use osal_rs::utils::{Error, Result};

use super::{ASCII_TABLE_START_AT_IDX, LCDSH1106};
use crate::assets::font_8x8::FONT_8X8;
use crate::tests::{TestStats, run_tests, test_assert, test_assert_eq};
use crate::traits::lcd_display::{LCDDisplayFn, LCDWriteMode};

const TAG: &str = "LCDSH1106Tests";

const WIDTH: usize = LCDSH1106::WIDTH as usize;

/// The 8 column bytes of `c` in `FONT_8X8`.
fn glyph(c: char) -> &'static [u8] {
    let offset = (c as usize - ASCII_TABLE_START_AT_IDX as usize) * 8 + 2;
    &FONT_8X8[offset..offset + 8]
}

fn test_geometry() -> Result<()> {
    let lcd = LCDSH1106::new();
    test_assert_eq!(lcd.get_size(), (132, 64));
    test_assert_eq!(lcd.get_visible_size(), (128, 64));
    test_assert_eq!(lcd.get_header_height(), 11);
    Ok(())
}

fn test_draw_pixel() -> Result<()> {
    let mut lcd = LCDSH1106::new();
    // Page 1, bit 2, column 5
    lcd.draw_pixel(5, 10, LCDWriteMode::ADD)?;
    test_assert_eq!(lcd.buffer[WIDTH + 5], 0b100);
    lcd.draw_pixel(5, 11, LCDWriteMode::INVERT)?;
    test_assert_eq!(lcd.buffer[WIDTH + 5], 0b1100);
    lcd.draw_pixel(5, 10, LCDWriteMode::INVERT)?;
    lcd.draw_pixel(5, 11, LCDWriteMode::REMOVE)?;
    test_assert_eq!(lcd.buffer[WIDTH + 5], 0);

    // Last pixel, then just outside on each axis
    lcd.draw_pixel(131, 63, LCDWriteMode::ADD)?;
    test_assert_eq!(lcd.buffer[7 * WIDTH + 131], 0x80);
    test_assert!(matches!(lcd.draw_pixel(132, 0, LCDWriteMode::ADD), Err(Error::OutOfIndex)));
    test_assert!(matches!(lcd.draw_pixel(0, 64, LCDWriteMode::ADD), Err(Error::OutOfIndex)));

    lcd.clear();
    test_assert!(lcd.buffer.iter().all(|&b| b == 0), "clear left pixels on");
    Ok(())
}

fn test_draw_char() -> Result<()> {
    let mut lcd = LCDSH1106::new();
    // On a page boundary each glyph column is one buffer byte
    lcd.draw_char('A', 10, 8, &FONT_8X8)?;
    test_assert_eq!(&lcd.buffer[WIDTH + 10..WIDTH + 18], glyph('A'));

    lcd.draw_str("Hi", 0, 16, &FONT_8X8)?;
    test_assert_eq!(&lcd.buffer[2 * WIDTH..2 * WIDTH + 8], glyph('H'));
    test_assert_eq!(&lcd.buffer[2 * WIDTH + 8..2 * WIDTH + 16], glyph('i'));
    test_assert!(matches!(lcd.draw_str("", 0, 0, &FONT_8X8), Err(Error::Empty)));
    Ok(())
}

/// A char with no glyph (control, beyond the font) is drawn as '?'
/// instead of indexing out of the font.
fn test_draw_char_without_glyph() -> Result<()> {
    for c in ['\n', '\0', '€', '😀'] {
        let mut lcd = LCDSH1106::new();
        lcd.draw_char(c, 0, 0, &FONT_8X8)?;
        test_assert_eq!(&lcd.buffer[..8], glyph('?'), "{c:?} not drawn as '?'");
    }
    let mut lcd = LCDSH1106::new();
    lcd.draw_str("a\tb", 0, 0, &FONT_8X8)?;
    test_assert_eq!(&lcd.buffer[8..16], glyph('?'));
    Ok(())
}

fn test_draw_char_bad_font() -> Result<()> {
    let mut lcd = LCDSH1106::new();
    test_assert!(matches!(lcd.draw_char('A', 0, 0, &[]), Err(Error::Empty)));
    test_assert!(matches!(lcd.draw_char('A', 0, 0, &[8]), Err(Error::Empty)));
    test_assert!(matches!(lcd.draw_char('A', 0, 0, &[0, 8]), Err(Error::InvalidType)), "zero width font accepted");
    test_assert!(matches!(lcd.draw_char('A', 0, 0, &[8, 8, 0, 0, 0]), Err(Error::InvalidType)), "truncated font accepted");
    // A font without a '?' glyph has nothing to draw an unknown char with
    test_assert!(matches!(lcd.draw_char('A', 0, 0, &[1, 8, 0xFF]), Err(Error::InvalidType)));
    Ok(())
}

fn test_draw_bitmap() -> Result<()> {
    let mut lcd = LCDSH1106::new();
    test_assert!(matches!(lcd.draw_bitmap_image(0, 0, 2, 2, &[1, 1, 1], LCDWriteMode::ADD), Err(Error::InvalidType)));
    test_assert!(matches!(lcd.draw_bitmap_image(0, 0, 0, 0, &[], LCDWriteMode::ADD), Err(Error::InvalidType)));

    // 16 x 16 = 256 pixels: one more than a u8 holds
    let image = [1u8; 256];
    lcd.draw_bitmap_image(0, 0, 16, 16, &image, LCDWriteMode::ADD)?;
    test_assert!(lcd.buffer[..16].iter().chain(&lcd.buffer[WIDTH..WIDTH + 16]).all(|&b| b == 0xFF), "16x16 bitmap not drawn");
    test_assert_eq!(lcd.buffer[16], 0);

    // Zero pixels clear
    lcd.draw_bitmap_image(0, 0, 2, 1, &[0, 1], LCDWriteMode::ADD)?;
    test_assert_eq!(lcd.buffer[0], 0xFE);
    test_assert_eq!(lcd.buffer[1], 0xFF);
    Ok(())
}

fn test_draw_rect() -> Result<()> {
    let mut lcd = LCDSH1106::new();
    lcd.draw_rect(2, 0, 3, 8, LCDWriteMode::ADD)?;
    test_assert_eq!(&lcd.buffer[1..6], &[0, 0xFF, 0xFF, 0xFF, 0]);
    lcd.draw_rect(3, 0, 1, 8, LCDWriteMode::INVERT)?;
    test_assert_eq!(lcd.buffer[3], 0);
    test_assert!(matches!(lcd.draw_rect(130, 0, 3, 1, LCDWriteMode::ADD), Err(Error::OutOfIndex)), "rect past the right edge");
    Ok(())
}

/// Without I2C the frame cannot be sent: an error, not a fault.
fn test_without_i2c() -> Result<()> {
    let mut lcd = LCDSH1106::new();
    test_assert!(matches!(lcd.draw(), Err(Error::InvalidType)));
    test_assert!(matches!(lcd.set_contrast(0x80), Err(Error::InvalidType)));
    Ok(())
}

pub(in crate::drivers) fn run_all_tests(stats: &mut TestStats) {
    run_tests!(TAG, stats;
        test_geometry,
        test_draw_pixel,
        test_draw_char,
        test_draw_char_without_glyph,
        test_draw_char_bad_font,
        test_draw_bitmap,
        test_draw_rect,
        test_without_i2c,
    );
}

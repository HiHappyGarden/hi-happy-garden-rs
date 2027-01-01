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

use core::ffi::c_void;
use core::ptr::null_mut;
use alloc::{str, vec::Vec};
use osal_rs::log_info;
use osal_rs::utils::{Error, Result, Bytes};
use crate::traits::state::Initializable;
use crate::drivers::pico::mbedtls::ENCRYPT_FN;

const APP_TAG: &str = "Encrypt";

pub const SHA256_RESULT_BYTES: usize = 32;

pub(in crate::drivers) struct EncryptFn {
    pub(in crate::drivers) init: fn() -> Result<*mut c_void>,
    #[cfg_attr(not(feature = "encryption"), allow(dead_code))]
    pub(in crate::drivers) aes_encrypt: fn(handler: *mut c_void, key: &[u8], iv: &[u8], plain: &[u8]) -> Result<Vec<u8>>,
    #[cfg_attr(not(feature = "encryption"), allow(dead_code))]
    pub(in crate::drivers) aes_decrypt: fn(handler: *mut c_void, key: &[u8], iv: &[u8], cipher: &[u8]) -> Result<Vec<u8>>,
    pub(in crate::drivers) get_sha256: fn(data: &[u8]) -> Result<Bytes<{SHA256_RESULT_BYTES * 2}>>,
    pub(in crate::drivers) drop: fn(*mut c_void),
}

#[derive(Clone, Copy)]
pub struct Encrypt<'a, const KEY_SIZE: usize = 16, const IV_SIZE: usize = 16> {
    handler: *mut c_void,
    #[cfg_attr(not(feature = "encryption"), allow(dead_code))]
    key: &'a [u8; KEY_SIZE],
    #[cfg_attr(not(feature = "encryption"), allow(dead_code))]
    iv: &'a [u8; IV_SIZE],
}

impl<'a, const KEY_SIZE: usize, const IV_SIZE: usize> Initializable for Encrypt<'a, KEY_SIZE, IV_SIZE> {
    fn init(&mut self) -> Result<()> {
        log_info!(APP_TAG, "Init encrypt");

        self.handler = (ENCRYPT_FN.init)()?;


        Ok(())
    }
}

impl<'a, const KEY_SIZE: usize, const IV_SIZE: usize> Encrypt<'a, KEY_SIZE, IV_SIZE> {
    pub const fn shared(key: &'a [u8; KEY_SIZE], iv: &'a [u8; IV_SIZE]) -> Result<Self> {
        if KEY_SIZE != 16 && KEY_SIZE != 24 && KEY_SIZE != 32 {
            return Err(Error::Unhandled("Invalid key size. Must be 16, 24, or 32 bytes."));
        }

        if IV_SIZE != 16 {
            return Err(Error::Unhandled("Invalid IV size. Must be 16 bytes."));
        }

        Ok(Self {
            handler: null_mut(),
            key,
            iv,
        })
    }

    #[inline]
    #[cfg_attr(not(feature = "encryption"), allow(dead_code))]
    pub fn aes_encrypt(&self, plain: &[u8]) -> Result<Vec<u8>> {
        (ENCRYPT_FN.aes_encrypt)(self.handler,  self.key, self.iv, plain)
    }

    #[inline]
    #[cfg_attr(not(feature = "encryption"), allow(dead_code))]
    pub fn aes_decrypt(&self, cipher: &[u8]) -> Result<Vec<u8>> {
        (ENCRYPT_FN.aes_decrypt)(self.handler, self.key, self.iv, cipher)
    }

    #[inline]
    pub fn get_sha256(data: &[u8]) -> Result<Bytes<{SHA256_RESULT_BYTES * 2}>> {
        (ENCRYPT_FN.get_sha256)(data)
    }

    #[inline]
    pub fn drop(&mut self) {
        log_info!(APP_TAG, "Free encrypt");

        (ENCRYPT_FN.drop)(self.handler);
    }
}

pub type EncryptGeneric<'a> = Encrypt<'a, 0, 0>;
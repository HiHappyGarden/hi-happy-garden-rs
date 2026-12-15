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

use osal_rs::os::types::EventBits;
use osal_rs::utils::{Bytes, Error, Result};

use crate::apps::DISPLAY_INPUT_MAX_SIZE;
use crate::apps::display::check::Check;
use crate::apps::display::input::Input;
use crate::apps::display::select::Select;
use crate::apps::screen_route::auth::{fill_auth_selections, selected_auth_from_selections};
use crate::apps::signals::display::request_redraw;
use crate::drivers::wifi::Auth;
use crate::apps::config::config_shared;
use crate::traits::screen::{Answer, Nav, Screen, ScreenParam, ScreenRoute, ScreenRouteCtx};

#[cfg(feature = "tests")]
pub(super) mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FSMState {
    Enable,
    Ssid,
    Passwd,
    AuthType,
}

pub(super) struct ScreenWifi {
    fsm_state: FSMState,
    enable:  Check,
    ssid:    Input,
    passwd:  Input,
    auth:    Select,
}

impl ScreenRoute for ScreenWifi {
    fn id() -> &'static str {
        "ScreenWifi"
    }

    fn renderize(&mut self, screen_route_ctx: &mut ScreenRouteCtx<'_>) -> Result<Nav> {
        match self.fsm_state {
            FSMState::Enable   => self.draw_enable_state(screen_route_ctx),
            FSMState::Ssid     => self.draw_ssid_state(screen_route_ctx),
            FSMState::Passwd   => self.draw_passwd_state(screen_route_ctx),
            FSMState::AuthType => self.draw_auth_state(screen_route_ctx),
        }
    }
}

impl ScreenWifi {

    #[inline]
    fn set_state(&mut self, display_signal: &mut EventBits, next: FSMState) {
        self.fsm_state = next;
        request_redraw(display_signal);
    }

    fn draw_enable_state(&mut self, ScreenRouteCtx { lcd, display_signal, status_signal: _, rtc }: &mut ScreenRouteCtx<'_>) -> Result<Nav> {
        
        match self.enable.draw(
            *lcd,
            display_signal,
            rtc,
            &Bytes::<DISPLAY_INPUT_MAX_SIZE>::from("Enable WiFi?"),
            ScreenParam::Check(config_shared!(Error::NullPtr).get_wifi_config().is_enabled()),
        )? {
            Answer::Pending => Ok(Nav::Stay),
            Answer::Confirmed(param) => {

                match param {
                    ScreenParam::Check(true) => {
                        self.set_state(display_signal, FSMState::Ssid);
                        Ok(Nav::Stay)
                    }
                    // WiFi off: no credentials to ask, `save` clears them
                    _ => {
                        self.save()?;
                        Ok(Nav::Pop(false))
                    }
                }
            }
            Answer::Cancelled => Ok(Nav::Pop(false)),
        }
    }

    fn draw_ssid_state(&mut self, ScreenRouteCtx { lcd, display_signal, status_signal: _, rtc }: &mut ScreenRouteCtx<'_>) -> Result<Nav> {
        
        match self.ssid.draw(
            *lcd,
            display_signal,
            rtc,
            &Bytes::<DISPLAY_INPUT_MAX_SIZE>::from("WiFi SSID"),
            ScreenParam::Input { value: Bytes::from_as_sync_str(&config_shared!(Error::NullPtr).get_wifi_config().get_ssid()), secret_mode: false }
        )? {
            Answer::Pending => Ok(Nav::Stay),
            Answer::Confirmed(_) => {
                self.set_state(display_signal, FSMState::Passwd);
                Ok(Nav::Stay)
            }
            Answer::Cancelled => {
                self.set_state(display_signal, FSMState::Enable);
                Ok(Nav::Stay)
            }
        }
    }

    fn draw_passwd_state(&mut self, ScreenRouteCtx { lcd, display_signal, status_signal: _, rtc }: &mut ScreenRouteCtx<'_>) -> Result<Nav> {

        match self.passwd.draw(
            *lcd,
            display_signal,
            rtc,
            &Bytes::<DISPLAY_INPUT_MAX_SIZE>::from("WiFi Password"),
            ScreenParam::Input { value: Bytes::from_as_sync_str(&config_shared!(Error::NullPtr).get_wifi_config().get_password()), secret_mode: true },
        )? {
            Answer::Pending => Ok(Nav::Stay),
            Answer::Confirmed(_) => {
                self.set_state(display_signal, FSMState::AuthType);
                Ok(Nav::Stay)
            }
            Answer::Cancelled => {
                self.set_state(display_signal, FSMState::Ssid);
                Ok(Nav::Stay)
            }
        }
    }

    fn draw_auth_state(&mut self, ScreenRouteCtx { lcd, display_signal, status_signal: _, rtc }: &mut ScreenRouteCtx<'_>) -> Result<Nav> {

        match self.auth.draw(
            *lcd,
            display_signal,
            rtc,
            &Bytes::<DISPLAY_INPUT_MAX_SIZE>::from("WiFi Auth"),
            ScreenParam::Selects(fill_auth_selections(config_shared!(Error::NullPtr).get_wifi_config().get_auth())),
        )? {
            Answer::Pending => Ok(Nav::Stay),
            Answer::Confirmed(_) => {
                self.save()?;
                Ok(Nav::Pop(false))
            }
            Answer::Cancelled => {
                self.set_state(display_signal, FSMState::Passwd);
                Ok(Nav::Stay)
            }
        }
    }

    fn save(&mut self) -> Result<()> {

        let mut config = config_shared!(Error::NullPtr);

        let wifi_config = config.get_wifi_config();

        if self.enable.get_value().unwrap_or(false) {
            let ssid   = self.ssid.get_value()?;
            let passwd = self.passwd.get_value()?;
            let selected_auth = selected_auth_from_selections(&self.auth.get_value()?);

            wifi_config.set_ssid(ssid.as_str());
            wifi_config.set_password(passwd.as_str());
            wifi_config.set_auth(selected_auth);
            wifi_config.set_enabled(true);
        } else {
            wifi_config.set_ssid("");
            wifi_config.set_password("");
            wifi_config.set_auth(Auth::Open);
            wifi_config.set_enabled(false);
        }

        wifi_config.apply();
        config_shared!(Error::NullPtr).save()?;
        Ok(())
    }

    pub(super) const fn new() -> Self {
        Self {
            fsm_state: FSMState::Enable,
            enable: Check::new(),
            ssid:   Input::new(),
            passwd: Input::new(),
            auth:   Select::new(),
        }
    }
}

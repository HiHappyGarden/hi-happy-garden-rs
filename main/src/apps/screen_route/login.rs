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

use at_parser_rs::Args;
use at_parser_rs::context::AtContext;
use osal_rs::os::Mutex;
use osal_rs::os::types::EventBits;
use osal_rs::utils::{Bytes, OnceBox, Result};

use crate::apps::DISPLAY_INPUT_MAX_SIZE;
use crate::apps::config::Config;
use crate::apps::display::input::Input;
use crate::apps::display::text::Text;
use crate::apps::signals::display::request_redraw;
use crate::apps::config::config_get;
use crate::traits::screen::{Answer, BoxedScreenRoute, Nav, Screen, ScreenParam, ScreenRoute, ScreenRouteCtx};

/// Worst case of `i,"<email>","<password>"` with every byte escaped.
/// The password goes in clear: `Session::set` hashes it, like `AT+SESS=i,...`.
const LOGIN_RAW_SIZE: usize = 2 + (2 * DISPLAY_INPUT_MAX_SIZE + 2) + 1 + (2 * DISPLAY_INPUT_MAX_SIZE + 2);

#[derive(Clone, Copy, PartialEq, Eq)]
enum FSMState {
    Email,
    EmailPasswd,
    Status,
}

pub(super) struct ScreenLogin {
    config: &'static OnceBox<Mutex<Config>>,
    fsm_state: FSMState,
    logged: bool,
    email: Input,
    email_passwd: Input,
    status: Text,
    next_screen: Option<(&'static str, BoxedScreenRoute)>
}

impl ScreenRoute for ScreenLogin {
    fn id() -> &'static str {
        "ScreenLogin"
    }

    fn renderize(&mut self, screen_route_ctx: &mut ScreenRouteCtx<'_>) -> Result<Nav> {
        match self.fsm_state {
            FSMState::Email => self.handle_email(screen_route_ctx),
            FSMState::EmailPasswd => self.handle_email_passwd(screen_route_ctx),
            FSMState::Status => self.handle_status(screen_route_ctx),
        }
    }

    fn requires_auth(&self) -> bool {
        false
    }
}

impl ScreenLogin {
    pub(super) fn new(id: &'static str, screen: BoxedScreenRoute) -> Self {
        Self {
            config: Config::shared(),
            fsm_state: FSMState::Email,
            logged: false,
            email: Input::new(),
            email_passwd: Input::new(),
            status: Text::new(),
            next_screen: Some((id, screen)),
        }
    }

    #[inline]
    fn set_state(&mut self, display_signal: &mut EventBits, next: FSMState) {
        self.fsm_state = next;
        request_redraw(display_signal);
    }

    fn handle_email(&mut self, ScreenRouteCtx { lcd, display_signal, status_signal: _, rtc }: &mut ScreenRouteCtx<'_>) -> Result<Nav> {

        match self.email.draw(
            *lcd,
            display_signal,
            rtc,
            &Bytes::<DISPLAY_INPUT_MAX_SIZE>::from("Login Email"),
            ScreenParam::default(),
        )? {
            Answer::Pending => Ok(Nav::Stay),
            Answer::Confirmed(_) => {
                self.set_state(display_signal, FSMState::EmailPasswd);
                Ok(Nav::Stay)
            }
            Answer::Cancelled => Ok(Nav::Pop(false)),
        }
    }

    fn handle_email_passwd(&mut self, ScreenRouteCtx { lcd, display_signal, status_signal: _, rtc }: &mut ScreenRouteCtx<'_>) -> Result<Nav> {
        
        match self.email_passwd.draw(
            *lcd,
            display_signal,
            rtc,
            &Bytes::<DISPLAY_INPUT_MAX_SIZE>::from("Login Password"),
            ScreenParam::Input { value: Bytes::default(), secret_mode: true },
        )? {
            Answer::Pending => Ok(Nav::Stay),
            Answer::Confirmed(_) => {
                self.logged = self.login()?;
                self.set_state(display_signal, FSMState::Status);
                Ok(Nav::Stay)
            }
            Answer::Cancelled => {
                self.set_state(display_signal, FSMState::Email);
                Ok(Nav::Stay)
            }
        }   
    }

    fn handle_status(&mut self, ScreenRouteCtx { lcd, display_signal, status_signal: _, rtc }: &mut ScreenRouteCtx<'_>) -> Result<Nav> {

        let text = if self.logged {
            Bytes::<DISPLAY_INPUT_MAX_SIZE>::from("Login successful")
        } else {
            self.email.clear();
            self.email_passwd.clear();
            Bytes::<DISPLAY_INPUT_MAX_SIZE>::from("Login failed")            
        };

        match self.status.draw(
            *lcd, 
            display_signal, 
            rtc, 
            &text, 
            ScreenParam::default()
        )? {
            Answer::Pending => Ok(Nav::Stay),
            Answer::Confirmed(_) | Answer::Cancelled => {
                if self.logged {


                    match self.next_screen.take() {
                        Some((id, screen)) => Ok(Nav::Replace { id, screen }),
                        None => Ok(Nav::Pop(false)),
                    }

                    // Ok(Nav::Replace{ id: self.next_screen.0, screen: self.next_screen.1.clone() })
                } else {
                    self.set_state(display_signal, FSMState::Email);
                    Ok(Nav::Stay)
                }
            }
        }
    }

    fn login(&mut self) -> Result<bool> {
        let email = self.email.get_value()?;
        let email_passwd = self.email_passwd.get_value()?;
        self.login_with(email.as_str(), email_passwd.as_str())
    }

    /// Logs in through `AT+SESS=i,...` with the password in clear:
    /// `Session::set` hashes it, as the users saved by the wizard expect.
    fn login_with(&self, email: &str, password: &str) -> Result<bool> {
        let mut raw = Bytes::<LOGIN_RAW_SIZE>::from("i,");
        Self::push_quoted(&mut raw, email)?;
        raw.push(b',')?;
        Self::push_quoted(&mut raw, password)?;

        let args = Args {
            raw: raw.as_str()
        };

        let mut config = config_get!(self.config);
        let session = config.get_session();
        Ok(session.set("", args).is_ok() && session.exec("").is_ok())
    }

    fn push_quoted(raw: &mut Bytes<LOGIN_RAW_SIZE>, value: &str) -> Result<()> {
        raw.push(b'"')?;
        // '"' and '\\' are ASCII, so they never match a byte inside a multi-byte UTF-8 char
        for &byte in value.as_bytes() {
            if byte == b'"' || byte == b'\\' {
                raw.push(b'\\')?;
            }
            raw.push(byte)?;
        }
        raw.push(b'"')
    }

}

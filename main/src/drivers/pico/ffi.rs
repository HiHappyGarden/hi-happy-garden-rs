


#![allow(non_camel_case_types)]

// Some are only used by the board extern block below
#[cfg_attr(feature = "emulator", allow(unused_imports))]
use core::ffi::{c_uchar, c_ushort, c_char, c_int, c_uint, c_ulonglong, c_void};

use crate::drivers::network::IP4Addr;


#[repr(C)]
pub(in crate::drivers) struct pwm_config {
    pub csr: u32,
    pub div: u32,
    pub top: u32,
}

pub(in crate::drivers) const GPIO_OUT: bool = true;
pub(in crate::drivers) const GPIO_IN: bool = false;  

#[allow(dead_code)]
pub(in crate::drivers) mod gpio_function_type {
    pub const GPIO_FUNC_HSTX: u32 = 0;
    pub const GPIO_FUNC_SPI: u32 = 1;
    pub const GPIO_FUNC_UART: u32 = 2;
    pub const GPIO_FUNC_I2C: u32 = 3;
    pub const GPIO_FUNC_PWM: u32 = 4;
    pub const GPIO_FUNC_SIO: u32 = 5;
    pub const GPIO_FUNC_PIO0: u32 = 6;
    pub const GPIO_FUNC_PIO1: u32 = 7;
    pub const GPIO_FUNC_PIO2: u32 = 8;
    pub const GPIO_FUNC_GPCK: u32 = 9;
    pub const GPIO_FUNC_XIP_CS1: u32 = 9;
    pub const GPIO_FUNC_CORESIGHT_TRACE: u32 = 9;
    pub const GPIO_FUNC_USB: u32 = 10;
    pub const GPIO_FUNC_UART_AUX: u32 = 11;
    pub const GPIO_FUNC_NULL: u32 = 0x1f;
}

#[allow(dead_code)]
#[repr(C)]
pub(crate) enum pico_error_codes {
    PICO_OK = 0,                                ///< No error; the operation succeeded
    PICO_ERROR_GENERIC = -1,                    ///< An unspecified error occurred
    PICO_ERROR_TIMEOUT = -2,                    ///< The function failed due to timeout
    PICO_ERROR_NO_DATA = -3,                    ///< Attempt for example to read from an empty buffer/FIFO
    PICO_ERROR_NOT_PERMITTED = -4,              ///< Permission violation e.g. write to read-only flash partition, or security violation
    PICO_ERROR_INVALID_ARG = -5,                ///< Argument is outside of range of supported values`
    PICO_ERROR_IO = -6,                         ///< An I/O error occurred
    PICO_ERROR_BADAUTH = -7,                    ///< The authorization failed due to bad credentials
    PICO_ERROR_CONNECT_FAILED = -8,             ///< The connection failed
    PICO_ERROR_INSUFFICIENT_RESOURCES = -9,     ///< Dynamic allocation of resources failed
    PICO_ERROR_INVALID_ADDRESS = -10,           ///< Address argument was out-of-bounds or was determined to be an address that the caller may not access
    PICO_ERROR_BAD_ALIGNMENT = -11,             ///< Address was mis-aligned (usually not on word boundary)
    PICO_ERROR_INVALID_STATE = -12,             ///< Something happened or failed to happen in the past, and consequently we (currently) can't service the request
    PICO_ERROR_BUFFER_TOO_SMALL = -13,          ///< A user-allocated buffer was too small to hold the result or working state of this function
    PICO_ERROR_PRECONDITION_NOT_MET = -14,      ///< The call failed because another function must be called first
    PICO_ERROR_MODIFIED_DATA = -15,             ///< Cached data was determined to be inconsistent with the actual version of the data
    PICO_ERROR_INVALID_DATA = -16,              ///< A data structure failed to validate
    PICO_ERROR_NOT_FOUND = -17,                 ///< Attempted to access something that does not exist; or, a search failed
    PICO_ERROR_UNSUPPORTED_MODIFICATION = -18,  ///< Write is impossible based on previous writes; e.g. attempted to clear an OTP bit
    PICO_ERROR_LOCK_REQUIRED = -19,             ///< A required lock is not owned
    PICO_ERROR_VERSION_MISMATCH = -20,          ///< A version mismatch occurred (e.g. trying to run PIO version 1 code on RP2040)
    PICO_ERROR_RESOURCE_IN_USE = -21,           
}

#[repr(u32)]
#[derive(Clone, Copy)]
pub(in crate::drivers) enum gpio_irq_level {
    GPIO_IRQ_LEVEL_LOW = 0x1,  
    GPIO_IRQ_LEVEL_HIGH = 0x2, 
    GPIO_IRQ_EDGE_FALL = 0x4,  
    GPIO_IRQ_EDGE_RISE = 0x8  
}


#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) enum uart_parity {
    UART_PARITY_NONE = 0,
    UART_PARITY_EVEN = 1,
    UART_PARITY_ODD = 2,
}

#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum aes_mode {
    AES_ENCRYPT = 1,
    AES_DECRYPT = 0,
}

#[allow(dead_code)]
pub(in crate::drivers) struct MbedtlsAes (pub *mut c_void);

unsafe impl Send for MbedtlsAes {}
unsafe impl Sync for MbedtlsAes {}


// Type aliases for littlefs types
pub(crate) type LfsSize = u32;
pub(crate) type LfsSsize = i32;
pub(crate) type LfsSoff = i32;
pub(crate) type LfsOff = u32;

pub(in crate::drivers) mod cyw43_auth {
    ///< No authorisation required (open)
    pub const OPEN: u32 = 0;

    ///< WPA authorisation
    pub const WPA_TKIP_PSK: u32 = 0x00200002;

    ///< WPA2 authorisation (preferred)
    pub const WPA2_AES_PSK: u32 = 0x00400004;

    ///< WPA2/WPA mixed authorisation
    pub const WPA2_MIXED_PSK: u32 = 0x00400006;

    ///< WPA3 AES authorisation
    pub const WPA3_SAE_AES_PSK: u32 = 0x01000004;

    ///< WPA2/WPA3 authorisation
    pub const WPA3_WPA2_AES_PSK: u32 = 0x01400004;
}

pub(in crate::drivers) type ip_addr = IP4Addr;

pub(in crate::drivers) mod cyw43_status {
    ///< link is down
    pub const CYW43_LINK_DOWN   : i32 = 0;
    ///< Connected to wifi
    pub const CYW43_LINK_JOIN   : i32 = 1;
    ///< Connected to wifi, but no IP address
    pub const CYW43_LINK_NOIP   : i32 = 2;
    ///< Connected to wifi with an IP address
    pub const CYW43_LINK_UP     : i32 = 3;
    ///< Connection failed
    pub const CYW43_LINK_FAIL   : i32 = -1;
    ///< No matching SSID found (could be out of range, or down)
    pub const CYW43_LINK_NONET  : i32 = -2;
    ///< Authenticatation failure
    pub const CYW43_LINK_BADAUTH: i32 = -3;
}

#[allow(dead_code)]
pub(in crate::drivers) mod lwip_ip_addr_type {
  /** IPv4 */
  pub const IPADDR_TYPE_V4: u8 = 0;
  /** IPv6 */
  pub const IPADDR_TYPE_V6: u8 = 6;
  /** IPv4+IPv6 ("dual-stack") */
  pub const IPADDR_TYPE_ANY: u8 = 46;
}

#[allow(dead_code)]
#[repr(i8)]
pub(in crate::drivers) enum err_enum {
/** No error, everything OK. */
  ERR_OK         = 0,
/** Out of memory error.     */
  ERR_MEM        = -1,
/** Buffer error.            */
  ERR_BUF        = -2,
/** Timeout.                 */
  ERR_TIMEOUT    = -3,
/** Routing problem.         */
  ERR_RTE        = -4,
/** Operation in progress    */
  ERR_INPROGRESS = -5,
/** Illegal value.           */
  ERR_VAL        = -6,
/** Operation would block.   */
  ERR_WOULDBLOCK = -7,
/** Address in use.          */
  ERR_USE        = -8,
/** Already connecting.      */
  ERR_ALREADY    = -9,
/** Conn already established.*/
  ERR_ISCONN     = -10,
/** Not connected.           */
  ERR_CONN       = -11,
/** Low-level netif error    */
  ERR_IF         = -12,

/** Connection aborted.      */
  ERR_ABRT       = -13,
/** Connection reset.        */
  ERR_RST        = -14,
/** Connection closed.       */
  ERR_CLSD       = -15,
/** Illegal argument.        */
  ERR_ARG        = -16
} 


#[repr(C)]
pub(in crate::drivers) struct pbuf {
    /// next pbuf in singly linked pbuf chain
    pub next: *mut pbuf,
    
    /// pointer to the actual data in the buffer
    pub payload: *mut c_void,
    
    /// total length of this buffer and all next buffers in chain
    /// belonging to the same packet.
    ///
    /// For non-queue packet chains this is the invariant:
    /// p->tot_len == p->len + (p->next? p->next->tot_len: 0)
    pub tot_len: u16,
    
    /// length of this buffer
    pub len: u16,
    
    /// a bit field indicating pbuf type and allocation sources
    /// (see PBUF_TYPE_FLAG_*, PBUF_ALLOC_FLAG_* and PBUF_TYPE_ALLOC_SRC_MASK)
    pub type_internal: u8,
    
    /// misc flags
    pub flags: u8,
    
    /// the reference count always equals the number of pointers
    /// that refer to this pbuf. This can be pointers from an application,
    /// the stack itself, or pbuf->next pointers from a chain.
    pub ref_count: u8,  // 'ref' è una keyword in Rust, rinominato in 'ref_count'
    
    /// For incoming packets, this contains the input netif's index
    pub if_idx: u8,
    
    // In case the user needs to store data custom data on a pbuf
    // LWIP_PBUF_CUSTOM_DATA (se necessario, aggiungi qui i campi custom)
}

pub(in crate::drivers) type udp_recv_fn = unsafe extern "C" fn( arg: *mut c_void, pcb: *mut udp_pcb, p: *mut pbuf, addr: *const ip_addr, port: u16);

/// The UDP protocol control block
#[repr(C)]
pub(in crate::drivers) struct udp_pcb {
    // Common members from IP_PCB macro
    /// IP addresses in network byte order
    pub local_ip: ip_addr,
    pub remote_ip: ip_addr,
    /// Bound netif index
    pub netif_idx: u8,
    /// Socket options
    pub so_options: u8,
    /// Type Of Service
    pub tos: u8,
    /// Time To Live
    pub ttl: u8,
    
    // Protocol specific PCB members
    pub next: *mut udp_pcb,
    pub flags: u8,
    /// Ports are in host byte order
    pub local_port: u16,
    pub remote_port: u16,
    /// Receive callback function
    pub recv: Option<udp_recv_fn>,
    /// User-supplied argument for the recv callback
    pub recv_arg: *mut c_void,
}

// littlefs wrapper: C on both targets, src/pico/hhg-lfs-wrapper.c on the
// board and its twin src/emulator/hhg-lfs-wrapper.c on the host
#[allow(dead_code)]
unsafe extern "C" {
    pub(in crate::drivers) fn hhg_flash_mount(format: bool) -> c_int;
    pub(in crate::drivers) fn hhg_flash_open(path: *const c_char, flags: c_int, err: *mut c_int) -> *mut c_void;
    pub(in crate::drivers) fn hhg_flash_close(file: *mut c_void) -> c_int;
    pub(in crate::drivers) fn hhg_flash_write(file: *mut c_void, buffer: *const c_void, size: LfsSize) -> LfsSsize;
    pub(in crate::drivers) fn hhg_flash_read(file: *mut c_void, buffer: *mut c_void, size: LfsSize) -> LfsSsize;
    pub(in crate::drivers) fn hhg_flash_rewind(file: *mut c_void) -> c_int;
    pub(in crate::drivers) fn hhg_flash_umount() -> c_int;
    pub(in crate::drivers) fn hhg_flash_remove(path: *const c_char) -> c_int;
    pub(in crate::drivers) fn hhg_flash_rename(oldpath: *const c_char, newpath: *const c_char) -> c_int;
    pub(in crate::drivers) fn hhg_flash_fsstat(
        block_size: *mut LfsSize,
        block_count: *mut LfsSize,
        blocks_used: *mut LfsSize,
    ) -> c_int;
    pub(in crate::drivers) fn hhg_flash_lseek(file: *mut c_void, off: LfsSoff, whence: c_int) -> LfsSoff;
    pub(in crate::drivers) fn hhg_flash_truncate(file: *mut c_void, size: LfsOff) -> c_int;
    pub(in crate::drivers) fn hhg_flash_tell(file: *mut c_void) -> LfsSoff;
    pub(in crate::drivers) fn hhg_flash_stat(
        path: *const c_char,
        type_: *mut u8,
        size: *mut LfsSize,
        name: *mut c_char,
    ) -> c_int;
    pub(in crate::drivers) fn hhg_flash_getattr(
        path: *const c_char,
        type_: u8,
        buffer: *mut c_void,
        size: LfsSize,
    ) -> LfsSsize;
    pub(in crate::drivers) fn hhg_flash_setattr(
        path: *const c_char,
        type_: u8,
        buffer: *const c_void,
        size: LfsSize,
    ) -> c_int;
    pub(in crate::drivers) fn hhg_flash_removeattr(path: *const c_char, type_: u8) -> c_int;
    pub(in crate::drivers) fn hhg_flash_fflush(file: *mut c_void) -> c_int;
    pub(in crate::drivers) fn hhg_flash_size(file: *mut c_void) -> LfsSoff;
    pub(in crate::drivers) fn hhg_flash_mkdir(path: *const c_char) -> c_int;
    pub(in crate::drivers) fn hhg_flash_dir_open(path: *const c_char) -> *mut c_void;
    pub(in crate::drivers) fn hhg_flash_dir_close(dir: *mut c_void) -> c_int;
    pub(in crate::drivers) fn hhg_flash_dir_read(
        dir: *mut c_void,
        type_: *mut u8,
        size: *mut LfsSize,
        name: *mut c_char,
    ) -> c_int;
    pub(in crate::drivers) fn hhg_flash_dir_seek(dir: *mut c_void, off: LfsOff) -> c_int;
    pub(in crate::drivers) fn hhg_flash_dir_tell(dir: *mut c_void) -> LfsSoff;
    pub(in crate::drivers) fn hhg_flash_dir_rewind(dir: *mut c_void) -> c_int;
    pub(in crate::drivers) fn hhg_flash_errmsg(err: c_int) -> *const c_char;
}

#[cfg(feature = "emulator")]
pub(in crate::drivers) use crate::drivers::emulator::hal::*;

#[cfg(feature = "pico")]
#[allow(dead_code)]
unsafe extern "C" {
    pub(in crate::drivers) fn hhg_gpio_init(gpio: u32);
    pub(in crate::drivers) fn hhg_gpio_set_dir(gpio: u32, out: bool);
    pub(in crate::drivers) fn hhg_gpio_put(gpio: u32, value: bool);
    pub(in crate::drivers) fn hhg_gpio_get(gpio: u32) -> bool;
    pub(in crate::drivers) fn hhg_gpio_pull_up(gpio: u32);
    pub(in crate::drivers) fn hhg_gpio_pull_down(gpio: u32);
    pub(in crate::drivers) fn hhg_gpio_disable_pulls(gpio: u32);
    pub(in crate::drivers) fn hhg_gpio_set_function(gpio: u32, fn_: u32);
    pub(in crate::drivers) fn hhg_pwm_gpio_to_slice_num(gpio: u32) -> u32;
    pub(in crate::drivers) fn hhg_pwm_get_default_config() -> pwm_config;
    pub(in crate::drivers) fn hhg_pwm_config_set_clkdiv(c: *mut pwm_config, div: f32);
    pub(in crate::drivers) fn hhg_pwm_config_set_wrap(c: *mut pwm_config, wrap: u16);
    pub(in crate::drivers) fn hhg_pwm_init(slice_num: u32, c: *mut pwm_config, start: bool);
    pub(in crate::drivers) fn hhg_pwm_set_gpio_level(gpio: u32, level: u16);
    pub(in crate::drivers) fn hhg_gpio_set_irq_enabled_with_callback(gpio: u32, events: u32, enabled: bool, callback: extern "C" fn());
    pub(in crate::drivers) fn hhg_gpio_set_irq_enabled(gpio: u32, events: u32, enabled: bool);

    pub(in crate::drivers) fn hhg_uart_init(baudrate: c_uint) -> c_uint;
    pub(in crate::drivers) fn hhg_uart_deinit();
    pub(in crate::drivers) fn hhg_uart_set_hw_flow(cts: bool, rts: bool);
    pub(in crate::drivers) fn hhg_uart_set_format(data_bits: c_uint, stop_bits: c_uint, parity: uart_parity);
    pub(in crate::drivers) fn hhg_uart_set_fifo_enabled(enabled: bool);
    pub(in crate::drivers) fn hhg_uart_irq_set_exclusive_handler(handler: unsafe extern "C" fn());
    pub(in crate::drivers) fn hhg_uart_irq_set_enabled(enabled: bool);
    pub(in crate::drivers) fn hhg_uart_irq_set_high_priority();
    pub(in crate::drivers) fn hhg_uart_set_irq_enables(rx_en: bool, tx_en: bool);
    pub(in crate::drivers) fn hhg_uart_clear_irq();
    pub(in crate::drivers) fn hhg_uart_is_readable() -> bool;
    pub(in crate::drivers) fn hhg_uart_getc() -> u8;
    pub(in crate::drivers) fn hhg_uart_read(dst: *mut u8, len: usize) -> usize;
    pub(in crate::drivers) fn hhg_uart_putc(c: u8);

    pub(in crate::drivers) fn hhg_adc_gpio_init(gpio: c_uint) -> bool;
    pub(in crate::drivers) fn hhg_adc_init();
    pub(in crate::drivers) fn hhg_adc_set_temp_sensor_enabled(enable: bool);
    pub(in crate::drivers) fn hhg_adc_select_input(input: c_uint);
    pub(in crate::drivers) fn hhg_adc_read() -> u16;

    pub(in crate::drivers) fn hhg_cyw43_arch_gpio_put(wl_gpio: u32, value: bool);
    pub(in crate::drivers) fn hhg_cyw43_arch_gpio_get(wl_gpio: u32) -> bool;
    pub(in crate::drivers) fn hhg_cyw43_arch_init_with_country(country_code: c_uint) -> c_int;
    pub(in crate::drivers) fn hhg_cyw43_arch_deinit();
    pub(in crate::drivers) fn hhg_cyw43_arch_enable_sta_mode();
    pub(in crate::drivers) fn hhg_cyw43_arch_disable_sta_mode();
    pub(in crate::drivers) fn hhg_cyw43_wifi_link_status(itf: c_int) -> c_int;
    pub(in crate::drivers) fn hhg_cyw43_arch_wifi_connect(ssid: *const c_char, pw: *const c_char, auth: c_uint) -> c_int;
    pub(in crate::drivers) fn hhg_cyw43_arch_poll();
    pub(in crate::drivers) fn hhg_cyw43_arch_lwip_begin();
    pub(in crate::drivers) fn hhg_cyw43_arch_lwip_end();
    pub(in crate::drivers) fn hhg_cyw43_wifi_get_rssi(rssi: *mut i32) -> i32;

    pub(in crate::drivers) fn hhg_dhcp_get_ip_address() -> *const c_char;
    pub(in crate::drivers) fn hhg_dhcp_get_binary_ip_address() -> c_uint;
    pub(in crate::drivers) fn hhg_dhcp_supplied_address() -> bool;
    pub(in crate::drivers) fn hhg_udp_new_ip_type(_type: c_uchar) -> *mut udp_pcb;
    pub(in crate::drivers) fn hhg_pbuf_copy_partial(buf: *mut pbuf, dataptr: *mut c_void, len: u16, offset: u16) -> u16;
    pub(in crate::drivers) fn hhg_pbuf_alloc(length: c_ushort) -> *mut pbuf;
    pub(in crate::drivers) fn hhg_pbuf_free(p: *mut pbuf) -> c_uchar;
    pub(in crate::drivers) fn hhg_pbuf_get_at(p: * const pbuf, offset: u16) -> u8;
    pub(in crate::drivers) fn hhg_netif_is_link_up() -> c_uchar;
    pub(in crate::drivers) fn hhg_ip_addr_cmp(addr: *const ip_addr, addr2: *const ip_addr) -> i32;
    pub(in crate::drivers) fn hhg_dns_gethostbyname(hostname: *const c_char, addr: *mut ip_addr, dns_found_callback: extern "C" fn(name: *const c_char, ipaddr: *const ip_addr, callback_arg: *mut c_void), callback_arg: *mut c_void) -> i8;
    pub(in crate::drivers) fn hhg_udp_sendto(buf: *mut udp_pcb, p: *mut pbuf, ipaddr: *const ip_addr, port: u16) -> i8;
    pub(in crate::drivers) fn hhg_udp_recv(pcb: *mut udp_pcb, recv: udp_recv_fn ,  recv_arg: *mut c_void);
    pub(in crate::drivers) fn hhg_udp_remove(pcb: *mut udp_pcb);

    pub(in crate::drivers) fn hhg_i2c_instance(i2c_num: u8) -> *mut c_void;
    pub(in crate::drivers) fn hhg_i2c_init(i2c: *mut c_void, baudrate: c_uint) -> c_uint;
    pub(in crate::drivers) fn hhg_i2c0_init_pins_with_func();
    pub(in crate::drivers) fn hhg_i2c1_init_pins_with_func();
    pub(in crate::drivers) fn hhg_i2c_write_blocking(i2c: *mut c_void, addr: u8, src: *const u8, len: usize, nostop: bool) -> i32;
    pub(in crate::drivers) fn hhg_i2c_write_blocking_dma(i2c: *mut c_void, addr: u8, src: *const u8, len: usize, nostop: bool) -> i32;
    pub(in crate::drivers) fn hhg_i2c_read_blocking(i2c: *mut c_void, addr: u8, dst: *mut u8, len: usize, nostop: bool) -> i32;
    pub(in crate::drivers) fn hhg_i2c_deinit(i2c: *mut c_void);
    
    pub(in crate::drivers) fn hhg_get_unique_id(id_buffer: *mut u8);
    pub(in crate::drivers) fn hhg_system_reset() -> !;

    pub(in crate::drivers) fn hhg_mbedtls_aes_init() -> *mut c_void;
    pub(in crate::drivers) fn hhg_mbedtls_aes_setkey_enc(aes: *mut c_void, key: *const u8, keybits: u32) -> i32;
    pub(in crate::drivers) fn hhg_mbedtls_aes_crypt_cbc(aes: *mut c_void, mode: i32, length: usize, iv: *mut u8, input: *const u8, output: *mut u8) -> i32;
    pub(in crate::drivers) fn hhg_mbedtls_aes_setkey_dec(aes: *mut c_void, key: *const u8, keybits: u32) -> i32;
    pub(in crate::drivers) fn hhg_mbedtls_aes_free(aes: *mut c_void);

    pub(in crate::drivers) fn hhg_pico_sha256_start_blocking(state: *mut *mut c_void, use_dma: bool) -> c_int;
    pub(in crate::drivers) fn hhg_pico_sha256_update_blocking(state: *mut c_void, data: *const c_uchar, data_size_bytes: usize);
    pub(in crate::drivers) fn hhg_pico_sha256_finish(state: *mut c_void, out: *mut c_uchar);

    pub(in crate::drivers) fn hhg_powman_timer_set_ms(time_ms: c_ulonglong);
    pub(in crate::drivers) fn hhg_powman_timer_get_ms() -> c_ulonglong;

    pub(in crate::drivers) fn hhg_add_repeating_timer_ms(delay_ms: c_int, callback: extern "C" fn(*mut c_void), user_data: *mut c_void, out: *mut *mut c_void) -> bool;
    pub(in crate::drivers) fn hhg_cancel_repeating_timer(timer: *mut c_void) -> bool;
}

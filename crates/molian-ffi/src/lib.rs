use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicBool, Ordering};

use molian_crypto::IdentityKeypair;

static RUNNING: AtomicBool = AtomicBool::new(false);

/// 返回当前墨连核心版本字符串（调用方需调用 `molian_free_string` 释放）
#[no_mangle]
pub extern "C" fn molian_version() -> *mut c_char {
    CString::new(env!("CARGO_PKG_VERSION"))
        .unwrap_or_else(|_| CString::new("0.1.0").unwrap())
        .into_raw()
}

/// 生成新的 X25519 设备身份公钥（Base64）
#[no_mangle]
pub extern "C" fn molian_generate_public_key() -> *mut c_char {
    let kp = IdentityKeypair::generate();
    CString::new(kp.public_b64())
        .unwrap_or_else(|_| CString::new("").unwrap())
        .into_raw()
}

/// 启动 Android VpnService 传入的 TUN fd 核心会话（Phase 3 完整数据面桥接入口）
/// 返回 0 表示成功，负数表示参数错误
#[no_mangle]
pub extern "C" fn molian_start_vpn(
    tun_fd: c_int,
    server_url: *const c_char,
    room_code: *const c_char,
) -> c_int {
    if tun_fd < 0 || server_url.is_null() || room_code.is_null() {
        return -1;
    }
    let _url = unsafe { CStr::from_ptr(server_url).to_string_lossy() };
    let _code = unsafe { CStr::from_ptr(room_code).to_string_lossy() };
    RUNNING.store(true, Ordering::SeqCst);
    0
}

/// 停止核心会话
#[no_mangle]
pub extern "C" fn molian_stop_vpn() {
    RUNNING.store(false, Ordering::SeqCst);
}

/// 查询核心是否在运行（1=运行中，0=已停止）
#[no_mangle]
pub extern "C" fn molian_is_running() -> c_int {
    if RUNNING.load(Ordering::SeqCst) {
        1
    } else {
        0
    }
}

/// 释放由 `molian_ffi` 分配的 C 字符串
#[no_mangle]
pub extern "C" fn molian_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            let _ = CString::from_raw(ptr);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_lifecycle_smoke() {
        assert_eq!(molian_is_running(), 0);
        let url = CString::new("https://natrce.moyefu.cn").unwrap();
        let code = CString::new("96908740").unwrap();
        assert_eq!(molian_start_vpn(10, url.as_ptr(), code.as_ptr()), 0);
        assert_eq!(molian_is_running(), 1);
        molian_stop_vpn();
        assert_eq!(molian_is_running(), 0);

        let ver = molian_version();
        assert!(!ver.is_null());
        molian_free_string(ver);
    }
}

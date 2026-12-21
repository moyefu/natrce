use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicBool, Ordering};

use molian_crypto::IdentityKeypair;

static RUNNING: AtomicBool = AtomicBool::new(false);

/// 返回当前墨连核心版本字符串（调用方需调用 `molian_free_string` 释放）
#[no_mangle]
pub extern "C" fn molian_version() -> *mut c_char {
    CString::new(env!("CARGO_PKG_VERSION"))
        .unwrap_or_else(|_| CString::new("0.2.0").unwrap())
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

/// 启动 Android VpnService 传入的 TUN fd 核心会话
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

#[no_mangle]
pub extern "C" fn molian_stop_vpn() {
    RUNNING.store(false, Ordering::SeqCst);
}

#[no_mangle]
pub extern "C" fn molian_is_running() -> c_int {
    if RUNNING.load(Ordering::SeqCst) {
        1
    } else {
        0
    }
}

#[no_mangle]
pub extern "C" fn molian_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            let _ = CString::from_raw(ptr);
        }
    }
}

// ============================================================
// Android JNI 导出（对应 cn.moyefu.molian.NativeBridge）
// ============================================================
#[cfg(target_os = "android")]
mod android_jni {
    use super::*;
    use jni::objects::{JClass, JString};
    use jni::sys::{jboolean, jint, jstring};
    use jni::JNIEnv;

    #[no_mangle]
    pub extern "system" fn Java_cn_moyefu_molian_NativeBridge_startVpn(
        mut env: JNIEnv,
        _class: JClass,
        tun_fd: jint,
        server_url: JString,
        room_code: JString,
    ) -> jint {
        let Ok(url) = env.get_string(&server_url) else {
            return -2;
        };
        let Ok(code) = env.get_string(&room_code) else {
            return -3;
        };
        let Ok(c_url) = CString::new(url.to_str().unwrap_or_default()) else {
            return -4;
        };
        let Ok(c_code) = CString::new(code.to_str().unwrap_or_default()) else {
            return -5;
        };
        molian_start_vpn(tun_fd, c_url.as_ptr(), c_code.as_ptr())
    }

    #[no_mangle]
    pub extern "system" fn Java_cn_moyefu_molian_NativeBridge_stopVpn(
        _env: JNIEnv,
        _class: JClass,
    ) {
        molian_stop_vpn();
    }

    #[no_mangle]
    pub extern "system" fn Java_cn_moyefu_molian_NativeBridge_isRunning(
        _env: JNIEnv,
        _class: JClass,
    ) -> jboolean {
        if molian_is_running() == 1 {
            1
        } else {
            0
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_cn_moyefu_molian_NativeBridge_generatePublicKey(
        env: JNIEnv,
        _class: JClass,
    ) -> jstring {
        let kp = IdentityKeypair::generate();
        match env.new_string(kp.public_b64()) {
            Ok(s) => s.into_raw(),
            Err(_) => std::ptr::null_mut(),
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

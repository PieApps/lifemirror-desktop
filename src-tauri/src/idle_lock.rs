use crate::db::VaultError;
use crate::vault_manager::{VaultManager, VaultStatus};
use serde::Serialize;
use std::sync::Arc;
#[cfg(any(windows, test))]
use std::time::Duration;

#[derive(Serialize, Clone, Copy, Debug)]
pub struct PlatformLockCapabilities {
    pub os_idle_monitor: bool,
    pub os_session_lock_monitor: bool,
}

pub fn platform_lock_capabilities() -> PlatformLockCapabilities {
    #[cfg(windows)]
    {
        PlatformLockCapabilities {
            os_idle_monitor: true,
            os_session_lock_monitor: true,
        }
    }
    #[cfg(not(windows))]
    {
        PlatformLockCapabilities {
            os_idle_monitor: false,
            os_session_lock_monitor: false,
        }
    }
}

/// Returns true iff `idle_lock_minutes > 0` and `idle_ms` meets or exceeds the configured threshold.
pub fn idle_exceeds_threshold(idle_ms: u64, idle_lock_minutes: u32) -> bool {
    if idle_lock_minutes == 0 {
        return false;
    }
    let threshold_ms = (idle_lock_minutes as u64).saturating_mul(60_000);
    idle_ms >= threshold_ms
}

/// Computes elapsed idle milliseconds from `GetTickCount64()` and `LASTINPUTINFO::dwTime`,
/// safely handling the 32-bit `dwTime` wraparound every ~49.7 days.
pub fn compute_win32_idle_ms(tick64: u64, last_input_dw_time: u32) -> u64 {
    let now32 = (tick64 & 0xFFFF_FFFF) as u32;
    now32.wrapping_sub(last_input_dw_time) as u64
}

/// Evaluates whether the vault should be locked for `idle_ms` and locks it if unlocked & idle.
/// Never locks while `Busy(Rekeying)` and respects `idle_lock_minutes == 0` (off).
/// Returns `Ok(Some(status))` when locked, `Ok(None)` when skipped, or `Err(VaultError::VaultBusy)` if rekeying.
pub fn evaluate_and_lock_if_idle(
    vm: &VaultManager,
    idle_ms: u64,
) -> Result<Option<VaultStatus>, VaultError> {
    if vm.is_busy() {
        return Err(VaultError::VaultBusy);
    }
    if !vm.is_unlocked() {
        return Ok(None);
    }
    let cfg = vm.vault_config_cached();
    if !idle_exceeds_threshold(idle_ms, cfg.idle_lock_minutes) {
        return Ok(None);
    }
    let status = vm.lock()?;
    Ok(Some(status))
}

/// Attempts an auto-lock (for OS idle, session lock, sleep, or non-Windows hide fallback).
/// Never interrupts `Busy(Rekeying)` and applies all locked UI/tray/window/event effects on success.
pub fn try_auto_lock(app: &tauri::AppHandle, vm: &VaultManager) -> bool {
    if vm.is_busy() || !vm.is_unlocked() {
        return false;
    }
    match vm.lock() {
        Ok(status) => {
            crate::apply_vault_locked_ui_effects(app, &status);
            true
        }
        Err(VaultError::VaultBusy) | Err(VaultError::CannotUnlockDatabase) => false,
        Err(_) => false,
    }
}

pub fn trigger_auto_lock_async(app: tauri::AppHandle, vm: Arc<VaultManager>) {
    if vm.is_busy() || !vm.is_unlocked() {
        return;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let _ = try_auto_lock(&app, &vm);
    });
}

#[cfg(windows)]
pub fn query_windows_idle_ms() -> Option<u64> {
    #[repr(C)]
    struct LastInputInfo {
        cb_size: u32,
        dw_time: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetLastInputInfo(plii: *mut LastInputInfo) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
    }

    let mut lii = LastInputInfo {
        cb_size: std::mem::size_of::<LastInputInfo>() as u32,
        dw_time: 0,
    };
    let ok = unsafe { GetLastInputInfo(&mut lii) };
    if ok == 0 {
        return None;
    }
    let tick64 = unsafe { GetTickCount64() };
    Some(compute_win32_idle_ms(tick64, lii.dw_time))
}

#[cfg(windows)]
mod windows_monitors {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    const WM_DESTROY: u32 = 0x0002;
    const WM_POWERBROADCAST: u32 = 0x0218;
    const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
    const PBT_APMSUSPEND: usize = 0x0004;
    const WTS_SESSION_LOCK: usize = 0x7;
    const NOTIFY_FOR_THIS_SESSION: u32 = 0;
    const WS_OVERLAPPED: u32 = 0x0000_0000;
    const GWLP_USERDATA: i32 = -21;

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: *mut c_void,
        h_icon: *mut c_void,
        h_cursor: *mut c_void,
        hbr_background: *mut c_void,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: *mut c_void,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(lp_wnd_class: *const WndClassW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: *mut c_void,
            h_menu: *mut c_void,
            h_instance: *mut c_void,
            lp_param: *mut c_void,
        ) -> *mut c_void;
        fn DefWindowProcW(
            h_wnd: *mut c_void,
            msg: u32,
            w_param: usize,
            l_param: isize,
        ) -> isize;
        fn GetMessageW(
            lp_msg: *mut Msg,
            h_wnd: *mut c_void,
            w_msg_filter_min: u32,
            w_msg_filter_max: u32,
        ) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn SetWindowLongPtrW(h_wnd: *mut c_void, n_index: i32, dw_new_long: isize) -> isize;
        fn GetWindowLongPtrW(h_wnd: *mut c_void, n_index: i32) -> isize;
        fn PostQuitMessage(n_exit_code: i32);
    }

    #[link(name = "wtsapi32")]
    extern "system" {
        fn WTSRegisterSessionNotification(h_wnd: *mut c_void, dw_flags: u32) -> i32;
        fn WTSUnRegisterSessionNotification(h_wnd: *mut c_void) -> i32;
    }

    struct MonitorCtx {
        app: tauri::AppHandle,
        vm: Arc<VaultManager>,
    }

    unsafe extern "system" fn lock_monitor_wnd_proc(
        hwnd: *mut c_void,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        match msg {
            WM_WTSSESSION_CHANGE if w_param == WTS_SESSION_LOCK => {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const MonitorCtx;
                if !ptr.is_null() {
                    let ctx = &*ptr;
                    if ctx.vm.vault_config_cached().lock_on_sleep {
                        trigger_auto_lock_async(ctx.app.clone(), ctx.vm.clone());
                    }
                }
                0
            }
            WM_POWERBROADCAST if w_param == PBT_APMSUSPEND => {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const MonitorCtx;
                if !ptr.is_null() {
                    let ctx = &*ptr;
                    if ctx.vm.vault_config_cached().lock_on_sleep {
                        trigger_auto_lock_async(ctx.app.clone(), ctx.vm.clone());
                    }
                }
                1 // TRUE
            }
            WM_DESTROY => {
                let _ = WTSUnRegisterSessionNotification(hwnd);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub fn start(app: tauri::AppHandle, vm: Arc<VaultManager>) {
        // 1. OS-wide GetLastInputInfo + GetTickCount64 idle monitor (works while hidden in tray)
        let app_idle = app.clone();
        let vm_idle = vm.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(5));
            if vm_idle.is_busy() || !vm_idle.is_unlocked() {
                continue;
            }
            let cfg = vm_idle.vault_config_cached();
            if cfg.idle_lock_minutes == 0 {
                continue;
            }
            if let Some(idle_ms) = query_windows_idle_ms() {
                if idle_exceeds_threshold(idle_ms, cfg.idle_lock_minutes) {
                    let _ = try_auto_lock(&app_idle, &vm_idle);
                }
            }
        });

        // 2. Hidden top-level Win32 message window for WTS_SESSION_LOCK & PBT_APMSUSPEND
        std::thread::spawn(move || unsafe {
            let h_instance = GetModuleHandleW(null());
            let class_name = to_wide(&format!(
                "LifeMirrorLockMonitor_{}",
                std::process::id()
            ));
            let window_title = to_wide("LifeMirror Lock Monitor");

            let wc = WndClassW {
                style: 0,
                lpfn_wnd_proc: Some(lock_monitor_wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance,
                h_icon: null_mut(),
                h_cursor: null_mut(),
                hbr_background: null_mut(),
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            // Top-level unshown WS_OVERLAPPED window (not HWND_MESSAGE) receives both
            // WM_WTSSESSION_CHANGE and broadcast WM_POWERBROADCAST messages.
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                window_title.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                h_instance,
                null_mut(),
            );
            if hwnd.is_null() {
                crate::logging::log_category_err("idle_lock", "win32_monitor_window_failed");
                return;
            }

            let ctx = Box::new(MonitorCtx { app, vm });
            let ctx_ptr = Box::into_raw(ctx);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_ptr as isize);

            if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) == 0 {
                crate::logging::log_category_err("idle_lock", "wts_register_failed");
            }

            let mut msg = std::mem::zeroed::<Msg>();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ctx_ptr));
        });
    }
}

pub fn start_idle_and_session_monitors(app: tauri::AppHandle, vm: Arc<VaultManager>) {
    #[cfg(windows)]
    {
        windows_monitors::start(app, vm);
    }
    #[cfg(not(windows))]
    {
        let _ = (app, vm);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{MockKeyStore, VaultLock};
    use crate::vault_manager::VaultSessionKind;
    use crate::vault_meta::VaultConfig;

    #[test]
    fn test_phase3_stage3_idle_threshold_and_win32_wraparound() {
        // idle_lock_minutes == 0 is always off
        assert!(!idle_exceeds_threshold(0, 0));
        assert!(!idle_exceeds_threshold(u64::MAX, 0));

        // 5 minutes = 300_000 ms
        assert!(!idle_exceeds_threshold(299_999, 5));
        assert!(idle_exceeds_threshold(300_000, 5));
        assert!(idle_exceeds_threshold(600_000, 5));

        // Normal Win32 tick math
        assert_eq!(compute_win32_idle_ms(500_000, 200_000), 300_000);
        // 32-bit dwTime wraparound after 49.7 days
        assert_eq!(
            compute_win32_idle_ms(0x1_0000_0064, u32::MAX - 99),
            200
        );
    }

    #[cfg(windows)]
    #[test]
    fn test_phase3_stage3_win32_get_last_input_info_smoke() {
        let idle_ms = query_windows_idle_ms();
        assert!(
            idle_ms.is_some(),
            "GetLastInputInfo + GetTickCount64 should return a valid idle duration on Windows"
        );
    }

    #[test]
    fn test_phase3_stage3_idle_lock_respects_zero_and_busy_rekey() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_p3_s3_idle_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let store = Arc::new(MockKeyStore::new());
        let vm = Arc::new(VaultManager::new(db_path.clone(), store));
        let cfg_off = VaultConfig::default();
        vm.init_new_vault("stage3-pass-1", &cfg_off).unwrap();

        // 1. idle_lock_minutes == 0 (off) must never lock
        assert!(evaluate_and_lock_if_idle(&vm, 3_600_000).unwrap().is_none());
        assert!(vm.is_unlocked());

        // 2. Enable 5m idle timeout
        vm.update_vault_config(false, 5, false, None).unwrap();
        assert!(evaluate_and_lock_if_idle(&vm, 299_999).unwrap().is_none());
        assert!(vm.is_unlocked());

        // 3. Idle lock must NOT fire during rekey (Busy)
        let shared = VaultLock::try_shared(&temp_dir).unwrap();
        let vm_bg = vm.clone();
        let handle = std::thread::spawn(move || vm_bg.rekey_with_passphrase("stage3-pass-2"));

        let mut saw_busy = false;
        for _ in 0..40 {
            if vm.is_busy() {
                let res = evaluate_and_lock_if_idle(&vm, 900_000);
                assert!(matches!(res, Err(VaultError::VaultBusy)));
                assert!(vm.is_busy());
                saw_busy = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(saw_busy);
        assert!(matches!(handle.join().unwrap(), Err(VaultError::VaultBusy)));
        drop(shared);
        assert!(vm.is_unlocked());

        // 4. Once back in Unlocked and idle threshold met, idle lock transitions to Locked
        let locked = evaluate_and_lock_if_idle(&vm, 300_000)
            .unwrap()
            .expect("Expected idle lock to trigger at 5m");
        assert_eq!(locked.state, VaultSessionKind::Locked);
        assert!(!vm.is_unlocked());

        drop(vm);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}

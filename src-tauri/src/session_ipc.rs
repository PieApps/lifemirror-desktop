use crate::db::VaultError;
use crate::vault_manager::VaultManager;
#[cfg(unix)]
use interprocess::local_socket::GenericFilePath;
#[cfg(windows)]
use interprocess::local_socket::GenericNamespaced;
use interprocess::local_socket::{prelude::*, ListenerOptions, Name};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

#[derive(Debug)]
pub enum IpcSessionStatus {
    Unlocked(Zeroizing<String>),
    Locked,
    Busy,
    GuiNotRunning,
}

fn db_dir_hash(db_dir: &Path) -> String {
    let canonical = std::fs::canonicalize(db_dir).unwrap_or_else(|_| db_dir.to_path_buf());
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

fn ipc_endpoint_name(db_dir: &Path) -> std::io::Result<Name<'static>> {
    let hash = db_dir_hash(db_dir);
    #[cfg(windows)]
    {
        format!("lifemirror-vault-ipc-{hash}").to_ns_name::<GenericNamespaced>()
    }
    #[cfg(unix)]
    {
        let euid = unsafe { libc::geteuid() };
        let candidate = db_dir.join(format!(".lm-ipc-{hash}.sock"));
        let path = if candidate.as_os_str().len() <= 96 {
            candidate
        } else {
            std::env::temp_dir().join(format!("lm-ipc-{euid}-{hash}.sock"))
        };
        path.to_fs_name::<GenericFilePath>()
    }
}

#[cfg(windows)]
fn is_same_user_peer(stream: &LocalSocketStream) -> bool {
    use std::ffi::c_void;

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_USER_CLASS: u32 = 1;

    #[repr(C)]
    struct SidAndAttributes {
        sid: *mut c_void,
        attributes: u32,
    }

    #[repr(C)]
    struct TokenUser {
        user: SidAndAttributes,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> *mut c_void;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(
            process_handle: *mut c_void,
            desired_access: u32,
            token_handle: *mut *mut c_void,
        ) -> i32;
        fn GetTokenInformation(
            token_handle: *mut c_void,
            token_information_class: u32,
            token_information: *mut c_void,
            token_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
        fn EqualSid(p_sid1: *mut c_void, p_sid2: *mut c_void) -> i32;
    }

    let Ok(creds) = stream.peer_creds() else {
        return false;
    };
    let Some(peer_pid) = creds.pid() else {
        return false;
    };

    unsafe {
        let mut my_token: *mut c_void = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut my_token) == 0 {
            return false;
        }
        let mut my_buf = [0u64; 32];
        let mut my_len = 0u32;
        let my_ok = GetTokenInformation(
            my_token,
            TOKEN_USER_CLASS,
            my_buf.as_mut_ptr().cast(),
            std::mem::size_of_val(&my_buf) as u32,
            &mut my_len,
        );
        CloseHandle(my_token);
        if my_ok == 0 {
            return false;
        }

        let peer_proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, peer_pid);
        if peer_proc.is_null() {
            return false;
        }
        let mut peer_token: *mut c_void = std::ptr::null_mut();
        let open_tok_ok = OpenProcessToken(peer_proc, TOKEN_QUERY, &mut peer_token);
        CloseHandle(peer_proc);
        if open_tok_ok == 0 {
            return false;
        }
        let mut peer_buf = [0u64; 32];
        let mut peer_len = 0u32;
        let peer_ok = GetTokenInformation(
            peer_token,
            TOKEN_USER_CLASS,
            peer_buf.as_mut_ptr().cast(),
            std::mem::size_of_val(&peer_buf) as u32,
            &mut peer_len,
        );
        CloseHandle(peer_token);
        if peer_ok == 0 {
            return false;
        }

        let my_user = &*(my_buf.as_ptr().cast::<TokenUser>());
        let peer_user = &*(peer_buf.as_ptr().cast::<TokenUser>());
        EqualSid(my_user.user.sid, peer_user.user.sid) != 0
    }
}

#[cfg(unix)]
fn is_same_user_peer(stream: &LocalSocketStream) -> bool {
    let Ok(creds) = stream.peer_creds() else {
        return false;
    };
    let my_euid = unsafe { libc::geteuid() };
    creds.euid() == Some(my_euid)
}

#[cfg(not(any(windows, unix)))]
fn is_same_user_peer(_stream: &LocalSocketStream) -> bool {
    false
}

fn create_listener(name: Name<'static>) -> std::io::Result<LocalSocketListener> {
    let opts = ListenerOptions::new().name(name).try_overwrite(true);
    #[cfg(unix)]
    let opts = {
        use interprocess::os::unix::local_socket::ListenerOptionsExt;
        opts.mode(0o600)
    };
    opts.create_sync()
}

fn handle_client(mut stream: LocalSocketStream, vm: &VaultManager) {
    let _ = stream.set_recv_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_send_timeout(Some(Duration::from_millis(500)));

    if !is_same_user_peer(&stream) {
        crate::logging::log_category_err("session_ipc", "rejected_unauthorized_peer");
        return;
    }

    let mut req = String::new();
    {
        let mut reader = BufReader::new(&mut stream);
        let Ok(n) = reader.read_line(&mut req) else {
            return;
        };
        if n == 0 || n > 64 {
            return;
        }
    }

    if req.trim() != "GET_KEY" {
        let _ = stream.write_all(b"ERR\n");
        let _ = stream.flush();
        return;
    }

    match vm.active_key_for_ipc() {
        Ok(key) => {
            let resp = Zeroizing::new(format!("KEY {}\n", key.as_str()));
            let _ = stream.write_all(resp.as_bytes());
        }
        Err(VaultError::VaultBusy) => {
            let _ = stream.write_all(b"BUSY\n");
        }
        Err(_) => {
            let _ = stream.write_all(b"LOCKED\n");
        }
    }
    let _ = stream.flush();
}

/// Starts the same-user local IPC server for the running Desktop GUI so headless
/// `--native-host` subprocesses can query session lock state and obtain the active
/// in-memory DB key when the GUI is unlocked (even when `require_password_on_launch`
/// cleared the OS keyring).
pub fn start_session_ipc_server(vm: Arc<VaultManager>) {
    let db_dir = vm.db_dir().to_path_buf();
    std::thread::spawn(move || {
        let Ok(name) = ipc_endpoint_name(&db_dir) else {
            crate::logging::log_category_err("session_ipc", "endpoint_name_failed");
            return;
        };
        let listener = match create_listener(name) {
            Ok(l) => l,
            Err(_) => {
                crate::logging::log_category_err("session_ipc", "listener_bind_failed");
                return;
            }
        };

        for conn in listener.incoming() {
            match conn {
                Ok(stream) => {
                    let vm_req = vm.clone();
                    std::thread::spawn(move || handle_client(stream, &vm_req));
                }
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
    });
}

/// Queries the running Desktop GUI (if present) for its current vault session status
/// and in-memory derived key over same-user local IPC.
pub fn query_desktop_vault_session(db_dir: &Path) -> IpcSessionStatus {
    let Ok(name) = ipc_endpoint_name(db_dir) else {
        return IpcSessionStatus::GuiNotRunning;
    };
    let Ok(mut stream) = LocalSocketStream::connect(name) else {
        return IpcSessionStatus::GuiNotRunning;
    };

    let _ = stream.set_recv_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_send_timeout(Some(Duration::from_millis(500)));

    if stream.write_all(b"GET_KEY\n").is_err() || stream.flush().is_err() {
        return IpcSessionStatus::GuiNotRunning;
    }

    let mut line = Zeroizing::new(String::new());
    let mut reader = BufReader::new(stream);
    if reader.read_line(&mut line).is_err() {
        return IpcSessionStatus::GuiNotRunning;
    }

    let trimmed = line.trim();
    if let Some(key) = trimmed.strip_prefix("KEY ") {
        if !key.is_empty() {
            return IpcSessionStatus::Unlocked(Zeroizing::new(key.to_string()));
        }
    } else if trimmed == "BUSY" {
        return IpcSessionStatus::Busy;
    } else if trimmed == "LOCKED" {
        return IpcSessionStatus::Locked;
    }

    IpcSessionStatus::GuiNotRunning
}

#[cfg(test)]
pub fn start_session_ipc_server_for_test(vm: Arc<VaultManager>) -> std::io::Result<()> {
    let db_dir = vm.db_dir().to_path_buf();
    let name = ipc_endpoint_name(&db_dir)?;
    let listener = create_listener(name)?;
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            if let Ok(stream) = conn {
                let vm_req = vm.clone();
                std::thread::spawn(move || handle_client(stream, &vm_req));
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::MockKeyStore;
    use crate::vault_meta::VaultConfig;

    #[test]
    fn test_session_ipc_unlocked_locked_busy_lifecycle() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lm_session_ipc_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("lifemirror-desktop.db");
        let store = Arc::new(MockKeyStore::new());
        let cfg = VaultConfig {
            require_password_on_launch: true,
            remember_in_keyring: false,
            idle_lock_minutes: 0,
            lock_on_sleep: false,
        };
        cfg.save_atomic(&VaultConfig::config_path(&temp_dir)).unwrap();

        let vm = Arc::new(VaultManager::new(db_path.clone(), store));
        vm.init_new_vault("ipc-test-pass-1", &cfg).unwrap();

        // Before server starts: GuiNotRunning
        assert!(matches!(
            query_desktop_vault_session(&temp_dir),
            IpcSessionStatus::GuiNotRunning
        ));

        start_session_ipc_server_for_test(vm.clone()).unwrap();
        std::thread::sleep(Duration::from_millis(30));

        // 1. Unlocked -> IPC provides non-empty session key
        match query_desktop_vault_session(&temp_dir) {
            IpcSessionStatus::Unlocked(k) => assert_eq!(k.len(), 64),
            other => panic!("Expected Unlocked over IPC, got {other:?}"),
        }

        // 2. Locked -> IPC reports Locked and withholds key
        vm.lock().unwrap();
        assert!(matches!(
            query_desktop_vault_session(&temp_dir),
            IpcSessionStatus::Locked
        ));

        // 3. Re-unlocked -> IPC provides session key again
        vm.unlock_with_passphrase("ipc-test-pass-1").unwrap();
        assert!(matches!(
            query_desktop_vault_session(&temp_dir),
            IpcSessionStatus::Unlocked(_)
        ));

        drop(vm);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}

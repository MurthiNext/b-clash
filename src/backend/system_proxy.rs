use std::{
    fs::{self, File},
    io::{self, BufReader, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::config::SystemProxyTarget;
use crate::i18n;

#[cfg(windows)]
const DEFAULT_BYPASS: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SystemProxySnapshot {
    flags: u32,
    server: Option<String>,
    bypass: Option<String>,
    auto_config_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct BackupRecord {
    original: SystemProxySnapshot,
    applied_server: String,
}

pub(crate) struct SystemProxyManager {
    backup_path: PathBuf,
    backup: Option<BackupRecord>,
    active: bool,
}

impl SystemProxyManager {
    pub fn new(backup_path: PathBuf) -> Self {
        Self {
            backup_path,
            backup: None,
            active: false,
        }
    }

    pub fn recover(&mut self, desired: bool) {
        let Some(record) = read_backup(&self.backup_path) else {
            return;
        };
        let still_ours = platform::query()
            .ok()
            .is_some_and(|current| platform::matches_applied(&current, &record.applied_server));
        if !still_ours {
            remove_backup(&self.backup_path);
            return;
        }
        if desired {
            self.backup = Some(record);
            return;
        }
        if platform::apply(&record.original).is_ok() {
            remove_backup(&self.backup_path);
        } else {
            self.backup = Some(record);
        }
    }

    pub fn enable(&mut self, target: &SystemProxyTarget) -> Result<String, String> {
        if !platform::SUPPORTED {
            return Err(i18n::get("bclash.core.system_proxy_windows_only").to_owned());
        }
        let created_backup = self.backup.is_none();
        let original = match &self.backup {
            Some(existing) => existing.original.clone(),
            None => platform::query().map_err(|error| {
                i18n::format("bclash.core.system_proxy_read_failed", &[&error.kind()])
            })?,
        };
        let record = BackupRecord {
            original,
            applied_server: target.server.clone(),
        };
        write_backup(&self.backup_path, &record).map_err(|error| {
            i18n::format("bclash.core.system_proxy_backup_failed", &[&error.kind()])
        })?;
        let desired = platform::managed_snapshot(&target.server);
        if let Err(error) = platform::apply(&desired) {
            if created_backup {
                remove_backup(&self.backup_path);
            }
            return Err(i18n::format(
                "bclash.core.system_proxy_apply_failed",
                &[&error.kind()],
            ));
        }
        self.backup = Some(record);
        self.active = true;
        Ok(target.server.clone())
    }

    pub fn disable(&mut self) -> Result<(), String> {
        let Some(record) = self.backup.take() else {
            self.active = false;
            remove_backup(&self.backup_path);
            return Ok(());
        };
        if let Err(error) = platform::apply(&record.original) {
            self.backup = Some(record);
            return Err(i18n::format(
                "bclash.core.system_proxy_restore_failed",
                &[&error.kind()],
            ));
        }
        self.active = false;
        remove_backup(&self.backup_path);
        Ok(())
    }

    pub fn has_pending_restore(&self) -> bool {
        self.active || self.backup.is_some()
    }
}

impl Drop for SystemProxyManager {
    fn drop(&mut self) {
        if self.backup.is_some() {
            let _ = self.disable();
        }
    }
}

fn read_backup(path: &Path) -> Option<BackupRecord> {
    let file = File::open(path).ok()?;
    serde_json::from_reader(BufReader::new(file)).ok()
}

fn write_backup(path: &Path, record: &BackupRecord) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("Invalid system proxy backup path"))?;
    let mut staged = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer_pretty(staged.as_file_mut(), record)?;
    writeln!(staged)?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn remove_backup(path: &Path) {
    let _ = fs::remove_file(path);
}

#[cfg(windows)]
mod platform {
    use std::{
        ffi::OsString,
        io,
        mem::{size_of, zeroed},
        os::windows::ffi::{OsStrExt, OsStringExt},
        ptr, slice,
    };

    use windows_sys::{
        Win32::{
            Foundation::GlobalFree,
            Networking::WinInet::{
                INTERNET_OPTION_PER_CONNECTION_OPTION, INTERNET_OPTION_PROXY_SETTINGS_CHANGED,
                INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
                INTERNET_PER_CONN_AUTOCONFIG_URL, INTERNET_PER_CONN_FLAGS,
                INTERNET_PER_CONN_FLAGS_UI, INTERNET_PER_CONN_OPTION_LISTW,
                INTERNET_PER_CONN_OPTIONW, INTERNET_PER_CONN_OPTIONW_0,
                INTERNET_PER_CONN_PROXY_BYPASS, INTERNET_PER_CONN_PROXY_SERVER,
                InternetQueryOptionW, InternetSetOptionW, PROXY_TYPE_DIRECT, PROXY_TYPE_PROXY,
            },
            System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyValueW},
        },
        w,
    };

    use super::{DEFAULT_BYPASS, SystemProxySnapshot};

    pub const SUPPORTED: bool = true;

    pub fn managed_snapshot(server: &str) -> SystemProxySnapshot {
        SystemProxySnapshot {
            flags: PROXY_TYPE_DIRECT | PROXY_TYPE_PROXY,
            server: Some(server.to_owned()),
            bypass: Some(DEFAULT_BYPASS.to_owned()),
            auto_config_url: None,
        }
    }

    pub fn matches_applied(current: &SystemProxySnapshot, applied_server: &str) -> bool {
        (current.flags & PROXY_TYPE_PROXY) != 0 && current.server.as_deref() == Some(applied_server)
    }

    pub fn query() -> io::Result<SystemProxySnapshot> {
        query_with_flags(INTERNET_PER_CONN_FLAGS_UI)
            .or_else(|_| query_with_flags(INTERNET_PER_CONN_FLAGS))
    }

    fn query_with_flags(flags_option: u32) -> io::Result<SystemProxySnapshot> {
        let mut options = [
            INTERNET_PER_CONN_OPTIONW {
                dwOption: flags_option,
                Value: unsafe { zeroed() },
            },
            INTERNET_PER_CONN_OPTIONW {
                dwOption: INTERNET_PER_CONN_PROXY_SERVER,
                Value: unsafe { zeroed() },
            },
            INTERNET_PER_CONN_OPTIONW {
                dwOption: INTERNET_PER_CONN_PROXY_BYPASS,
                Value: unsafe { zeroed() },
            },
            INTERNET_PER_CONN_OPTIONW {
                dwOption: INTERNET_PER_CONN_AUTOCONFIG_URL,
                Value: unsafe { zeroed() },
            },
        ];
        let mut list = INTERNET_PER_CONN_OPTION_LISTW {
            dwSize: size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32,
            pszConnection: ptr::null_mut(),
            dwOptionCount: options.len() as u32,
            dwOptionError: 0,
            pOptions: options.as_mut_ptr(),
        };
        let mut size = size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32;
        let ok = unsafe {
            InternetQueryOptionW(
                ptr::null_mut(),
                INTERNET_OPTION_PER_CONNECTION_OPTION,
                ptr::from_mut(&mut list).cast(),
                &mut size,
            )
        };
        if ok == 0 {
            let error = io::Error::last_os_error();
            for option in &options[1..] {
                let value = unsafe { option.Value.pszValue };
                if !value.is_null() {
                    unsafe { GlobalFree(value.cast()) };
                }
            }
            return Err(error);
        }
        Ok(SystemProxySnapshot {
            flags: unsafe { options[0].Value.dwValue },
            server: take_wide(unsafe { options[1].Value.pszValue }),
            bypass: take_wide(unsafe { options[2].Value.pszValue }),
            auto_config_url: take_wide(unsafe { options[3].Value.pszValue }),
        })
    }

    pub fn apply(snapshot: &SystemProxySnapshot) -> io::Result<()> {
        let mut server = encode_wide(snapshot.server.as_deref().unwrap_or(""));
        let mut bypass = encode_wide(snapshot.bypass.as_deref().unwrap_or(""));
        let mut auto_config_url = encode_wide(snapshot.auto_config_url.as_deref().unwrap_or(""));
        let flags = if snapshot.flags == 0 {
            PROXY_TYPE_DIRECT
        } else {
            snapshot.flags
        };
        let mut options = [
            INTERNET_PER_CONN_OPTIONW {
                dwOption: INTERNET_PER_CONN_FLAGS,
                Value: INTERNET_PER_CONN_OPTIONW_0 { dwValue: flags },
            },
            INTERNET_PER_CONN_OPTIONW {
                dwOption: INTERNET_PER_CONN_PROXY_SERVER,
                Value: INTERNET_PER_CONN_OPTIONW_0 {
                    pszValue: server.as_mut_ptr(),
                },
            },
            INTERNET_PER_CONN_OPTIONW {
                dwOption: INTERNET_PER_CONN_PROXY_BYPASS,
                Value: INTERNET_PER_CONN_OPTIONW_0 {
                    pszValue: bypass.as_mut_ptr(),
                },
            },
            INTERNET_PER_CONN_OPTIONW {
                dwOption: INTERNET_PER_CONN_AUTOCONFIG_URL,
                Value: INTERNET_PER_CONN_OPTIONW_0 {
                    pszValue: auto_config_url.as_mut_ptr(),
                },
            },
        ];
        let mut list = INTERNET_PER_CONN_OPTION_LISTW {
            dwSize: size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32,
            pszConnection: ptr::null_mut(),
            dwOptionCount: options.len() as u32,
            dwOptionError: 0,
            pOptions: options.as_mut_ptr(),
        };
        let ok = unsafe {
            InternetSetOptionW(
                ptr::null_mut(),
                INTERNET_OPTION_PER_CONNECTION_OPTION,
                ptr::from_mut(&mut list).cast(),
                size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let settings_path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
        if snapshot.server.is_none() {
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, settings_path, w!("ProxyServer")) };
        }
        if snapshot.bypass.is_none() {
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, settings_path, w!("ProxyOverride")) };
        }
        if snapshot.auto_config_url.is_none() {
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, settings_path, w!("AutoConfigURL")) };
        }
        unsafe {
            InternetSetOptionW(
                ptr::null_mut(),
                INTERNET_OPTION_SETTINGS_CHANGED,
                ptr::null(),
                0,
            );
            InternetSetOptionW(
                ptr::null_mut(),
                INTERNET_OPTION_PROXY_SETTINGS_CHANGED,
                ptr::null(),
                0,
            );
            InternetSetOptionW(ptr::null_mut(), INTERNET_OPTION_REFRESH, ptr::null(), 0);
        }
        Ok(())
    }

    fn encode_wide(value: &str) -> Vec<u16> {
        OsString::from(value).encode_wide().chain([0]).collect()
    }

    fn take_wide(pointer: *mut u16) -> Option<String> {
        if pointer.is_null() {
            return None;
        }
        let length = (0..)
            .take_while(|&index| unsafe { *pointer.add(index) } != 0)
            .count();
        let text = OsString::from_wide(unsafe { slice::from_raw_parts(pointer, length) })
            .to_string_lossy()
            .into_owned();
        unsafe { GlobalFree(pointer.cast()) };
        (!text.is_empty()).then_some(text)
    }
}

#[cfg(not(windows))]
mod platform {
    use std::io;

    use super::SystemProxySnapshot;

    pub const SUPPORTED: bool = false;

    pub fn managed_snapshot(_: &str) -> SystemProxySnapshot {
        SystemProxySnapshot {
            flags: 0,
            server: None,
            bypass: None,
            auto_config_url: None,
        }
    }

    pub fn matches_applied(_: &SystemProxySnapshot, _: &str) -> bool {
        false
    }

    pub fn query() -> io::Result<SystemProxySnapshot> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn apply(_: &SystemProxySnapshot) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("system-proxy.json");
        let record = BackupRecord {
            original: SystemProxySnapshot {
                flags: 9,
                server: Some("127.0.0.1:1080".to_owned()),
                bypass: Some("localhost;<local>".to_owned()),
                auto_config_url: Some("http://example.com/proxy.pac".to_owned()),
            },
            applied_server: "127.0.0.1:7890".to_owned(),
        };
        write_backup(&path, &record).unwrap();
        assert_eq!(read_backup(&path), Some(record));
        remove_backup(&path);
        assert_eq!(read_backup(&path), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_query_succeeds() {
        let snapshot = platform::query().expect("WinINet proxy query should succeed");
        assert!(snapshot.flags <= 0x0f);
    }
}

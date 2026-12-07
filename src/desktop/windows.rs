mod hit_test;
mod tray;
mod window_process;

use std::{
    ffi::OsString,
    io,
    mem::size_of,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr, slice,
};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::{
    Win32::{
        Foundation::{
            ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, HWND,
            WIN32_ERROR,
        },
        Security::{TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY},
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree,
                CoUninitialize,
            },
            Registry::{
                HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
                RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
            },
            Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
        },
        UI::{
            Shell::{
                FOLDERID_RoamingAppData, IsUserAnAdmin, KF_FLAG_DONT_VERIFY, SEE_MASK_NOASYNC,
                SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
            },
            WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId, SW_SHOWNORMAL},
        },
    },
    w,
};

pub use {
    hit_test::HitTest,
    window_process::{WINDOW_CHILD_ARG, WindowHost, run_tray, run_window_child},
};

use crate::i18n;

fn window_handle(window: &impl HasWindowHandle) -> Option<HWND> {
    let RawWindowHandle::Win32(window) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    Some(window.hwnd.get() as HWND)
}

fn registry_result(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

pub fn autostart_enabled() -> io::Result<bool> {
    let mut len = 0;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            w!("B Clash"),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut len,
        )
    };
    match status {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(false),
        _ => registry_result(status).map(|()| true),
    }
}

pub fn set_autostart(enabled: bool) -> io::Result<()> {
    let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let name = w!("B Clash");
    if !enabled {
        let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, path, name) };
        return match status {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
            _ => registry_result(status),
        };
    }
    let exe = std::env::current_exe()?;
    let command: Vec<u16> = [u16::from(b'"')]
        .into_iter()
        .chain(exe.as_os_str().encode_wide())
        .chain([u16::from(b'"'), 0])
        .collect();
    if command.len() > 260 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            i18n::get("bclash.desktop.autostart_too_long"),
        ));
    }
    let mut key = ptr::null_mut();
    registry_result(unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path,
            0,
            ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            ptr::null(),
            &mut key,
            ptr::null_mut(),
        )
    })?;
    let status = unsafe {
        let status = RegSetValueExW(
            key,
            name,
            0,
            REG_SZ,
            command.as_ptr().cast(),
            (command.len() * size_of::<u16>()) as u32,
        );
        RegCloseKey(key);
        status
    };
    registry_result(status)
}

pub fn is_elevated() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

pub fn request_elevation(directory: &Path) -> io::Result<()> {
    let exe: Vec<u16> = std::env::current_exe()?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let directory: Vec<u16> = directory.as_os_str().encode_wide().chain([0]).collect();
    let mut execute = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: exe.as_ptr(),
        lpDirectory: directory.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    let initialized = unsafe {
        CoInitializeEx(
            ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        ) >= 0
    };
    let failed = unsafe { ShellExecuteExW(&mut execute) } == 0;
    let error = failed.then(io::Error::last_os_error);
    if initialized {
        unsafe { CoUninitialize() };
    }
    match error {
        Some(error) if error.raw_os_error() == Some(ERROR_CANCELLED as i32) => {
            Err(io::ErrorKind::Interrupted.into())
        }
        Some(error) => Err(error),
        None => Ok(()),
    }
}

pub(super) fn elevated_context(default: &Path) -> Option<(PathBuf, bool)> {
    if !is_elevated() {
        return None;
    }
    let working = std::env::current_dir().ok()?;
    let (profile, restarting) = if working.file_name()?.eq_ignore_ascii_case("mihomo") {
        (working.parent()?, true)
    } else {
        (working.as_path(), false)
    };
    if !profile.file_name()?.eq_ignore_ascii_case("b-clash") {
        return None;
    }
    let profile = std::fs::canonicalize(profile).ok()?;
    if std::fs::canonicalize(default).ok().as_ref() == Some(&profile) {
        return Some((default.to_owned(), restarting));
    }
    // 使用其他管理员账户确认 UAC 时，配置仍属于当前桌面的用户。
    let shell = shell_profile()?;
    (std::fs::canonicalize(&shell).ok()? == profile).then_some((shell, restarting))
}

fn shell_profile() -> Option<PathBuf> {
    let shell = unsafe { GetShellWindow() };
    let mut pid = 0;
    if shell.is_null() || unsafe { GetWindowThreadProcessId(shell, &mut pid) } == 0 {
        return None;
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    let mut token = ptr::null_mut();
    if unsafe {
        OpenProcessToken(
            process.as_raw_handle(),
            TOKEN_QUERY | TOKEN_IMPERSONATE | TOKEN_DUPLICATE,
            &mut token,
        )
    } == 0
    {
        return None;
    }
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let mut path = ptr::null_mut();
    let status = unsafe {
        SHGetKnownFolderPath(
            &FOLDERID_RoamingAppData,
            KF_FLAG_DONT_VERIFY as u32,
            token.as_raw_handle(),
            &mut path,
        )
    };
    let directory = if status >= 0 && !path.is_null() {
        let length = (0..)
            .take_while(|&index| unsafe { *path.add(index) } != 0)
            .count();
        Some(
            PathBuf::from(OsString::from_wide(unsafe {
                slice::from_raw_parts(path, length)
            }))
            .join("b-clash"),
        )
    } else {
        None
    };
    unsafe { CoTaskMemFree(path.cast()) };
    directory
}

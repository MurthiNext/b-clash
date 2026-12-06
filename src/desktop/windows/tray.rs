use std::{cell::Cell, io, mem::size_of, ptr};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        UI::{
            Shell::{
                DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE,
                NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
                RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, DestroyMenu,
                GetCursorPos, HICON, ICON_BIG, ICON_SMALL, IDI_APPLICATION, IsIconic, LoadIconW,
                MF_SEPARATOR, MF_STRING, MSGFLT_ALLOW, PostMessageW, RegisterWindowMessageW,
                SW_HIDE, SW_RESTORE, SW_SHOW, SWP_SHOWWINDOW, SendMessageW, SetForegroundWindow,
                ShowWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
                WINDOWPOS, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_GETICON, WM_LBUTTONUP,
                WM_NCDESTROY, WM_NULL, WM_PAINT, WM_RBUTTONUP, WM_WINDOWPOSCHANGING,
            },
        },
    },
    w,
};

use eframe::egui::ViewportCommand;

use crate::i18n;

const TRAY_MESSAGE: u32 = WM_APP + 1;
const SUBCLASS_ID: usize = 1;
const KEY_SELECT: u32 = NIN_SELECT | NINF_KEY;

pub struct Tray {
    state: Box<State>,
}

struct State {
    ctx: eframe::egui::Context,
    icon: NOTIFYICONDATAW,
    taskbar_created: u32,
    wanted: Cell<bool>,
    registered: Cell<bool>,
    hidden: Cell<bool>,
    alive: Cell<bool>,
    quitting: Cell<bool>,
}

impl Tray {
    pub fn new(cc: &eframe::CreationContext<'_>) -> io::Result<Self> {
        let handle = cc.window_handle().map_err(io::Error::other)?;
        let RawWindowHandle::Win32(window) = handle.as_raw() else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        let hwnd = window.hwnd.get() as HWND;
        let mut icon = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: TRAY_MESSAGE,
            hIcon: window_icon(hwnd),
            ..Default::default()
        };
        for (slot, ch) in icon
            .szTip
            .iter_mut()
            .zip(i18n::get("bclash.app.name").encode_utf16())
        {
            *slot = ch;
        }
        icon.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let state = Box::new(State {
            ctx: cc.egui_ctx.clone(),
            icon,
            taskbar_created,
            wanted: Cell::new(false),
            registered: Cell::new(false),
            hidden: Cell::new(false),
            alive: Cell::new(true),
            quitting: Cell::new(false),
        });
        if unsafe {
            SetWindowSubclass(
                hwnd,
                Some(subclass),
                SUBCLASS_ID,
                ptr::from_ref(&*state) as usize,
            )
        } == 0
        {
            return Err(io::Error::other(i18n::get("bclash.tray.register_failed")));
        }
        unsafe {
            ChangeWindowMessageFilterEx(hwnd, TRAY_MESSAGE, MSGFLT_ALLOW, ptr::null_mut());
            if taskbar_created != 0 {
                ChangeWindowMessageFilterEx(hwnd, taskbar_created, MSGFLT_ALLOW, ptr::null_mut());
            }
        }
        Ok(Self { state })
    }

    pub fn set_enabled(&self, enabled: bool) -> io::Result<()> {
        self.state.wanted.set(enabled);
        if enabled {
            self.state.add()
        } else {
            self.state.remove();
            Ok(())
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.state.hidden.get()
    }

    pub fn hide(&self) -> bool {
        if !self.state.registered.get() {
            return false;
        }
        self.state.hidden.set(true);
        unsafe { ShowWindow(self.state.icon.hWnd, SW_HIDE) };
        self.state.sync_visible(false);
        true
    }

    pub fn exit_requested(&self) -> bool {
        self.state.quitting.get()
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.state.remove();
        if self.state.alive.get() {
            unsafe { RemoveWindowSubclass(self.state.icon.hWnd, Some(subclass), SUBCLASS_ID) };
        }
    }
}

impl State {
    fn add(&self) -> io::Result<()> {
        if !self.registered.get() {
            if unsafe { Shell_NotifyIconW(NIM_ADD, &self.icon) } == 0 {
                return Err(io::Error::other(i18n::get("bclash.tray.add_failed")));
            }
            self.registered.set(true);
            unsafe { Shell_NotifyIconW(NIM_SETVERSION, &self.icon) };
        }
        Ok(())
    }

    fn remove(&self) {
        if self.registered.replace(false) {
            unsafe { Shell_NotifyIconW(NIM_DELETE, &self.icon) };
        }
    }

    fn show(&self) {
        self.hidden.set(false);
        let hwnd = self.icon.hWnd;
        unsafe {
            ShowWindow(
                hwnd,
                if IsIconic(hwnd) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            SetForegroundWindow(hwnd);
        }
        // 直接操作窗口句柄后必须同步 winit 的窗口状态，
        // 否则后续 set_maximized 等操作会把窗口重新隐藏。
        self.sync_visible(true);
        self.ctx
            .send_viewport_cmd(ViewportCommand::Minimized(false));
        self.ctx.request_repaint();
    }

    fn sync_visible(&self, visible: bool) {
        self.ctx
            .send_viewport_cmd(ViewportCommand::Visible(visible));
    }

    fn menu(&self) {
        match tray_menu(self.icon.hWnd) {
            1 => self.show(),
            2 => {
                let hwnd = self.icon.hWnd;
                if unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) } == 0 {
                    return;
                }
                self.quitting.set(true);
                // eframe 需要重绘才能处理关闭请求，但 Windows 不会为隐藏窗口安排常规重绘。
                unsafe { PostMessageW(hwnd, WM_PAINT, 0, 0) };
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    context: usize,
) -> LRESULT {
    let state = unsafe { &*(context as *const State) };
    match message {
        TRAY_MESSAGE => {
            if !state.quitting.get() {
                match lparam as u32 & 0xffff {
                    WM_LBUTTONUP | NIN_SELECT | KEY_SELECT => state.show(),
                    WM_CONTEXTMENU | WM_RBUTTONUP => state.menu(),
                    _ => {}
                }
            }
            return 0;
        }
        WM_WINDOWPOSCHANGING if state.hidden.get() && lparam != 0 => {
            let position = unsafe { &mut *(lparam as *mut WINDOWPOS) };
            position.flags &= !SWP_SHOWWINDOW;
        }
        WM_NCDESTROY => {
            state.remove();
            state.alive.set(false);
            unsafe { RemoveWindowSubclass(hwnd, Some(subclass), id) };
        }
        message if message == state.taskbar_created && message != 0 && state.wanted.get() => {
            state.registered.set(false);
            if state.add().is_err() && state.hidden.get() {
                state.show();
            }
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

fn window_icon(hwnd: HWND) -> HICON {
    for kind in [ICON_SMALL, ICON_BIG] {
        let icon = unsafe { SendMessageW(hwnd, WM_GETICON, kind as usize, 0) } as HICON;
        if !icon.is_null() {
            return icon;
        }
    }
    unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) }
}

fn tray_menu(hwnd: HWND) -> i32 {
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return 0;
    }
    let open = wide(i18n::get("bclash.tray.open"));
    let exit = wide(i18n::get("bclash.tray.exit"));
    let mut cursor = POINT::default();
    unsafe {
        AppendMenuW(menu, MF_STRING, 1, open.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(menu, MF_STRING, 2, exit.as_ptr());
        GetCursorPos(&mut cursor);
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            cursor.x,
            cursor.y,
            0,
            hwnd,
            ptr::null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        command
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

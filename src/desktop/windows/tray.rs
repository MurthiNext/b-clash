use std::{cell::Cell, io, mem::size_of, ptr};

use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE,
                NIM_SETFOCUS, NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4,
                NOTIFYICONDATAW, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW,
                DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
                GetWindowThreadProcessId, IDI_APPLICATION, IsIconic, LoadIconW, MF_SEPARATOR,
                MF_STRING, MSG, MSGFLT_ALLOW, PostMessageW, RegisterWindowMessageW, SW_RESTORE,
                SetForegroundWindow, ShowWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
                TrackPopupMenu, TranslateMessage, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_ENDSESSION,
                WM_LBUTTONUP, WM_NULL, WM_PAINT, WM_RBUTTONUP, WS_EX_TOOLWINDOW, WS_POPUP,
            },
        },
    },
    w,
};

use crate::i18n;

const TRAY_MESSAGE: u32 = WM_APP + 1;
const SUBCLASS_ID: usize = 1;
const KEY_SELECT: u32 = NIN_SELECT | NINF_KEY;
const APP_ICON: *const u16 = 1 as _;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Open,
    Exit,
}

pub struct Tray {
    state: Box<State>,
}

struct State {
    icon: NOTIFYICONDATAW,
    window: Cell<Option<(HWND, u32)>>,
    command: Cell<Option<Command>>,
    error: Cell<Option<io::Error>>,
    menu_open: Cell<bool>,
    taskbar_created: u32,
    wanted: Cell<bool>,
    registered: Cell<bool>,
}

impl Tray {
    pub fn new() -> io::Result<Self> {
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        // 隐藏的顶层窗口既能接收 Explorer 广播，也能作为托盘菜单的所有者。
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("B Clash tray"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }

        let custom_icon = unsafe { LoadIconW(instance, APP_ICON) };
        let mut icon = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: TRAY_MESSAGE,
            hIcon: if custom_icon.is_null() {
                unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) }
            } else {
                custom_icon
            },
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
            icon,
            window: Cell::new(None),
            command: Cell::new(None),
            error: Cell::new(None),
            menu_open: Cell::new(false),
            taskbar_created,
            wanted: Cell::new(false),
            registered: Cell::new(false),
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
            unsafe { DestroyWindow(hwnd) };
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

    pub fn is_enabled(&self) -> bool {
        self.state.registered.get()
    }

    pub fn attach(&self, handle: usize, process: u32) {
        self.state.window.set(Some((handle as HWND, process)));
        if self.exit_requested() {
            self.state.exit();
        }
    }

    pub fn detach(&self) {
        self.state.window.set(None);
    }

    pub fn exit_requested(&self) -> bool {
        self.state.command.get() == Some(Command::Exit)
    }

    pub fn take_error(&self) -> Option<io::Error> {
        self.state.error.take()
    }

    pub fn wait_for_open(&self) -> io::Result<bool> {
        loop {
            if let Some(command) = self.state.command.take() {
                return Ok(command == Command::Open);
            }
            if !self.dispatch()? {
                return Ok(false);
            }
        }
    }

    pub fn dispatch(&self) -> io::Result<bool> {
        let mut message = MSG::default();
        match unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) } {
            -1 => Err(io::Error::last_os_error()),
            0 => Ok(false),
            _ => {
                unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                Ok(true)
            }
        }
    }

    pub fn wake_handle(&self) -> usize {
        self.state.icon.hWnd as usize
    }
}

pub(super) fn wake(handle: usize) {
    unsafe { PostMessageW(handle as HWND, WM_NULL, 0, 0) };
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.state.remove();
        let hwnd = self.state.icon.hWnd;
        unsafe {
            RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID);
            DestroyWindow(hwnd);
        }
    }
}

impl State {
    fn window(&self) -> HWND {
        let Some((window, process)) = self.window.get() else {
            return ptr::null_mut();
        };
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(window, &mut owner) };
        if owner == process {
            window
        } else {
            ptr::null_mut()
        }
    }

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

    fn open(&self) {
        if self.command.get() == Some(Command::Exit) {
            return;
        }
        let window = self.window();
        if window.is_null() {
            self.command.set(Some(Command::Open));
            unsafe { PostMessageW(self.icon.hWnd, WM_NULL, 0, 0) };
        } else {
            unsafe {
                if IsIconic(window) != 0 {
                    ShowWindow(window, SW_RESTORE);
                }
                SetForegroundWindow(window);
            }
        }
    }

    fn exit(&self) {
        self.command.set(Some(Command::Exit));
        let window = self.window();
        if window.is_null() {
            unsafe { PostMessageW(self.icon.hWnd, WM_NULL, 0, 0) };
        } else {
            unsafe {
                PostMessageW(window, WM_CLOSE, 0, 0);
                PostMessageW(window, WM_PAINT, 0, 0);
            }
        }
    }

    fn menu(&self) {
        if self.menu_open.replace(true) {
            return;
        }
        let command = tray_menu(self.icon.hWnd);
        self.menu_open.set(false);
        match command {
            1 => self.open(),
            2 => self.exit(),
            _ => unsafe {
                Shell_NotifyIconW(NIM_SETFOCUS, &self.icon);
            },
        }
    }

    fn restore(&self) {
        self.registered.set(false);
        if self.wanted.get()
            && let Err(error) = self.add()
        {
            self.error.set(Some(error));
            if self.window().is_null() {
                self.open();
            }
        }
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    context: usize,
) -> LRESULT {
    let state = unsafe { &*(context as *const State) };
    match message {
        TRAY_MESSAGE => {
            if state.registered.get() && state.command.get() != Some(Command::Exit) {
                match lparam as u32 & 0xffff {
                    WM_LBUTTONUP | NIN_SELECT | KEY_SELECT => state.open(),
                    WM_CONTEXTMENU | WM_RBUTTONUP => state.menu(),
                    _ => {}
                }
            }
            return 0;
        }
        WM_CLOSE => {
            state.exit();
            return 0;
        }
        WM_ENDSESSION if wparam != 0 => state.exit(),
        message if message != 0 && message == state.taskbar_created => state.restore(),
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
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

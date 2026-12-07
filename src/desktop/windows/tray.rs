use std::{
    cell::{Cell, RefCell},
    io,
    mem::size_of,
    ptr,
};

use eframe::egui::{self, Rect, ViewportCommand};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::ScreenToClient,
        UI::{
            Shell::{
                DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE,
                NIM_SETFOCUS, NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4,
                NOTIFYICONDATAW, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW,
                DestroyMenu, DestroyWindow, GetClientRect, GetCursorPos, HICON, HTBOTTOM,
                HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP,
                HTTOPLEFT, HTTOPRIGHT, ICON_BIG, ICON_SMALL, IDI_APPLICATION, IsIconic, IsZoomed,
                LoadIconW, MF_SEPARATOR, MF_STRING, MSGFLT_ALLOW, PostMessageW,
                RegisterWindowMessageW, SW_HIDE, SW_RESTORE, SW_SHOW, SWP_SHOWWINDOW, SendMessageW,
                SetForegroundWindow, ShowWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
                TrackPopupMenu, WINDOWPOS, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_GETICON,
                WM_LBUTTONUP, WM_NCDESTROY, WM_NCHITTEST, WM_NULL, WM_PAINT, WM_RBUTTONUP,
                WM_WINDOWPOSCHANGING, WS_EX_TOOLWINDOW, WS_POPUP,
            },
        },
    },
    w,
};

use crate::{desktop::WINDOW_RESIZE_GRIP, i18n};

const TRAY_MESSAGE: u32 = WM_APP + 1;
const SUBCLASS_ID: usize = 1;
const KEY_SELECT: u32 = NIN_SELECT | NINF_KEY;

pub struct Tray {
    state: Box<State>,
}

struct FrameRegions {
    caption: [Rect; 2],
    overlays: Vec<Rect>,
    pixels_per_point: f32,
}

struct State {
    ctx: egui::Context,
    icon: NOTIFYICONDATAW,
    menu_window: Cell<HWND>,
    menu_open: Cell<bool>,
    drag_regions: RefCell<Option<FrameRegions>>,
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
            menu_window: Cell::new(ptr::null_mut()),
            menu_open: Cell::new(false),
            drag_regions: RefCell::new(None),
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

    pub fn set_drag_regions(&self, caption: Option<[Rect; 2]>) {
        let ctx = &self.state.ctx;
        self.state.drag_regions.replace(caption.map(|caption| {
            // 菜单打开时，先让客户端收到点击以便关闭菜单。
            let caption = if egui::Popup::is_any_open(ctx) {
                [Rect::NOTHING; 2]
            } else {
                caption
            };
            let layers = ctx.memory(|memory| memory.areas().visible_layer_ids());
            let overlays = layers
                .into_iter()
                .filter(|layer| layer.order > egui::Order::Background)
                .filter_map(|layer| {
                    let area = egui::AreaState::load(ctx, layer.id)?;
                    let rect = area.rect();
                    (area.interactable && caption.iter().any(|region| region.intersects(rect)))
                        .then_some(rect)
                })
                .collect();
            FrameRegions {
                caption,
                overlays,
                pixels_per_point: ctx.pixels_per_point(),
            }
        }));
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.state.remove();
        if self.state.alive.get() {
            unsafe { RemoveWindowSubclass(self.state.icon.hWnd, Some(subclass), SUBCLASS_ID) };
        }
        let menu_window = self.state.menu_window.get();
        if !menu_window.is_null() {
            unsafe { DestroyWindow(menu_window) };
        }
    }
}

impl State {
    fn add(&self) -> io::Result<()> {
        if !self.registered.get() {
            if self.menu_window.get().is_null() {
                // 托盘菜单需要前台窗口；使用独立的隐藏窗口，避免激活主窗口。
                let hwnd = unsafe {
                    CreateWindowExW(
                        WS_EX_TOOLWINDOW,
                        w!("STATIC"),
                        ptr::null(),
                        WS_POPUP,
                        0,
                        0,
                        0,
                        0,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null(),
                    )
                };
                if hwnd.is_null() {
                    return Err(io::Error::last_os_error());
                }
                self.menu_window.set(hwnd);
            }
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
        let owner = self.menu_window.get();
        if owner.is_null() || self.menu_open.replace(true) {
            return;
        }
        let command = tray_menu(owner);
        self.menu_open.set(false);
        match command {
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
            _ => {
                unsafe { Shell_NotifyIconW(NIM_SETFOCUS, &self.icon) };
            }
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
        WM_NCHITTEST => {
            let hit = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
            if hit == HTCLIENT as LRESULT
                && let Some(regions) = state.drag_regions.borrow().as_ref()
            {
                // 让系统直接处理标题栏和边缘，避开 winit 0.30 的拖动状态问题。
                return frame_hit_test(hwnd, lparam, regions) as LRESULT;
            }
            return hit;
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

fn frame_hit_test(hwnd: HWND, lparam: LPARAM, regions: &FrameRegions) -> u32 {
    let mut point = POINT {
        x: lparam as i16 as i32,
        y: (lparam >> 16) as i16 as i32,
    };
    if unsafe { ScreenToClient(hwnd, &mut point) } == 0 {
        return HTCLIENT;
    }
    let pos = egui::pos2(point.x as f32, point.y as f32) / regions.pixels_per_point;
    let mut client = RECT::default();
    if unsafe { IsZoomed(hwnd) == 0 && GetClientRect(hwnd, &mut client) != 0 } {
        let right = client.right as f32 / regions.pixels_per_point;
        let bottom = client.bottom as f32 / regions.pixels_per_point;
        let edge = match (
            pos.x < WINDOW_RESIZE_GRIP,
            pos.x >= right - WINDOW_RESIZE_GRIP,
            pos.y < WINDOW_RESIZE_GRIP,
            pos.y >= bottom - WINDOW_RESIZE_GRIP,
        ) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, _, _, _) => HTLEFT,
            (_, true, _, _) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            _ => HTCLIENT,
        };
        if edge != HTCLIENT {
            return edge;
        }
    }
    if regions.caption.iter().any(|region| region.contains(pos))
        && !regions.overlays.iter().any(|overlay| overlay.contains(pos))
    {
        HTCAPTION
    } else {
        HTCLIENT
    }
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

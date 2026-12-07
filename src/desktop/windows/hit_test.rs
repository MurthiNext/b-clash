use std::{
    cell::{Cell, RefCell},
    ptr,
};

use eframe::egui::{self, Rect};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetClientRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT,
            HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed, WM_NCDESTROY, WM_NCHITTEST,
        },
    },
};

use crate::desktop::WINDOW_RESIZE_GRIP;

const SUBCLASS_ID: usize = 1;

pub struct HitTest {
    hwnd: HWND,
    state: Box<State>,
}

struct State {
    alive: Cell<bool>,
    regions: RefCell<Option<FrameRegions>>,
}

struct FrameRegions {
    caption: [Rect; 2],
    overlays: Vec<Rect>,
    pixels_per_point: f32,
}

impl HitTest {
    pub fn new(window: &eframe::CreationContext<'_>) -> Option<Self> {
        let hwnd = super::window_handle(window)?;
        let state = Box::new(State {
            alive: Cell::new(true),
            regions: RefCell::new(None),
        });
        let attached = unsafe {
            SetWindowSubclass(
                hwnd,
                Some(subclass),
                SUBCLASS_ID,
                ptr::from_ref(&*state) as usize,
            )
        };
        (attached != 0).then(|| Self { hwnd, state })
    }

    pub fn set_drag_regions(&self, ctx: &egui::Context, caption: Option<[Rect; 2]>) {
        self.state.regions.replace(caption.map(|caption| {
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

impl Drop for HitTest {
    fn drop(&mut self) {
        if self.state.alive.get() {
            unsafe { RemoveWindowSubclass(self.hwnd, Some(subclass), SUBCLASS_ID) };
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
        WM_NCHITTEST => {
            let hit = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
            if hit == HTCLIENT as LRESULT
                && let Some(regions) = state.regions.borrow().as_ref()
            {
                return frame_hit_test(hwnd, lparam, regions) as LRESULT;
            }
            return hit;
        }
        WM_NCDESTROY => {
            state.alive.set(false);
            unsafe { RemoveWindowSubclass(hwnd, Some(subclass), id) };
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
    let scale = regions.pixels_per_point;
    let pos = egui::pos2(point.x as f32 / scale, point.y as f32 / scale);
    let mut client = RECT::default();
    if unsafe { IsZoomed(hwnd) == 0 && GetClientRect(hwnd, &mut client) != 0 } {
        let right = client.right as f32 / scale;
        let bottom = client.bottom as f32 / scale;
        let grip = WINDOW_RESIZE_GRIP;
        let horizontal = if pos.x < grip {
            -1
        } else if pos.x >= right - grip {
            1
        } else {
            0
        };
        let vertical = if pos.y < grip {
            -1
        } else if pos.y >= bottom - grip {
            1
        } else {
            0
        };
        let edge = match (horizontal, vertical) {
            (-1, -1) => HTTOPLEFT,
            (1, -1) => HTTOPRIGHT,
            (-1, 1) => HTBOTTOMLEFT,
            (1, 1) => HTBOTTOMRIGHT,
            (-1, _) => HTLEFT,
            (1, _) => HTRIGHT,
            (_, -1) => HTTOP,
            (_, 1) => HTBOTTOM,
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

mod options;
mod pages;
mod theme;

use std::io;

use eframe::egui::{
    self, Align, ColorImage, CursorIcon, Frame, IconData, Layout, Margin, ResizeDirection,
    RichText, Sense, Stroke, TextureHandle, TextureOptions, Vec2, ViewportCommand,
};

use crate::{
    core::{Managed, Paths},
    model::{CoreStatus, Dashboard},
    settings::Preferences,
};

use options::Options;
use pages::Pages;
use theme::{Icon, Palette};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Proxies,
    Rules,
    Logs,
    Traffic,
    Options,
}

impl Page {
    const NAVIGATION: [Self; 4] = [Self::Proxies, Self::Rules, Self::Logs, Self::Traffic];

    fn title(self) -> &'static str {
        match self {
            Self::Proxies => "代理",
            Self::Rules => "规则",
            Self::Logs => "日志",
            Self::Traffic => "流量",
            Self::Options => "选项",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Proxies => "查看策略组和当前出站，切换代理节点。",
            Self::Rules => "按匹配顺序查看 mihomo 规则。",
            Self::Logs => "查看 mihomo 实时输出的日志。",
            Self::Traffic => "查看实时速率、活跃连接和出站链路。",
            Self::Options => "外观、窗口和独立的 mihomo 实例。",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Proxies => Icon::Proxy,
            Self::Rules => Icon::Rules,
            Self::Logs => Icon::Logs,
            Self::Traffic => Icon::Traffic,
            Self::Options => Icon::Options,
        }
    }
}

pub struct App {
    managed: Managed,
    logo: TextureHandle,
    page: Page,
    pages: Pages,
    options: Options,
    preferences: Preferences,
    palette: Palette,
    window_minimum: Option<(f32, Vec2)>,
    owns_instance: bool,
    revision: u64,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        paths: Paths,
        icon: IconData,
        preferences: Preferences,
    ) -> io::Result<Self> {
        let saved = preferences.values;
        let palette = Palette::new(saved.theme, saved.accent);
        theme::init(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, saved.theme, palette);
        cc.egui_ctx.set_zoom_factor(saved.scale());
        #[cfg(windows)]
        set_window_corners(cc, saved.system_frame);
        let logo = cc.egui_ctx.load_texture(
            "B Clash",
            ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            ),
            TextureOptions::LINEAR,
        );
        Ok(Self {
            managed: Managed::new(cc.egui_ctx.clone(), paths)?,
            logo,
            page: Page::default(),
            pages: Pages::default(),
            options: Options::default(),
            preferences,
            palette,
            window_minimum: None,
            owns_instance: false,
            revision: 0,
        })
    }

    fn sidebar(&mut self, ctx: &egui::Context, palette: Palette, data: &Dashboard) {
        egui::SidePanel::left("sidebar")
            .exact_width(172.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(palette.sidebar)
                    .inner_margin(Margin::symmetric(10, 12)),
            )
            .show(ctx, |ui| {
                ui.set_min_width(152.0);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new("控制台").size(11.0).color(palette.muted));
                });
                ui.add_space(5.0);
                for page in Page::NAVIGATION {
                    if theme::nav_button(ui, page.icon(), page.title(), self.page == page, palette)
                        .clicked()
                    {
                        self.page = page;
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    if theme::nav_button(
                        ui,
                        Icon::Options,
                        "选项",
                        self.page == Page::Options,
                        palette,
                    )
                    .clicked()
                    {
                        self.page = Page::Options;
                    }
                    ui.add_space(5.0);
                    ui.separator();
                    ui.add_space(5.0);
                    options::status(ui, palette, data);
                });
                ui.painter().vline(
                    ui.max_rect().right() + 10.0,
                    ui.clip_rect().y_range(),
                    Stroke::new(1.0_f32, palette.line),
                );
            });
    }

    fn page(&mut self, ui: &mut egui::Ui, palette: Palette, data: &mut Dashboard) {
        ui.heading(self.page.title());
        ui.label(
            RichText::new(self.page.description())
                .size(13.0)
                .color(palette.muted),
        );
        ui.add_space(14.0);
        if self.page == Page::Options {
            self.options
                .show(ui, palette, data, &self.managed, &mut self.preferences);
            return;
        }

        if !matches!(data.core, CoreStatus::Running) {
            if options::welcome(ui, palette, data) {
                self.page = Page::Options;
            }
            return;
        }

        match self.page {
            Page::Proxies => self.pages.proxies(ui, palette, data, &self.managed.select),
            Page::Rules => self.pages.rules(ui, palette, &data.rules),
            Page::Logs => self.pages.logs(ui, palette, data),
            Page::Traffic => self.pages.traffic(ui, palette, data),
            Page::Options => {}
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let previous = self.preferences.values;
        let palette = self.palette;
        let viewport = ctx.input(|input| input.viewport().clone());
        let maximized = viewport.maximized.unwrap_or(false);
        let minimized = viewport.minimized.unwrap_or(false);
        let size = ctx.input(|input| input.viewport_rect().size());
        let zoom = ctx.zoom_factor();
        if !minimized {
            let desired = Vec2::new(800.0, 540.0);
            let minimum = viewport
                .monitor_size
                .map_or(desired.min(size), |monitor| desired.min(monitor * 0.92));
            if self.window_minimum != Some((zoom, minimum)) {
                self.window_minimum = Some((zoom, minimum));
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(minimum));
                if !maximized && size != size.max(minimum) {
                    ctx.send_viewport_cmd(ViewportCommand::InnerSize(size.max(minimum)));
                }
                ctx.request_repaint();
            }
        }
        if !previous.system_frame {
            window_resize(ctx, maximized);
            title_bar(ctx, palette, maximized, &self.logo);
        }
        let dashboard = self.managed.dashboard.clone();
        {
            let mut data = dashboard.lock().expect("Dashboard lock poisoned");
            self.owns_instance = data.owns_instance;
            if self.revision != data.revision {
                self.revision = data.revision;
                self.pages.reset_session();
            }
            self.sidebar(ctx, palette, &data);
            egui::CentralPanel::default()
                .frame(
                    Frame::new()
                        .fill(palette.shell)
                        .inner_margin(Margin::symmetric(26, 18)),
                )
                .show(ctx, |ui| {
                    palette.paint_content(ui, ui.max_rect().expand2(Vec2::new(26.0, 18.0)));
                    self.page(ui, palette, &mut data);
                });
        }
        let values = &mut self.preferences.values;
        if !values.remember_window {
            values.window_size = None;
            values.window_maximized = false;
        } else if !minimized {
            values.window_maximized = maximized;
            let logical = size * zoom;
            if !maximized && logical.is_finite() && logical.x >= 240.0 && logical.y >= 240.0 {
                values.window_size = Some([logical.x.round() as u32, logical.y.round() as u32]);
            }
        }
        if values.theme != previous.theme || values.accent != previous.accent {
            self.palette = Palette::new(values.theme, values.accent);
            theme::apply(ctx, values.theme, self.palette);
            ctx.request_repaint();
        }
        if values.zoom != previous.zoom {
            ctx.set_zoom_factor(values.scale());
        }
        if values.system_frame != previous.system_frame {
            ctx.send_viewport_cmd(ViewportCommand::Decorations(values.system_frame));
            #[cfg(windows)]
            set_window_corners(_frame, values.system_frame);
            ctx.request_repaint();
        }
        if viewport.close_requested() {
            self.preferences.flush(self.owns_instance);
        } else if let Some(after) = self.preferences.schedule_save(previous, self.owns_instance) {
            ctx.request_repaint_after(after);
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.preferences.flush(self.owns_instance);
    }
}

fn title_bar(ctx: &egui::Context, palette: Palette, maximized: bool, logo: &TextureHandle) {
    egui::TopBottomPanel::top("title")
        .exact_height(44.0)
        .frame(
            Frame::new()
                .fill(palette.toolbar)
                .inner_margin(Margin::symmetric(13, 7)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.image((logo.id(), Vec2::splat(25.0)));
                ui.label(RichText::new("B Clash").size(15.0).strong());
                let controls_width = 3.0 * (30.0 + ui.spacing().item_spacing.x);
                let (region, _) = ui.allocate_exact_size(
                    Vec2::new((ui.available_width() - controls_width).max(0.0), 30.0),
                    Sense::hover(),
                );
                let drag = ui.interact(
                    region.with_min_x(ui.max_rect().left()),
                    ui.id().with("drag"),
                    Sense::click_and_drag(),
                );
                if drag.double_clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                } else if drag.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if theme::icon_button(ui, Icon::Minimize, "最小化", palette).clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
                let (icon, title) = if maximized {
                    (Icon::Restore, "还原")
                } else {
                    (Icon::Maximize, "最大化")
                };
                if theme::icon_button(ui, icon, title, palette).clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                }
                if theme::icon_button(ui, Icon::Close, "关闭", palette).clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            });
            ui.painter().hline(
                ui.clip_rect().x_range(),
                ui.max_rect().bottom() + 7.0,
                Stroke::new(1.0_f32, palette.line),
            );
        });
}

#[cfg(windows)]
fn set_window_corners(window: &impl raw_window_handle::HasWindowHandle, system_frame: bool) {
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DWMWCP_ROUND, DwmSetWindowAttribute,
    };

    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(window) = handle.as_raw()
    {
        let preference = if system_frame {
            DWMWCP_DEFAULT
        } else {
            DWMWCP_ROUND
        };
        unsafe {
            DwmSetWindowAttribute(
                window.hwnd.get() as _,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                std::ptr::from_ref(&preference).cast(),
                std::mem::size_of_val(&preference) as u32,
            );
        }
    }
}

fn window_resize(ctx: &egui::Context, maximized: bool) {
    if maximized {
        return;
    }
    let Some(pointer) = ctx.input(|input| input.pointer.hover_pos()) else {
        return;
    };
    let rect = ctx.viewport_rect();
    let grip = 5.0;
    let horizontal = if pointer.x < rect.left() + grip {
        -1
    } else if pointer.x > rect.right() - grip {
        1
    } else {
        0
    };
    let vertical = if pointer.y < rect.top() + grip {
        -1
    } else if pointer.y > rect.bottom() - grip {
        1
    } else {
        0
    };
    let (direction, cursor) = match (horizontal, vertical) {
        (-1, -1) => (ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
        (1, -1) => (ResizeDirection::NorthEast, CursorIcon::ResizeNeSw),
        (-1, 1) => (ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
        (1, 1) => (ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
        (-1, _) => (ResizeDirection::West, CursorIcon::ResizeHorizontal),
        (1, _) => (ResizeDirection::East, CursorIcon::ResizeHorizontal),
        (_, -1) => (ResizeDirection::North, CursorIcon::ResizeVertical),
        (_, 1) => (ResizeDirection::South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|input| input.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}

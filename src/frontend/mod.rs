mod backend;
mod color_picker;
mod healthcheck;
mod ippuretest;
mod options;
mod pages;
mod proxies;
mod proxies_icons;
mod resources;
mod table;
mod theme;
mod toasts;
mod widgets;

use std::{error::Error, sync::Arc};

use eframe::egui::{
    self, Align, Button, ColorImage, CursorIcon, Frame, IconData, Label, Layout, Margin, Rect,
    ResizeDirection, RichText, Sense, TextureHandle, TextureOptions, UiBuilder, Vec2,
    ViewportCommand,
};

use crate::{
    backend::Command,
    desktop,
    domain::{BackendState, CoreStatus, NoticeKind, RoutingMode},
    i18n,
    settings::{CloseBehavior, Preferences},
};

pub use self::backend::{BackendClient, LocalBackend};
use options::Options;
use pages::Pages;
use proxies_icons::ProxiesIcons;
use theme::Palette;
use toasts::Toasts;
use widgets::{Icon, Transition, WindowControl};

const TITLE_HEIGHT: f32 = 44.0;
const PAGE_MARGIN_BOTTOM: f32 = 14.0;
const TOAST_BOTTOM: f32 = 33.0;

#[derive(Clone, Copy)]
struct WindowFrame {
    custom: bool,
    maximized: bool,
    native_hit_test: bool,
}

impl WindowFrame {
    fn caption(self, ui: &egui::Ui, region: Rect) -> Rect {
        if self.custom && !self.native_hit_test {
            window_drag(ui, region, self.maximized);
        }
        region
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(windows, derive(serde::Serialize, serde::Deserialize))]
pub enum Page {
    #[default]
    Proxies,
    Rules,
    Resources,
    Logs,
    Connections,
    Traffic,
    Options,
}

impl Page {
    const NAVIGATION: [Self; 6] = [
        Self::Proxies,
        Self::Rules,
        Self::Logs,
        Self::Connections,
        Self::Traffic,
        Self::Resources,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Proxies => i18n::get("bclash.page.proxies"),
            Self::Rules => i18n::get("bclash.page.rules"),
            Self::Logs => i18n::get("bclash.page.logs"),
            Self::Connections => i18n::get("bclash.page.connections"),
            Self::Traffic => i18n::get("bclash.page.traffic"),
            Self::Options => i18n::get("bclash.page.options"),
            Self::Resources => i18n::get("bclash.page.resources"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Proxies => Icon::Proxy,
            Self::Rules => Icon::Rules,
            Self::Logs => Icon::Logs,
            Self::Connections => Icon::External,
            Self::Traffic => Icon::Traffic,
            Self::Options => Icon::Options,
            Self::Resources => Icon::Folder,
        }
    }
}

#[derive(Default)]
#[cfg_attr(windows, derive(serde::Serialize, serde::Deserialize))]
pub struct WindowState {
    page: Page,
    return_page: Page,
    pages: Pages,
    options: Options,
    session: u64,
    restored_size: Option<[f32; 2]>,
    restored_position: Option<[f32; 2]>,
    maximized: Option<bool>,
    #[cfg_attr(windows, serde(skip))]
    close_to_tray: bool,
}

impl WindowState {
    pub fn show(
        &mut self,
        backend: &dyn BackendClient,
        preferences: &mut Preferences,
        host: Option<&desktop::WindowHost>,
        startup_error: Option<String>,
    ) -> Result<bool, Box<dyn Error>> {
        self.close_to_tray = false;
        let saved = &preferences.values;
        let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/logo.png"))?;
        let mut viewport = egui::ViewportBuilder::default()
            .with_inner_size(self.restored_size.unwrap_or_else(|| saved.initial_size()))
            .with_maximized(
                self.maximized
                    .unwrap_or(saved.remember_window && saved.window_maximized),
            )
            .with_decorations(saved.system_frame)
            .with_app_id("b-clash")
            .with_icon(icon.clone());
        if let Some(position) = self.restored_position {
            viewport = viewport.with_position(position);
        }
        eframe::run_native(
            i18n::get("bclash.app.name"),
            eframe::NativeOptions {
                viewport,
                run_and_return: true,
                ..Default::default()
            },
            Box::new(|cc| {
                Ok(Box::new(App::new(
                    cc,
                    backend,
                    preferences,
                    self,
                    host,
                    icon,
                    startup_error,
                )))
            }),
        )?;
        Ok(self.close_to_tray)
    }
}

struct App<'a> {
    backend: &'a dyn BackendClient,
    preferences: &'a mut Preferences,
    state: &'a mut WindowState,
    host: Option<&'a desktop::WindowHost>,
    hit_test: Option<desktop::HitTest>,
    _repaint: Arc<egui::Context>,
    logo: TextureHandle,
    transition: Transition,
    proxies_icons: ProxiesIcons,
    toasts: Toasts,
    exiting: bool,
    palette: Palette,
    window_minimum: Option<(f32, Vec2)>,
    owns_instance: bool,
}

impl<'a> App<'a> {
    fn new(
        cc: &eframe::CreationContext<'_>,
        backend: &'a dyn BackendClient,
        preferences: &'a mut Preferences,
        state: &'a mut WindowState,
        host: Option<&'a desktop::WindowHost>,
        icon: IconData,
        startup_error: Option<String>,
    ) -> Self {
        let saved = &preferences.values;
        let palette = Palette::new(saved.theme, saved.accent);
        theme::init(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, saved.theme, palette);
        cc.egui_ctx.set_zoom_factor(saved.scale());
        #[cfg(windows)]
        set_window_corners(cc, saved.system_frame);
        state.options.reset_transition();
        if let Some(error) = startup_error {
            if state.page != Page::Options {
                state.return_page = state.page;
                state.page = Page::Options;
            }
            state.options.open_desktop_error(error);
        }
        if let Some(host) = host {
            host.attach(cc);
            host.page(state.page);
        }
        let logo = cc.egui_ctx.load_texture(
            "B Clash",
            ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            ),
            TextureOptions::LINEAR,
        );
        let repaint = backend.attach(&cc.egui_ctx);
        let paths = backend.paths();
        let proxies_icons = ProxiesIcons::new(
            paths
                .config
                .parent()
                .unwrap_or(&paths.config_dir)
                .to_owned(),
            Arc::downgrade(&repaint),
        );
        Self {
            backend,
            preferences,
            state,
            host,
            hit_test: desktop::HitTest::new(cc),
            _repaint: repaint,
            logo,
            transition: Transition::default(),
            proxies_icons,
            toasts: Toasts::default(),
            exiting: false,
            palette,
            window_minimum: None,
            owns_instance: false,
        }
    }

    fn navigate(&mut self, ctx: &egui::Context, page: Page, core_options: bool) {
        if self.state.page == page {
            return;
        }
        if page == Page::Options {
            self.state.return_page = self.state.page;
            self.state.options.enter(core_options);
        }
        self.state.page = page;
        if let Some(host) = self.host {
            host.page(page);
        }
        self.transition.start(ctx);
        egui::Popup::close_all(ctx);
    }

    fn sidebar(
        &mut self,
        ctx: &egui::Context,
        palette: Palette,
        data: &BackendState,
        frame: WindowFrame,
    ) -> Rect {
        let width = (ctx.viewport_rect().width() * 0.32).clamp(120.0, 188.0);
        egui::SidePanel::left("sidebar")
            .exact_width(width)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(palette.sidebar)
                    .inner_margin(Margin::symmetric(8, 0)),
            )
            .show(ctx, |ui| {
                ui.set_min_width(width - 16.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                let (brand, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), TITLE_HEIGHT),
                    Sense::hover(),
                );
                let mut title = ui.new_child(
                    UiBuilder::new()
                        .id_salt("brand")
                        .max_rect(brand.with_min_x(brand.left() + 8.0))
                        .layout(Layout::left_to_right(Align::Center)),
                );
                title.spacing_mut().item_spacing.x = 5.0;
                title.image((self.logo.id(), Vec2::splat(18.0)));
                title.label(RichText::new(i18n::get("bclash.app.name")).size(15.0));
                let caption = frame.caption(ui, brand);
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.add_space(12.0);
                    if widgets::list_item(
                        ui,
                        Some(Icon::Options),
                        i18n::get("bclash.page.options"),
                        self.state.page == Page::Options,
                        palette,
                    )
                    .clicked()
                    {
                        self.navigate(ctx, Page::Options, false);
                    }
                    ui.add_space(7.0);
                    ui.separator();
                    ui.add_space(5.0);
                    routing_mode_control(ui, palette, data, self.backend, &mut self.toasts);
                    ui.add_space(7.0);
                    options::status(ui, palette, data);
                    ui.add_space(8.0);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            widgets::caption(ui, i18n::get("bclash.nav.console"), palette);
                        });
                        ui.add_space(4.0);
                        for page in Page::NAVIGATION {
                            if widgets::list_item(
                                ui,
                                Some(page.icon()),
                                page.title(),
                                self.state.page == page,
                                palette,
                            )
                            .clicked()
                            {
                                self.navigate(ctx, page, false);
                            }
                        }
                    });
                });
                caption
            })
            .inner
    }

    fn workspace(
        &mut self,
        ui: &mut egui::Ui,
        palette: Palette,
        data: &BackendState,
        frame: WindowFrame,
    ) -> Rect {
        palette.paint_panel(ui, ui.max_rect());
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing.y = 0.0;
        let in_options = self.state.page == Page::Options;
        let escape = in_options
            && !self.state.options.searching()
            && !egui::Popup::is_any_open(&ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let (back, caption) = if frame.custom || in_options {
            title_bar(ui, palette, frame, in_options)
        } else {
            (false, Rect::NOTHING)
        };
        if back || escape {
            self.navigate(&ctx, self.state.return_page, false);
        }
        let gutter = if ui.available_width() < 480.0 { 16 } else { 28 };
        let page = self.state.page;
        let mut open_core = false;
        Frame::new()
            .inner_margin(Margin {
                left: gutter,
                right: gutter,
                top: 10,
                bottom: PAGE_MARGIN_BOTTOM as i8,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                self.transition.show(ui, |ui| {
                    ui.push_id(page, |ui| {
                        if page == Page::Options {
                            self.state.options.show(
                                ui,
                                palette,
                                data,
                                self.backend,
                                self.preferences,
                            );
                            return;
                        }
                        let running = matches!(data.core, CoreStatus::Running);
                        if page != Page::Proxies || !running {
                            ui.heading(page.title());
                            ui.add_space(4.0);
                        }
                        if page == Page::Traffic {
                            self.state.pages.traffic(
                                ui,
                                palette,
                                data,
                                &mut self.preferences.values.table_widths,
                            );
                            return;
                        }
                        if !running {
                            open_core = options::welcome(ui, palette, data);
                            return;
                        }
                        match page {
                            Page::Proxies => self.state.pages.proxies.show(
                                ui,
                                palette,
                                data,
                                self.backend,
                                &mut self.proxies_icons,
                                &self.preferences.values,
                            ),
                            Page::Rules => self.state.pages.rules(
                                ui,
                                palette,
                                &data.rules,
                                &mut self.preferences.values.table_widths,
                            ),
                            Page::Resources => resources::show(ui, palette, data),
                            Page::Logs => self.state.pages.logs(
                                ui,
                                palette,
                                data,
                                &mut self.preferences.values.table_widths,
                                self.backend,
                            ),
                            Page::Connections => self.state.pages.connections(
                                ui,
                                palette,
                                data,
                                &mut self.preferences.values.table_widths,
                            ),
                            Page::Traffic | Page::Options => unreachable!(),
                        }
                    });
                });
            });
        if open_core {
            self.navigate(&ctx, Page::Options, true);
        }
        caption
    }

    fn elevate(&mut self, ctx: &egui::Context) {
        self.preferences.flush(self.owns_instance);
        if self.preferences.error().is_some() {
            self.preferences.values.auto_elevate = false;
            return;
        }
        match desktop::request_elevation(&self.backend.paths().work) {
            Ok(()) => {
                self.exiting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Err(error) => {
                self.preferences.values.auto_elevate = false;
                self.preferences.flush(self.owns_instance);
                self.state
                    .options
                    .set_desktop_error(Some(desktop::elevation_error(error)));
            }
        }
    }
}

impl eframe::App for App<'_> {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let previous = self.preferences.values.clone();
        let palette = self.palette;
        let viewport = ctx.input(|input| input.viewport().clone());
        if let Some(host) = self.host {
            if host.disconnected() {
                self.exiting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            if let Some(error) = host.take_error() {
                self.state.options.set_desktop_error(error);
            }
        }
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
        let frame = WindowFrame {
            custom: !previous.system_frame,
            maximized,
            native_hit_test: self.hit_test.is_some(),
        };
        if frame.custom && !frame.native_hit_test {
            window_resize(ctx, maximized);
        }

        let data = self.backend.state();
        self.toasts.extend(self.backend.take_notices());
        if self.state.session != data.session {
            self.state.session = data.session;
            self.state.pages.reset_session();
            self.proxies_icons.clear();
        }
        self.owns_instance = data.owns_instance;
        let drag_regions = {
            let sidebar_caption = self.sidebar(ctx, palette, &data, frame);
            let title_caption = egui::CentralPanel::default()
                .frame(Frame::new().fill(palette.sidebar))
                .show(ctx, |ui| self.workspace(ui, palette, &data, frame))
                .inner;
            [sidebar_caption, title_caption]
        };
        let toast_bottom = if self.state.page == Page::Proxies
            && matches!(data.core, CoreStatus::Running)
            && data.proxies.value.is_some()
        {
            widgets::FLOATING_TOAST_CLEARANCE
        } else {
            TOAST_BOTTOM
        };
        let synced_system_proxy = (data.sequence > 0).then_some(data.system_proxy.desired);
        drop(data);
        self.toasts.show(ctx, toast_bottom);

        if let Some(system_proxy) = synced_system_proxy {
            self.preferences.values.system_proxy = system_proxy;
        }

        if self.preferences.values.github_proxy != previous.github_proxy {
            self.backend.send(Command::SetGithubProxy(
                self.preferences.values.github_proxy,
            ));
        }
        if self.preferences.values.healthcheck_on_start != previous.healthcheck_on_start {
            self.backend.send(Command::SetHealthCheckOnStart(
                self.preferences.values.healthcheck_on_start,
            ));
        }
        let values = &mut self.preferences.values;
        let logical_size = size * zoom;
        let normal_size = (!minimized
            && !maximized
            && logical_size.is_finite()
            && logical_size.x >= 240.0
            && logical_size.y >= 240.0)
            .then_some(logical_size);
        if !minimized {
            self.state.maximized = Some(maximized);
            if !maximized {
                if let Some(size) = normal_size {
                    self.state.restored_size = Some([size.x, size.y]);
                }
                self.state.restored_position = viewport
                    .outer_rect
                    .map(|rect| rect.min * zoom)
                    .filter(|position| position.is_finite())
                    .map(|position| [position.x, position.y]);
            }
        }
        if !values.remember_window {
            values.window_size = None;
            values.window_maximized = false;
        } else if !minimized {
            values.window_maximized = maximized;
            if let Some(size) = normal_size {
                values.window_size = Some([size.x.round() as u32, size.y.round() as u32]);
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
        if let Some(hit_test) = &self.hit_test {
            hit_test.set_drag_regions(
                ctx,
                (frame.custom && !values.system_frame).then_some(drag_regions),
            );
        }
        if values.system_frame != previous.system_frame {
            ctx.send_viewport_cmd(ViewportCommand::Decorations(values.system_frame));
            #[cfg(windows)]
            set_window_corners(_frame, values.system_frame);
            ctx.request_repaint();
        }
        if values.uses_tray() != previous.uses_tray()
            && let Some(host) = self.host
        {
            host.set_tray_enabled(values.uses_tray());
        }
        if desktop::SUPPORTED
            && values.auto_elevate
            && !previous.auto_elevate
            && !desktop::is_elevated()
        {
            self.elevate(ctx);
        }
        if viewport.close_requested() {
            self.state.close_to_tray = self.preferences.values.close_behavior
                == CloseBehavior::Tray
                && !self.exiting
                && self.host.is_some();
            self.preferences.flush(self.owns_instance);
        } else if let Some(after) = self.preferences.schedule_save(previous, self.owns_instance) {
            ctx.request_repaint_after(after);
        }
    }
}

impl Drop for App<'_> {
    fn drop(&mut self) {
        self.preferences.flush(self.owns_instance);
    }
}

fn routing_mode_label(mode: RoutingMode) -> &'static str {
    match mode {
        RoutingMode::Rule => i18n::get("bclash.routing.rule"),
        RoutingMode::Global => i18n::get("bclash.routing.global"),
        RoutingMode::Direct => i18n::get("bclash.routing.direct"),
    }
}

fn routing_mode_control(
    ui: &mut egui::Ui,
    palette: Palette,
    data: &BackendState,
    backend: &dyn BackendClient,
    toasts: &mut Toasts,
) {
    let current = data.routing_mode.value;
    let ready = matches!(data.core, CoreStatus::Running)
        && current.is_some()
        && data.routing_mode.error.is_none()
        && !data.changing_mode;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.spacing_mut().button_padding.x = 3.0;
        let width = (ui.available_width() - 6.0).max(0.0) / 3.0;
        for mode in RoutingMode::ALL {
            let selected = Some(mode) == current;
            let button =
                Button::selectable(selected, RichText::new(routing_mode_label(mode)).size(12.0))
                    .min_size(Vec2::new(width, 25.0));
            let response = ui.add_enabled(ready, button);
            if !ready {
                response.on_disabled_hover_text(if data.changing_mode {
                    i18n::get("bclash.mode.switching")
                } else {
                    data.routing_mode
                        .error
                        .as_deref()
                        .unwrap_or(i18n::get("bclash.mode.waiting"))
                });
            } else if response.clicked() && !selected && !backend.send(Command::SwitchMode(mode)) {
                toasts.push(NoticeKind::Error, i18n::get("bclash.mode.request_failed"));
            }
        }
    });
    if let Some(error) = &data.mode_error {
        ui.add(
            Label::new(
                RichText::new(i18n::get("bclash.mode.switch_failed"))
                    .size(11.0)
                    .color(palette.orange),
            )
            .truncate()
            .selectable(false),
        )
        .on_hover_text(error);
    }
}

fn title_bar(
    ui: &mut egui::Ui,
    palette: Palette,
    frame: WindowFrame,
    show_back: bool,
) -> (bool, Rect) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), TITLE_HEIGHT),
        Sense::hover(),
    );
    let mut left = rect.left();
    let mut back = false;
    if show_back {
        let mut start = ui.new_child(
            UiBuilder::new()
                .id_salt("title-back")
                .max_rect(rect.with_min_x(left + 20.0))
                .layout(Layout::left_to_right(Align::Center)),
        );
        start.spacing_mut().button_padding.x = 11.0;
        let mut label = egui::text::LayoutJob::default();
        label.append(
            &Icon::Home.glyph().to_string(),
            0.0,
            egui::TextFormat {
                valign: Align::Center,
                ..egui::TextFormat::simple(Icon::font(10.0), palette.text)
            },
        );
        label.append(
            i18n::get("bclash.nav.back_home"),
            6.0,
            egui::TextFormat::simple(egui::FontId::proportional(13.0), palette.text),
        );
        let button = start.add(Button::new(label).corner_radius(7));
        button.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                true,
                i18n::get("bclash.nav.back_home"),
            )
        });
        left = button.rect.right();
        back = button.clicked();
    }
    let caption = if frame.custom {
        let mut end = ui.new_child(
            UiBuilder::new()
                .id_salt("title-controls")
                .max_rect(rect.with_max_x(rect.right() - 14.0))
                .layout(Layout::right_to_left(Align::Center)),
        );
        end.spacing_mut().item_spacing.x = 4.0;
        if widgets::window_button(&mut end, WindowControl::Close, palette).clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
        let maximize = if frame.maximized {
            WindowControl::Restore
        } else {
            WindowControl::Maximize
        };
        if widgets::window_button(&mut end, maximize, palette).clicked() {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Maximized(!frame.maximized));
        }
        let minimize = widgets::window_button(&mut end, WindowControl::Minimize, palette);
        if minimize.clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        frame.caption(ui, rect.with_min_x(left).with_max_x(minimize.rect.left()))
    } else {
        Rect::NOTHING
    };
    (back, caption)
}

fn window_drag(ui: &egui::Ui, region: Rect, maximized: bool) {
    let drag = ui.interact(region, ui.id().with("window-drag"), Sense::click_and_drag());
    if drag.double_clicked() {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if drag.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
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
    let grip = desktop::WINDOW_RESIZE_GRIP;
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

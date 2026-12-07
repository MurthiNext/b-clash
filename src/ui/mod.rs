mod options;
mod pages;
mod proxies;
mod proxy_icons;
mod resources;
mod table;
mod test_button;
mod theme;
mod widgets;

use std::{
    error::Error,
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui::{
    self, Align, Button, ColorImage, CursorIcon, Frame, IconData, Label, Layout, Margin, Rect,
    ResizeDirection, RichText, Sense, TextureHandle, TextureOptions, UiBuilder, Vec2,
    ViewportCommand,
};

use crate::{
    core::Managed,
    desktop, i18n,
    model::{CoreStatus, Dashboard, RoutingMode, ToastKind},
    settings::{CloseBehavior, Preferences},
};

use options::Options;
use pages::Pages;
use proxy_icons::ProxyIcons;
use theme::Palette;
use widgets::{Icon, Transition, WindowControl};

const TITLE_HEIGHT: f32 = 44.0;
const PAGE_MARGIN_BOTTOM: f32 = 14.0;
const TOAST_ENTER: Duration = Duration::from_millis(380);
const TOAST_EXIT: Duration = Duration::from_millis(320);
const TOAST_HEIGHT: f32 = 36.0;
const TOAST_STEP: f32 = 45.0;
const TOAST_BOTTOM: f32 = 33.0;
const TOAST_RIGHT: f32 = 9.0;
const TOAST_RADIUS: f32 = 7.5;
const TOAST_PADDING: f32 = 60.0;
const TOAST_TEXT_X: f32 = 42.0;
const TOAST_ICON_X: f32 = 22.5;
const TOAST_TEXT_SIZE: f32 = 15.75;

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
pub(crate) enum Page {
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
    revision: u64,
    restored_size: Option<[f32; 2]>,
    restored_position: Option<[f32; 2]>,
    maximized: Option<bool>,
    #[cfg_attr(windows, serde(skip))]
    close_to_tray: bool,
}

impl WindowState {
    pub fn show(
        &mut self,
        managed: &Managed,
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
                    managed,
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
    managed: &'a Managed,
    preferences: &'a mut Preferences,
    state: &'a mut WindowState,
    host: Option<&'a desktop::WindowHost>,
    hit_test: Option<desktop::HitTest>,
    _repaint: Arc<egui::Context>,
    logo: TextureHandle,
    transition: Transition,
    proxy_icons: ProxyIcons,
    exiting: bool,
    palette: Palette,
    window_minimum: Option<(f32, Vec2)>,
    owns_instance: bool,
}

impl<'a> App<'a> {
    fn new(
        cc: &eframe::CreationContext<'_>,
        managed: &'a Managed,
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
        let repaint = managed.attach_window(&cc.egui_ctx);
        let proxy_icons = ProxyIcons::new(
            managed
                .paths
                .config
                .parent()
                .unwrap_or(&managed.paths.config_dir)
                .to_owned(),
            managed.runtime_handle().clone(),
            Arc::downgrade(&repaint),
        );
        Self {
            managed,
            preferences,
            state,
            host,
            hit_test: desktop::HitTest::new(cc),
            _repaint: repaint,
            logo,
            transition: Transition::default(),
            proxy_icons,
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
        data: &mut Dashboard,
        frame: WindowFrame,
    ) -> Rect {
        let width = (ctx.viewport_rect().width() * 0.32).clamp(120.0, 188.0);
        egui::SidePanel::left("sidebar")
            .exact_width(width)
            .resizable(false)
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
                    routing_mode_control(ui, palette, data, &self.managed.mode);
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
        data: &mut Dashboard,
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
                                self.managed,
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
                                &self.managed.select,
                                &self.managed.test,
                                &mut self.proxy_icons,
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
        match desktop::request_elevation(&self.managed.paths.work) {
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
        let dashboard = self.managed.dashboard.clone();
        let drag_regions = {
            let mut data = dashboard.lock().expect("Dashboard lock poisoned");
            let previous_filter = data.log_filter;
            let had_logs = data
                .logs
                .value
                .as_ref()
                .is_some_and(|logs| !logs.is_empty());
            let had_switch_error = matches!(data.switch_result, Some(Err(_)));
            self.owns_instance = data.owns_instance;
            if self.state.revision != data.revision {
                self.state.revision = data.revision;
                self.state.pages.reset_session();
                self.proxy_icons.clear();
            }
            let sidebar_caption = self.sidebar(ctx, palette, &mut data, frame);
            let title_caption = egui::CentralPanel::default()
                .frame(Frame::new().fill(palette.sidebar))
                .show(ctx, |ui| self.workspace(ui, palette, &mut data, frame))
                .inner;
            let toast_bottom = if self.state.page == Page::Proxies
                && matches!(data.core, CoreStatus::Running)
                && data.proxies.value.is_some()
            {
                test_button::TOAST_CLEARANCE
            } else {
                TOAST_BOTTOM
            };
            show_toasts(ctx, &mut data, toast_bottom);
            if let Some(host) = self.host {
                if previous_filter != data.log_filter {
                    host.filter(data.log_filter);
                }
                if had_logs && data.logs.value.as_ref().is_some_and(|logs| logs.is_empty()) {
                    host.clear_logs();
                }
                if had_switch_error && data.switch_result.is_none() && !data.switching {
                    host.clear_switch_error();
                }
            }
            [sidebar_caption, title_caption]
        };
        if self.preferences.values.github_proxy != previous.github_proxy {
            self.managed
                .set_github_proxy(self.preferences.values.github_proxy);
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

fn show_toasts(ctx: &egui::Context, data: &mut Dashboard, bottom: f32) {
    let now = Instant::now();
    let dt = ctx.input(|input| input.stable_dt).clamp(0.0, 0.1);
    data.toasts.retain(|toast| {
        now.duration_since(toast.created) < TOAST_ENTER + toast.duration + TOAST_EXIT
    });
    if data.toasts.is_empty() {
        return;
    }

    let content_width = (ctx.content_rect().width() - 32.0).max(TOAST_PADDING + 24.0);
    let max_text = (content_width - TOAST_PADDING).max(24.0);
    for (index, toast) in data.toasts.iter_mut().enumerate() {
        let age = now.duration_since(toast.created);
        let target = bottom + TOAST_STEP * index as f32;
        let smoothing = 1.0 - (-dt * 18.0).exp();
        let shown = toast.shown_y.get_or_insert(target);
        *shown += (target - *shown) * smoothing;

        let galley = toast_galley(ctx, &toast.text, max_text);
        let width = (galley.size().x + TOAST_PADDING).min(content_width);
        let (opacity, slide) = if age < TOAST_ENTER {
            let t = age.as_secs_f32() / TOAST_ENTER.as_secs_f32();
            (
                ease_out_cubic(t),
                (1.0 - ease_out_expo(t)) * (width + TOAST_RIGHT),
            )
        } else if age < TOAST_ENTER + toast.duration {
            (1.0, 0.0)
        } else {
            let t = (age - TOAST_ENTER - toast.duration).as_secs_f32() / TOAST_EXIT.as_secs_f32();
            (1.0 - ease_out_cubic(t), 0.0)
        };
        if opacity <= 0.0 {
            continue;
        }
        let kind = toast.kind;
        egui::Area::new(egui::Id::new(("toast", toast.id)))
            .anchor(
                egui::Align2::RIGHT_BOTTOM,
                Vec2::new(TOAST_RIGHT - slide, -*shown),
            )
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| toast_card(ui, kind, width, &galley, opacity));
    }
    ctx.request_repaint_after(Duration::from_millis(16));
}

fn toast_galley(ctx: &egui::Context, text: &str, max_width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = max_width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.append(
        text,
        0.0,
        egui::TextFormat::simple(
            egui::FontId::new(TOAST_TEXT_SIZE, egui::FontFamily::Monospace),
            egui::Color32::PLACEHOLDER,
        ),
    );
    ctx.fonts_mut(|fonts| fonts.layout_job(job))
}

fn toast_card(
    ui: &mut egui::Ui,
    kind: ToastKind,
    width: f32,
    galley: &Arc<egui::Galley>,
    opacity: f32,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, TOAST_HEIGHT), Sense::hover());
    let painter = ui.painter();
    let alpha = |value: u8| (f32::from(value) * opacity).round() as u8;
    painter.add(
        egui::epaint::Shadow {
            offset: [0, 4],
            blur: 12,
            spread: 0,
            color: egui::Color32::from_black_alpha(alpha(70)),
        }
        .as_shape(rect, TOAST_RADIUS),
    );
    painter.rect_filled(
        rect,
        TOAST_RADIUS,
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, alpha(0x90)),
    );
    let tone = toast_tone(kind);
    let tint = egui::Color32::from_rgba_unmultiplied(tone.r(), tone.g(), tone.b(), alpha(255));
    toast_icon(kind).paint(
        ui,
        egui::Pos2::new(rect.left() + TOAST_ICON_X, rect.center().y),
        15.0,
        tint,
    );
    let text_color = egui::Color32::from_rgba_unmultiplied(0xE4, 0xE4, 0xE8, alpha(255));
    let clip = Rect::from_min_max(
        egui::Pos2::new(rect.left() + TOAST_TEXT_X, rect.top()),
        egui::Pos2::new(rect.right() - 9.0, rect.bottom()),
    );
    painter.with_clip_rect(clip).galley(
        egui::Pos2::new(
            rect.left() + TOAST_TEXT_X,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley.clone(),
        text_color,
    );
}

fn toast_icon(kind: ToastKind) -> Icon {
    match kind {
        ToastKind::Info => Icon::Info,
        ToastKind::Success => Icon::Check,
        ToastKind::Error => Icon::Warning,
    }
}

fn toast_tone(kind: ToastKind) -> egui::Color32 {
    match kind {
        ToastKind::Info => egui::Color32::from_rgb(0xC9, 0xC9, 0xC9),
        ToastKind::Success => egui::Color32::from_rgb(0x78, 0xC8, 0x6E),
        ToastKind::Error => egui::Color32::from_rgb(0xE7, 0x4C, 0x4C),
    }
}

fn ease_out_expo(t: f32) -> f32 {
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        1.0
    } else {
        1.0 - 2.0_f32.powf(-10.0 * t)
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let inverse = 1.0 - t;
    1.0 - inverse * inverse * inverse
}

fn routing_mode_control(
    ui: &mut egui::Ui,
    palette: Palette,
    data: &mut Dashboard,
    sender: &tokio::sync::mpsc::Sender<RoutingMode>,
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
            let button = Button::selectable(selected, RichText::new(mode.label()).size(12.0))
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
            } else if response.clicked() && !selected {
                if sender.try_send(mode).is_ok() {
                    data.changing_mode = true;
                    data.mode_error = None;
                } else {
                    data.mode_error = Some(i18n::get("bclash.mode.request_failed").into());
                }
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

impl Drop for App<'_> {
    fn drop(&mut self) {
        self.preferences.flush(self.owns_instance);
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

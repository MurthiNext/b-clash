use std::{io, path::Path};

use eframe::egui::{
    self, Align, Button, Label, Layout, Margin, ProgressBar, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2,
};

use crate::{
    backend::{Command, Paths},
    desktop,
    domain::{BackendState, CoreStatus},
    i18n,
    settings::{CloseBehavior, GithubProxy, IpPuritySite, Preferences, Settings, Theme},
};

use super::{
    BackendClient, color_picker,
    theme::{self, Palette},
    widgets::{self, Icon, Transition},
};

const ROW_HEIGHT: f32 = 40.0;
const MODE_BUTTON_HEIGHT: f32 = ROW_HEIGHT * 2.0;
const SELECT_WIDTH: f32 = 180.0;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(windows, derive(serde::Serialize, serde::Deserialize))]
enum Section {
    #[default]
    General,
    Appearance,
    Window,
    Core,
    Files,
}

impl Section {
    const ALL: [Self; 5] = [
        Self::General,
        Self::Appearance,
        Self::Window,
        Self::Core,
        Self::Files,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::General => i18n::get("bclash.options.section.general"),
            Self::Appearance => i18n::get("bclash.options.section.appearance"),
            Self::Window => i18n::get("bclash.options.section.window"),
            Self::Core => i18n::get("bclash.options.section.core"),
            Self::Files => i18n::get("bclash.options.section.files"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::General => Icon::Options,
            Self::Appearance => Icon::Appearance,
            Self::Window => Icon::Window,
            Self::Core => Icon::Core,
            Self::Files => Icon::Folder,
        }
    }

    fn rows(self) -> &'static [Entry] {
        match self {
            Self::General => &[
                Entry::Autostart,
                Entry::SilentStart,
                Entry::CloseBehavior,
                Entry::AutoElevate,
                Entry::GithubProxy,
                Entry::ShowIpPurity,
                Entry::IpPuritySite,
            ],
            Self::Appearance => &[Entry::Theme, Entry::Accent, Entry::Zoom],
            Self::Window => &[Entry::RememberSize, Entry::SystemFrame],
            Self::Core => &[Entry::Core, Entry::SystemProxy, Entry::TunMode],
            Self::Files => &[Entry::Config, Entry::ConfigDirectory, Entry::WorkDirectory],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Entry {
    Autostart,
    SilentStart,
    CloseBehavior,
    AutoElevate,
    GithubProxy,
    IpPuritySite,
    ShowIpPurity,
    Accent,
    Zoom,
    Theme,
    RememberSize,
    SystemFrame,
    Core,
    SystemProxy,
    TunMode,
    Config,
    ConfigDirectory,
    WorkDirectory,
}

impl Entry {
    fn title(self) -> &'static str {
        match self {
            Self::Autostart => i18n::get("bclash.options.entry.autostart"),
            Self::SilentStart => i18n::get("bclash.options.entry.silent_start"),
            Self::CloseBehavior => i18n::get("bclash.options.entry.close_behavior"),
            Self::AutoElevate => i18n::get("bclash.options.entry.auto_elevate"),
            Self::GithubProxy => i18n::get("bclash.options.entry.github_proxy"),
            Self::IpPuritySite => i18n::get("bclash.options.entry.ip_purity_site"),
            Self::ShowIpPurity => i18n::get("bclash.options.entry.show_ip_purity"),
            Self::Accent => i18n::get("bclash.options.entry.accent"),
            Self::Zoom => i18n::get("bclash.options.entry.zoom"),
            Self::Theme => i18n::get("bclash.options.entry.theme"),
            Self::RememberSize => i18n::get("bclash.options.entry.remember_size"),
            Self::SystemFrame => i18n::get("bclash.options.entry.system_frame"),
            Self::Core => i18n::get("bclash.options.entry.core"),
            Self::SystemProxy => i18n::get("bclash.options.entry.system_proxy"),
            Self::TunMode => i18n::get("bclash.options.entry.tun"),
            Self::Config => i18n::get("bclash.options.entry.config"),
            Self::ConfigDirectory => i18n::get("bclash.options.entry.config_dir"),
            Self::WorkDirectory => i18n::get("bclash.options.entry.work_dir"),
        }
    }

    fn keywords(self) -> &'static str {
        match self {
            Self::Autostart => "登录 开机 自启",
            Self::SilentStart => "托盘 后台 隐藏",
            Self::CloseBehavior => "退出 托盘",
            Self::AutoElevate => "tun uac 提权 权限",
            Self::GithubProxy => "下载 加速 镜像 代理 github gh-proxy githubproxy releases raw",
            Self::IpPuritySite => "ippure ping0 风控 出口",
            Self::ShowIpPurity => "IP 风险 风控 分数",
            Self::Accent => "颜色 强调色 调色板 恢复默认 accent",
            Self::Zoom => "比例 dpi scale zoom",
            Self::Theme => "简约 深色 浅色 iridium dark light",
            Self::RememberSize => "保存 尺寸 最大化",
            Self::SystemFrame => "标题栏 原生 关闭 最大化",
            Self::Core => {
                "重启 启动 停止 重试 取消 版本 加载配置 控制器 下载 更新 内核 github geo geosite geoip asn mmdb 补齐 额外 文件"
            }
            Self::SystemProxy => "系统代理 代理 开关 proxy http socks wininet",
            Self::TunMode => "tun 虚拟网卡 接管 全局 流量 管理员",
            Self::Config => "config.yaml yaml 编辑",
            Self::ConfigDirectory => "配置文件夹 打开",
            Self::WorkDirectory => "工作文件夹 打开",
        }
    }
}

#[derive(Default)]
#[cfg_attr(windows, derive(serde::Serialize, serde::Deserialize))]
pub struct Options {
    section: Section,
    query: String,
    #[cfg_attr(windows, serde(skip))]
    transition: Transition,
    #[cfg_attr(windows, serde(skip))]
    reveal: Option<Reveal>,
    error: Option<String>,
    general: General,
}

#[derive(Default)]
#[cfg_attr(windows, derive(serde::Serialize, serde::Deserialize))]
struct General {
    autostart: Option<bool>,
    error: Option<String>,
}

struct Reveal {
    entry: Entry,
    started: Option<f64>,
}

impl Options {
    pub fn set_desktop_error(&mut self, error: Option<String>) {
        self.general.error = error;
    }

    pub(super) fn open_desktop_error(&mut self, error: String) {
        self.enter(false);
        self.section = Section::General;
        self.set_desktop_error(Some(error));
    }

    pub(super) fn reset_transition(&mut self) {
        self.transition = Transition::default();
        self.reveal = None;
    }

    pub fn enter(&mut self, core: bool) {
        self.query.clear();
        self.reset_transition();
        if core {
            self.section = Section::Core;
        }
    }

    pub fn searching(&self) -> bool {
        !self.query.is_empty()
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        colors: Palette,
        data: &BackendState,
        backend: &dyn BackendClient,
        preferences: &mut Preferences,
    ) {
        let rail_width = (ui.available_width() * 0.32).clamp(100.0, 140.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let height = ui.available_height();
            ui.allocate_ui_with_layout(
                Vec2::new(rail_width, height),
                Layout::top_down(Align::Min),
                |ui| self.rail(ui, colors, rail_width),
            );
            ui.vertical(|ui| self.content(ui, colors, data, backend, preferences));
        });
    }

    fn content(
        &mut self,
        ui: &mut Ui,
        colors: Palette,
        data: &BackendState,
        backend: &dyn BackendClient,
        preferences: &mut Preferences,
    ) {
        ui.spacing_mut().item_spacing.x = 8.0;
        let scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if !self.query.trim().is_empty() {
            let result = scroll
                .id_salt("settings-results")
                .show(ui, |ui| results(ui, colors, &self.query))
                .inner;
            if let Some((section, entry)) = result {
                self.open(ui.ctx(), section);
                self.reveal = Some(Reveal {
                    entry,
                    started: None,
                });
            }
            return;
        }

        let Self {
            transition,
            section,
            reveal,
            error,
            general,
            ..
        } = self;
        scroll.id_salt(*section).show(ui, |ui| {
            transition.show(ui, |ui| {
                if *section == Section::Core {
                    let rect = core_card(ui, colors, data, backend, error);
                    highlight(ui, colors, reveal, Entry::Core, rect);
                    ui.add_space(8.0);
                    let (proxy_rect, tun_rect) = proxy_mode_card(ui, colors, data, backend, error);
                    highlight(ui, colors, reveal, Entry::SystemProxy, proxy_rect);
                    highlight(ui, colors, reveal, Entry::TunMode, tun_rect);
                    if let Some(error) = &data.system_proxy.error {
                        ui.label(RichText::new(error).size(12.0).color(colors.red));
                    }
                    if let Some(error) = &data.tun_error {
                        ui.label(RichText::new(error).size(12.0).color(colors.red));
                    }
                    ui.add_space(8.0);
                    colors
                        .card(0)
                        .inner_margin(Margin::symmetric(12, 0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            widgets::toggle_row(
                                ui,
                                &mut preferences.values.healthcheck_on_start,
                                i18n::get("bclash.core.healthcheck_on_start"),
                                ROW_HEIGHT,
                                colors,
                            );
                        });
                } else {
                    let rows = section.rows();
                    let enabled =
                        *section != Section::General || (desktop::SUPPORTED && data.owns_instance);
                    ui.add_enabled_ui(enabled, |ui| {
                        colors
                            .card(0)
                            .inner_margin(Margin::symmetric(12, 0))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 0.0;
                                for (index, &entry) in rows.iter().enumerate() {
                                    let rect = render_row(
                                        ui,
                                        colors,
                                        entry,
                                        &mut preferences.values,
                                        backend.paths(),
                                        error,
                                        general,
                                    );
                                    highlight(ui, colors, reveal, entry, rect);
                                    if index + 1 < rows.len() {
                                        ui.painter().hline(
                                            rect.x_range(),
                                            rect.bottom(),
                                            Stroke::new(1.0_f32, colors.line),
                                        );
                                    }
                                }
                            });
                    });
                    if *section == Section::General {
                        if !desktop::SUPPORTED {
                            widgets::caption(ui, i18n::get("bclash.options.windows_only"), colors);
                        }
                        if let Some(error) = &general.error {
                            ui.label(RichText::new(error).size(12.0).color(colors.red));
                        }
                    }
                }
                if let Some(error) = preferences.error() {
                    ui.label(RichText::new(error).size(12.0).color(colors.red));
                }
                if matches!(*section, Section::Core | Section::Files)
                    && let Some(error) = error
                {
                    ui.label(RichText::new(error.as_str()).size(12.0).color(colors.red));
                }
            });
        });
    }

    fn rail(&mut self, ui: &mut Ui, colors: Palette, width: f32) {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 2.0;
        let search = widgets::search(
            ui,
            colors,
            &mut self.query,
            i18n::get("bclash.options.search"),
            widgets::SEARCH_WIDTH,
        );
        if self.searching()
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.query.clear();
            search.surrender_focus();
        }
        egui::ScrollArea::vertical()
            .id_salt("settings-rail")
            .show(ui, |ui| {
                for (caption, sections) in [
                    (i18n::get("bclash.options.rail_app"), &Section::ALL[..3]),
                    (i18n::get("bclash.options.rail_mihomo"), &Section::ALL[3..]),
                ] {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        widgets::caption(ui, caption, colors);
                    });
                    for &section in sections {
                        let active = self.section == section && self.query.trim().is_empty();
                        if widgets::list_item(
                            ui,
                            Some(section.icon()),
                            section.title(),
                            active,
                            colors,
                        )
                        .clicked()
                        {
                            self.open(ui.ctx(), section);
                        }
                    }
                }
            });
    }

    fn open(&mut self, ctx: &egui::Context, section: Section) {
        if self.section != section || self.searching() {
            self.transition.start(ctx);
            egui::Popup::close_all(ctx);
        }
        self.section = section;
        self.query.clear();
        self.reveal = None;
    }
}

fn results(ui: &mut Ui, colors: Palette, query: &str) -> Option<(Section, Entry)> {
    let query = query.to_lowercase();
    let mut found = false;
    let mut result = None;
    for section in Section::ALL {
        let matches: Vec<_> = section
            .rows()
            .iter()
            .copied()
            .filter(|entry| {
                query.split_whitespace().all(|word| {
                    section.title().contains(word)
                        || entry.title().contains(word)
                        || entry.keywords().contains(word)
                })
            })
            .collect();
        if matches.is_empty() {
            continue;
        }
        if found {
            ui.add_space(12.0);
        }
        found = true;
        widgets::caption(ui, section.title(), colors);
        colors.card(4).show(ui, |ui| {
            for entry in matches {
                if widgets::list_item(ui, Some(section.icon()), entry.title(), false, colors)
                    .clicked()
                {
                    result = Some((section, entry));
                }
            }
        });
    }
    if !found {
        colors.card(14).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(i18n::get("bclash.options.no_matches")).color(colors.muted));
        });
    }
    result
}

fn highlight(ui: &Ui, colors: Palette, reveal: &mut Option<Reveal>, entry: Entry, rect: Rect) {
    let Some(target) = reveal.as_mut().filter(|target| target.entry == entry) else {
        return;
    };
    let now = ui.input(|input| input.time);
    let started = *target.started.get_or_insert_with(|| {
        ui.scroll_to_rect(rect, None);
        now
    });
    let opacity = (1.0 - ((now - started - 0.45) / 0.65).clamp(0.0, 1.0)) as f32;
    if opacity == 0.0 {
        *reveal = None;
        return;
    }
    ui.painter().rect_stroke(
        rect.shrink(1.0),
        6,
        Stroke::new(1.0_f32, colors.accent_text.gamma_multiply(opacity * 0.75)),
        StrokeKind::Inside,
    );
    ui.ctx().request_repaint();
}

fn render_row(
    ui: &mut Ui,
    colors: Palette,
    entry: Entry,
    settings: &mut Settings,
    paths: &Paths,
    error: &mut Option<String>,
    general: &mut General,
) -> Rect {
    let label = entry.title();
    match entry {
        Entry::Autostart => {
            if general.autostart.is_none() && ui.is_enabled() {
                general.autostart = Some(match desktop::autostart_enabled() {
                    Ok(enabled) => enabled,
                    Err(error) => {
                        general.error =
                            Some(i18n::format("bclash.options.autostart_read", &[&error]));
                        false
                    }
                });
            }
            let previous = general.autostart.unwrap_or(false);
            let mut enabled = previous;
            let rect = widgets::toggle_row(ui, &mut enabled, label, ROW_HEIGHT, colors);
            if previous != enabled {
                match desktop::set_autostart(enabled) {
                    Ok(()) => {
                        general.autostart = Some(enabled);
                        general.error = None;
                    }
                    Err(error) => {
                        general.error =
                            Some(i18n::format("bclash.options.autostart_write", &[&error]))
                    }
                }
            }
            rect
        }
        Entry::SilentStart => {
            widgets::toggle_row(ui, &mut settings.start_hidden, label, ROW_HEIGHT, colors)
        }
        Entry::CloseBehavior => setting_row(ui, entry, |ui| {
            widgets::select(
                "close-behavior",
                settings.close_behavior.label(),
                SELECT_WIDTH.min(ui.available_width()),
                colors,
            )
            .show_ui(ui, |ui| {
                for behavior in CloseBehavior::ALL {
                    ui.selectable_value(&mut settings.close_behavior, behavior, behavior.label());
                }
            });
        }),
        Entry::AutoElevate => {
            widgets::toggle_row(ui, &mut settings.auto_elevate, label, ROW_HEIGHT, colors)
        }
        Entry::GithubProxy => setting_row(ui, entry, |ui| {
            widgets::select(
                "github-proxy",
                settings.github_proxy.label(),
                SELECT_WIDTH.min(ui.available_width()),
                colors,
            )
            .show_ui(ui, |ui| {
                for proxy in GithubProxy::ALL {
                    ui.selectable_value(&mut settings.github_proxy, proxy, proxy.label());
                }
            });
        }),
        Entry::IpPuritySite => setting_row(ui, entry, |ui| {
            widgets::select(
                "ip-purity-site",
                settings.ip_purity_site.label(),
                SELECT_WIDTH.min(ui.available_width()),
                colors,
            )
            .show_ui(ui, |ui| {
                for site in IpPuritySite::ALL {
                    ui.selectable_value(&mut settings.ip_purity_site, site, site.label());
                }
            });
        }),
        Entry::ShowIpPurity => {
            widgets::toggle_row(ui, &mut settings.show_ip_purity, label, ROW_HEIGHT, colors)
        }
        Entry::Accent => setting_row(ui, entry, |ui| {
            color_picker::accent(ui, colors, label, &mut settings.accent);
        }),
        Entry::Zoom => setting_row(ui, entry, |ui| {
            widgets::select(
                "zoom",
                format!("{}%", settings.zoom),
                SELECT_WIDTH.min(ui.available_width()),
                colors,
            )
            .show_ui(ui, |ui| {
                for zoom in Settings::ZOOMS {
                    ui.selectable_value(&mut settings.zoom, zoom, format!("{zoom}%"));
                }
            });
        }),
        Entry::Theme => setting_row(ui, entry, |ui| theme_picker(ui, colors, settings)),
        Entry::RememberSize => {
            widgets::toggle_row(ui, &mut settings.remember_window, label, ROW_HEIGHT, colors)
        }
        Entry::SystemFrame => {
            widgets::toggle_row(ui, &mut settings.system_frame, label, ROW_HEIGHT, colors)
        }
        Entry::Config | Entry::ConfigDirectory | Entry::WorkDirectory => {
            setting_row(ui, entry, |ui| {
                let (path, edit) = match entry {
                    Entry::Config => (&paths.config, true),
                    Entry::ConfigDirectory => (&paths.config_dir, false),
                    _ => (&paths.work, false),
                };
                if file_control(ui, colors, path, edit) {
                    *error = open_path(path, edit).err();
                }
            })
        }
        Entry::Core | Entry::SystemProxy | Entry::TunMode => unreachable!(),
    }
}

fn setting_row(ui: &mut Ui, entry: Entry, control: impl FnOnce(&mut Ui)) -> Rect {
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let mut row = ui.new_child(
        UiBuilder::new()
            .id_salt(entry)
            .max_rect(rect.with_min_x(rect.left() + 2.0))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.add(Label::new(entry.title()).truncate().selectable(false));
    row.with_layout(Layout::right_to_left(Align::Center), control);
    rect
}

fn theme_picker(ui: &mut Ui, colors: Palette, settings: &mut Settings) {
    widgets::centered_choice(
        ui,
        Entry::Theme.title(),
        settings.theme.label(),
        SELECT_WIDTH,
        colors,
        |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.spacing_mut().button_padding.x = 12.0;
            for theme in Theme::ALL {
                let selected = settings.theme == theme;
                let tint = if selected { colors.text } else { colors.muted };
                let response = ui.add(
                    Button::new(RichText::new(theme.label()).color(tint))
                        .min_size(Vec2::new(ui.available_width(), 28.0))
                        .frame_when_inactive(false)
                        .corner_radius(8)
                        .fill(colors.raised)
                        .stroke(Stroke::NONE),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        ui.is_enabled(),
                        selected,
                        theme.label(),
                    )
                });
                if response.clicked() {
                    settings.theme = theme;
                    ui.close();
                }
            }
        },
    );
}

fn proxy_mode_card(
    ui: &mut Ui,
    colors: Palette,
    data: &BackendState,
    backend: &dyn BackendClient,
    error: &mut Option<String>,
) -> (Rect, Rect) {
    let running = matches!(data.core, CoreStatus::Running);
    let busy = data.system_proxy.changing || data.tun_changing;
    let proxy_enabled = running && desktop::SUPPORTED && !busy;
    let tun_ready = data.tun_enabled.value.is_some() && data.tun_enabled.error.is_none();
    let tun_enabled = running && tun_ready && !busy;
    let proxy_active = running && data.system_proxy.active;
    let tun_active = running && data.tun_enabled.value.unwrap_or(false);

    let proxy_subtitle = if data.system_proxy.changing {
        i18n::get("bclash.core.proxy_switching")
    } else if proxy_active {
        data.system_proxy
            .address
            .as_deref()
            .unwrap_or(i18n::get("bclash.core.proxy_on"))
    } else {
        i18n::get("bclash.core.proxy_off")
    };
    let tun_subtitle = if data.tun_changing {
        i18n::get("bclash.core.proxy_switching")
    } else if tun_active {
        i18n::get("bclash.core.proxy_on")
    } else {
        i18n::get("bclash.core.proxy_off")
    };

    let gap = 8.0;
    let width = ((ui.available_width() - gap) * 0.5).max(0.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;

        let proxy_response = ui
            .add_enabled_ui(proxy_enabled, |ui| {
                widgets::mode_button(
                    ui,
                    proxy_active,
                    i18n::get("bclash.core.system_proxy"),
                    proxy_subtitle,
                    width,
                    MODE_BUTTON_HEIGHT,
                    colors,
                )
            })
            .inner;
        let proxy_rect = proxy_response.rect;
        if !proxy_enabled {
            let hint = if !desktop::SUPPORTED {
                i18n::get("bclash.core.system_proxy_windows_only")
            } else if busy {
                i18n::get("bclash.core.system_proxy_switching")
            } else {
                i18n::get("bclash.core.proxy_wait_core")
            };
            proxy_response.on_disabled_hover_text(hint);
        } else {
            let clicked = proxy_response.clicked();
            if proxy_active && let Some(address) = &data.system_proxy.address {
                proxy_response
                    .on_hover_text(i18n::format("bclash.core.system_proxy_active", &[address]));
            }
            if clicked {
                *error = (!backend.send(Command::SetSystemProxy(!proxy_active)))
                    .then(|| i18n::get("bclash.core.busy").to_owned());
            }
        }

        let tun_response = ui
            .add_enabled_ui(tun_enabled, |ui| {
                widgets::mode_button(
                    ui,
                    tun_active,
                    i18n::get("bclash.core.tun"),
                    tun_subtitle,
                    width,
                    MODE_BUTTON_HEIGHT,
                    colors,
                )
            })
            .inner;
        let tun_rect = tun_response.rect;
        if !tun_enabled {
            let hint = if busy {
                i18n::get("bclash.core.tun_switching")
            } else if running {
                data.tun_enabled
                    .error
                    .as_deref()
                    .unwrap_or(i18n::get("bclash.core.proxy_wait_core"))
            } else {
                i18n::get("bclash.core.proxy_wait_core")
            };
            tun_response.on_disabled_hover_text(hint);
        } else if tun_response.clicked() {
            *error = (!backend.send(Command::SetTun(!tun_active)))
                .then(|| i18n::get("bclash.core.busy").to_owned());
        }

        (proxy_rect, tun_rect)
    })
    .inner
}

fn core_card(
    ui: &mut Ui,
    colors: Palette,
    data: &BackendState,
    backend: &dyn BackendClient,
    error: &mut Option<String>,
) -> Rect {
    colors
        .card(14)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                Icon::Core.paint(ui, rect.center(), 13.0, colors.muted);
                ui.label(RichText::new("mihomo").size(14.5));
                if let Some(version) = &data.version.value {
                    ui.label(theme::digits(&version.version, 14.0, colors.muted));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    status(ui, colors, data)
                });
            });
            stage(ui, colors, data);
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                let installed = backend
                    .paths()
                    .binary()
                    .metadata()
                    .is_ok_and(|info| info.is_file() && info.len() > 0);
                let action = match data.core {
                    CoreStatus::Starting | CoreStatus::Running => {
                        if ui.button(i18n::get("bclash.core.restart")).clicked() {
                            Some(Command::Start)
                        } else if ui.button(i18n::get("bclash.core.stop")).clicked() {
                            Some(Command::Stop)
                        } else {
                            None
                        }
                    }
                    CoreStatus::Failed(_) | CoreStatus::Stopped => {
                        if installed {
                            let label = if matches!(data.core, CoreStatus::Stopped) {
                                i18n::get("bclash.core.start")
                            } else {
                                i18n::get("bclash.core.retry")
                            };
                            if ui
                                .add(
                                    Button::new(RichText::new(label).color(colors.accent_text))
                                        .fill(colors.selected),
                                )
                                .clicked()
                            {
                                Some(Command::Start)
                            } else if ui.button(i18n::get("bclash.core.redownload")).clicked() {
                                Some(Command::Download)
                            } else {
                                None
                            }
                        } else if ui
                            .add(
                                Button::new(
                                    RichText::new(i18n::get("bclash.core.download"))
                                        .color(colors.accent_text),
                                )
                                .fill(colors.selected),
                            )
                            .clicked()
                        {
                            Some(Command::Download)
                        } else {
                            None
                        }
                    }
                    CoreStatus::Preparing
                    | CoreStatus::Downloading { .. }
                    | CoreStatus::Extras { .. } => ui
                        .button(i18n::get("bclash.core.cancel"))
                        .clicked()
                        .then_some(Command::Stop),
                    CoreStatus::Stopping => None,
                };
                if let Some(action) = action {
                    *error =
                        (!backend.send(action)).then(|| i18n::get("bclash.core.busy").to_owned());
                }
                if matches!(data.core, CoreStatus::Starting | CoreStatus::Running) {
                    ui.add_enabled(false, Button::new(i18n::get("bclash.core.download")))
                        .on_disabled_hover_text(i18n::get("bclash.core.download_hint"));
                }
            });
        })
        .response
        .rect
}

pub fn status(ui: &mut Ui, colors: Palette, data: &BackendState) {
    let (label, tint) = match &data.core {
        CoreStatus::Starting | CoreStatus::Running if data.version.error.is_some() => {
            (i18n::get("bclash.core.status.controller"), colors.orange)
        }
        CoreStatus::Preparing => (i18n::get("bclash.core.status.preparing"), colors.muted),
        CoreStatus::Downloading { .. } => (
            i18n::get("bclash.core.status.downloading"),
            colors.accent_text,
        ),
        CoreStatus::Extras { .. } => (i18n::get("bclash.core.status.extras"), colors.accent_text),
        CoreStatus::Starting => (i18n::get("bclash.core.status.starting"), colors.accent_text),
        CoreStatus::Stopping => (i18n::get("bclash.core.status.stopping"), colors.muted),
        CoreStatus::Stopped => (i18n::get("bclash.core.status.stopped"), colors.muted),
        CoreStatus::Failed(_) => (i18n::get("bclash.core.status.failed"), colors.red),
        CoreStatus::Running => (i18n::get("bclash.core.status.running"), colors.green),
    };
    let hover = match &data.core {
        CoreStatus::Failed(error) => error,
        _ => data
            .version
            .error
            .as_deref()
            .or(data.endpoint.as_deref())
            .unwrap_or(label),
    };
    ui.horizontal(|ui| {
        ui.add_space(7.0);
        let (dot, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 3.0, tint);
        ui.add(
            Label::new(RichText::new(label).size(11.0).color(colors.muted))
                .truncate()
                .show_tooltip_when_elided(false),
        )
        .on_hover_text(hover);
    });
}

pub fn welcome(ui: &mut Ui, colors: Palette, data: &BackendState) -> bool {
    colors
        .card(16)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let icon = if matches!(
                    data.core,
                    CoreStatus::Downloading { .. } | CoreStatus::Extras { .. }
                ) {
                    Icon::Download
                } else {
                    Icon::Options
                };
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                ui.painter().rect_filled(rect, 8.0, colors.selected);
                icon.paint(ui, rect.center(), 16.0, colors.accent_text);
                ui.label(
                    RichText::new(i18n::get("bclash.core.welcome_title"))
                        .size(15.0)
                        .strong(),
                );
            });
            ui.add_space(4.0);
            stage(ui, colors, data);
            ui.add_space(4.0);
            ui.button(i18n::get("bclash.core.welcome_action")).clicked()
        })
        .inner
}

fn stage(ui: &mut Ui, colors: Palette, data: &BackendState) {
    let hint = match &data.core {
        CoreStatus::Preparing => i18n::get("bclash.core.stage.preparing"),
        CoreStatus::Downloading { received, total } => {
            if *total == 0 {
                ui.label(RichText::new(i18n::get("bclash.core.stage.release")).color(colors.muted));
            } else {
                let fraction = *received as f32 / *total as f32;
                ui.add(
                    ProgressBar::new(fraction)
                        .fill(colors.accent_text)
                        .show_percentage(),
                );
                let text = if received == total {
                    i18n::get("bclash.core.stage.verifying")
                } else {
                    i18n::get("bclash.core.stage.downloading")
                };
                ui.label(RichText::new(text).color(colors.muted));
            }
            return;
        }
        CoreStatus::Extras {
            label,
            index,
            count,
            received,
            total,
        } => {
            let files = (*count).max(1) as f32;
            let current = if *total > 0 {
                *received as f32 / *total as f32
            } else {
                0.0
            };
            let fraction = ((*index as f32 - 1.0) + current) / files;
            ui.add(
                ProgressBar::new(fraction.clamp(0.0, 1.0))
                    .fill(colors.accent_text)
                    .show_percentage(),
            );
            ui.label(
                RichText::new(i18n::format(
                    "bclash.core.stage.extras",
                    &[label, index, count],
                ))
                .color(colors.muted),
            );
            return;
        }
        CoreStatus::Starting => i18n::get("bclash.core.stage.waiting"),
        CoreStatus::Running => i18n::get("bclash.core.stage.running"),
        CoreStatus::Stopping => i18n::get("bclash.core.stage.stopping"),
        CoreStatus::Stopped => i18n::get("bclash.core.stage.stopped"),
        CoreStatus::Failed(error) => {
            ui.label(RichText::new(error).color(colors.red));
            return;
        }
    };
    if let Some(error) = &data.version.error {
        ui.label(RichText::new(error).color(colors.orange));
    } else {
        ui.label(RichText::new(hint).color(colors.muted));
    }
}

fn file_control(ui: &mut Ui, colors: Palette, path: &Path, edit: bool) -> bool {
    let label = if edit {
        i18n::get("bclash.options.file_edit")
    } else {
        i18n::get("bclash.options.file_open")
    };
    let icon = if edit { Icon::External } else { Icon::Folder };
    let mut text = egui::text::LayoutJob::default();
    text.append(
        &icon.glyph().to_string(),
        0.0,
        egui::TextFormat::simple(Icon::font(10.0), colors.muted),
    );
    text.append(
        label,
        5.0,
        egui::TextFormat::simple(egui::FontId::proportional(13.0), colors.secondary),
    );
    let clicked = ui.button(text).clicked();
    let display = path.to_string_lossy();
    ui.add(
        Label::new(
            RichText::new(display.as_ref())
                .size(12.0)
                .color(colors.muted),
        )
        .truncate()
        .show_tooltip_when_elided(false),
    )
    .on_hover_text(display.as_ref());
    clicked
}

fn open_path(path: &Path, edit: bool) -> Result<(), String> {
    if !path.exists() {
        return Err(i18n::get("bclash.options.file_missing").to_owned());
    }
    if edit {
        edit_config(path).map_err(|_| i18n::get("bclash.options.file_edit_failed").to_owned())
    } else {
        open::that_detached(path)
            .map_err(|_| i18n::get("bclash.options.file_open_failed").to_owned())
    }
}

fn edit_config(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    return open::that_detached(path).or_else(|_| {
        std::process::Command::new("notepad.exe")
            .arg(path)
            .spawn()
            .map(|_| ())
    });
    #[cfg(not(windows))]
    open::that_detached(path)
}

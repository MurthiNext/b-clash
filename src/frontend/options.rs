use std::{io, path::Path};

use eframe::egui::{
    self, Align, Button, Frame, Label, Layout, Margin, ProgressBar, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2,
};

use crate::{
    backend::{Command, Paths, ReleasesRequest},
    desktop,
    domain::{BackendState, CoreStatus, KernelRelease},
    settings::{CloseBehavior, GithubProxy, IpPuritySite, Preferences, Settings, Theme},
    t,
};

use super::{
    BackendClient, color_picker,
    theme::{self, Palette},
    widgets::{self, Icon, Transition},
};

const ROW_HEIGHT: f32 = 40.0;
const MODE_BUTTON_HEIGHT: f32 = ROW_HEIGHT * 2.0;
const RELEASE_ROW_HEIGHT: f32 = 36.0;
const RELEASE_VISIBLE_ROWS: f32 = 5.0;
const RELEASE_ACTION_WIDTH: f32 = 54.0;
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
            Self::General => t!("bclash.options.section.general"),
            Self::Appearance => t!("bclash.options.section.appearance"),
            Self::Window => t!("bclash.options.section.window"),
            Self::Core => t!("bclash.options.section.core"),
            Self::Files => t!("bclash.options.section.files"),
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
            Self::Autostart => t!("bclash.options.entry.autostart"),
            Self::SilentStart => t!("bclash.options.entry.silent_start"),
            Self::CloseBehavior => t!("bclash.options.entry.close_behavior"),
            Self::AutoElevate => t!("bclash.options.entry.auto_elevate"),
            Self::GithubProxy => t!("bclash.options.entry.github_proxy"),
            Self::IpPuritySite => t!("bclash.options.entry.ip_purity_site"),
            Self::ShowIpPurity => t!("bclash.options.entry.show_ip_purity"),
            Self::Accent => t!("bclash.options.entry.accent"),
            Self::Zoom => t!("bclash.options.entry.zoom"),
            Self::Theme => t!("bclash.options.entry.theme"),
            Self::RememberSize => t!("bclash.options.entry.remember_size"),
            Self::SystemFrame => t!("bclash.options.entry.system_frame"),
            Self::Core => t!("bclash.options.entry.core"),
            Self::SystemProxy => t!("bclash.options.entry.system_proxy"),
            Self::TunMode => t!("bclash.options.entry.tun"),
            Self::Config => t!("bclash.options.entry.config"),
            Self::ConfigDirectory => t!("bclash.options.entry.config_dir"),
            Self::WorkDirectory => t!("bclash.options.entry.work_dir"),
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
                "重启 启动 停止 重试 取消 版本 加载配置 控制器 下载 更新 内核 github geo geosite geoip asn mmdb 补齐 额外 文件 release prerelease 预发布 切换 版本列表"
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
    #[cfg_attr(windows, serde(skip))]
    requested_releases_page: u32,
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
            requested_releases_page,
            error,
            general,
            ..
        } = self;
        scroll.id_salt(*section).show(ui, |ui| {
            transition.show(ui, |ui| {
                if *section == Section::Core {
                    let rect = core_card(
                        ui,
                        colors,
                        data,
                        backend,
                        &mut preferences.values.show_prerelease,
                        requested_releases_page,
                        error,
                    );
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
                                t!("bclash.core.healthcheck_on_start"),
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
                            widgets::caption(ui, t!("bclash.options.windows_only"), colors);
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
            t!("bclash.options.search"),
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
                    (t!("bclash.options.rail_app"), &Section::ALL[..3]),
                    ("mihomo", &Section::ALL[3..]),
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
            ui.label(RichText::new(t!("bclash.common.no_matches")).color(colors.muted));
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
                        general.error = Some(t!("bclash.options.autostart_failed", error));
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
                        general.error = Some(t!("bclash.options.autostart_failed", error));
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
        t!("bclash.core.proxy_switching")
    } else if proxy_active {
        data.system_proxy
            .address
            .as_deref()
            .unwrap_or(t!("bclash.core.proxy_on"))
    } else {
        t!("bclash.core.proxy_off")
    };
    let tun_subtitle = if data.tun_changing {
        t!("bclash.core.proxy_switching")
    } else if tun_active {
        t!("bclash.core.proxy_on")
    } else {
        t!("bclash.core.proxy_off")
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
                    t!("bclash.options.entry.system_proxy"),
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
                t!("bclash.core.system_proxy_windows_only")
            } else if busy {
                t!("bclash.core.proxy_switching")
            } else {
                t!("bclash.core.proxy_wait_core")
            };
            proxy_response.on_disabled_hover_text(hint);
        } else {
            let clicked = proxy_response.clicked();
            if proxy_active && let Some(address) = &data.system_proxy.address {
                proxy_response.on_hover_text(t!("bclash.core.system_proxy_active", address));
            }
            if clicked {
                *error = (!backend.send(Command::SetSystemProxy(!proxy_active)))
                    .then(|| t!("bclash.core.busy").to_owned());
            }
        }

        let tun_response = ui
            .add_enabled_ui(tun_enabled, |ui| {
                widgets::mode_button(
                    ui,
                    tun_active,
                    t!("bclash.options.entry.tun"),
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
                t!("bclash.core.proxy_switching")
            } else if running {
                data.tun_enabled
                    .error
                    .as_deref()
                    .unwrap_or(t!("bclash.core.proxy_wait_core"))
            } else {
                t!("bclash.core.proxy_wait_core")
            };
            tun_response.on_disabled_hover_text(hint);
        } else if tun_response.clicked() {
            *error = (!backend.send(Command::SetTun(!tun_active)))
                .then(|| t!("bclash.core.busy").to_owned());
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
    show_prerelease: &mut bool,
    requested_releases_page: &mut u32,
    error: &mut Option<String>,
) -> Rect {
    let installed = backend
        .paths()
        .binary()
        .metadata()
        .is_ok_and(|info| info.is_file() && info.len() > 0);
    let current_version = data
        .version
        .value
        .as_ref()
        .map(|version| version.version.as_str())
        .or(data.installed_version.as_deref());

    colors
        .card(14)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                Icon::Core.paint(ui, rect.center(), 13.0, colors.muted);
                ui.label(RichText::new("mihomo").size(14.5));
                if let Some(version) = current_version {
                    ui.label(theme::digits(version, 14.0, colors.muted));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    status(ui, colors, data)
                });
            });

            ui.add_space(4.0);
            let controls_width = 28.0 * 2.0 + 4.0;
            let stage_width = (ui.available_width() - controls_width - 10.0).max(80.0);
            let has_progress =
                data.kernel_download.is_some() || matches!(data.core, CoreStatus::Extras { .. });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if has_progress {
                    ui.allocate_ui_with_layout(
                        Vec2::new(stage_width, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| stage(ui, colors, data),
                    );
                } else {
                    ui.allocate_ui_with_layout(
                        Vec2::new(stage_width, 28.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                            stage(ui, colors, data);
                        },
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if let Some(action) = core_control_icons(ui, colors, &data.core, installed) {
                        *error = (!backend.send(action)).then(|| t!("bclash.core.busy").to_owned());
                    }
                });
            });

            ui.add_space(10.0);
            let divider_width = ui.available_width();
            let (divider_rect, _) =
                ui.allocate_exact_size(Vec2::new(divider_width, 1.0), Sense::hover());
            ui.painter().hline(
                divider_rect.x_range(),
                divider_rect.center().y,
                Stroke::new(1.0_f32, colors.line),
            );
            ui.add_space(8.0);

            core_releases_section(
                ui,
                colors,
                data,
                backend,
                installed,
                current_version,
                show_prerelease,
                requested_releases_page,
                error,
            );
        })
        .response
        .rect
}

fn core_control_icons(
    ui: &mut Ui,
    colors: Palette,
    core: &CoreStatus,
    installed: bool,
) -> Option<Command> {
    let mut action = None;

    let (power_icon, power_enabled, power_idle, power_hover, power_tip, power_cmd) = match core {
        CoreStatus::Starting | CoreStatus::Running => (
            Icon::PowerOff,
            true,
            colors.green,
            colors.red,
            t!("bclash.core.stop_kernel"),
            Some(Command::Stop),
        ),
        CoreStatus::Stopped | CoreStatus::Failed(_) if installed => (
            Icon::PowerOff,
            true,
            colors.muted,
            colors.accent_text,
            if matches!(core, CoreStatus::Stopped) {
                t!("bclash.core.start_kernel")
            } else {
                t!("bclash.core.retry")
            },
            Some(Command::Start),
        ),
        CoreStatus::Stopped | CoreStatus::Failed(_) => (
            Icon::PowerOff,
            false,
            colors.muted,
            colors.muted,
            t!("bclash.core.install_first_hint"),
            None,
        ),
        CoreStatus::Preparing | CoreStatus::Extras { .. } => (
            Icon::Close,
            true,
            colors.secondary,
            colors.red,
            t!("bclash.core.cancel"),
            Some(Command::Stop),
        ),
        CoreStatus::Stopping => (
            Icon::PowerOff,
            false,
            colors.muted,
            colors.muted,
            t!("bclash.core.status.stopping"),
            None,
        ),
    };
    let power_response = ui
        .add_enabled_ui(power_enabled, |ui| {
            widgets::icon_button(
                ui,
                power_icon,
                power_tip,
                28.0,
                12.0,
                [power_idle, power_hover],
                colors,
            )
        })
        .inner;
    if power_enabled {
        if power_response.on_hover_text(power_tip).clicked() {
            action = power_cmd;
        }
    } else {
        power_response.on_disabled_hover_text(power_tip);
    }

    let can_restart = matches!(core, CoreStatus::Starting | CoreStatus::Running);
    let restart_tip = if can_restart {
        t!("bclash.core.restart")
    } else {
        t!("bclash.core.restart_hint")
    };
    let restart_response = ui
        .add_enabled_ui(can_restart, |ui| {
            widgets::icon_button(
                ui,
                Icon::Refresh,
                restart_tip,
                28.0,
                11.5,
                [colors.secondary, colors.text],
                colors,
            )
        })
        .inner;
    if can_restart {
        if restart_response.on_hover_text(restart_tip).clicked() {
            action = Some(Command::Start);
        }
    } else {
        restart_response.on_disabled_hover_text(restart_tip);
    }

    action
}

#[expect(clippy::too_many_arguments)]
fn core_releases_section(
    ui: &mut Ui,
    colors: Palette,
    data: &BackendState,
    backend: &dyn BackendClient,
    installed: bool,
    current_version: Option<&str>,
    show_prerelease: &mut bool,
    requested_releases_page: &mut u32,
    error: &mut Option<String>,
) {
    let releases = &data.releases;
    if !releases.loaded
        && !releases.loading
        && releases.error.is_none()
        && *requested_releases_page == 0
        && backend.send(Command::FetchReleases(ReleasesRequest::Initial))
    {
        *requested_releases_page = 1;
    }

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            RichText::new(t!("bclash.core.releases.title"))
                .size(12.0)
                .color(colors.muted),
        );
        if releases.loading {
            ui.add(egui::Spinner::new().size(12.0).color(colors.accent_text));
        } else {
            let tip = t!("bclash.core.releases.refresh");
            let refresh = widgets::icon_button(
                ui,
                Icon::Refresh,
                tip,
                22.0,
                10.0,
                [colors.muted, colors.text],
                colors,
            );
            if refresh.on_hover_text(tip).clicked() {
                *requested_releases_page = 1;
                *error = (!backend.send(Command::FetchReleases(ReleasesRequest::Refresh)))
                    .then(|| t!("bclash.core.busy").to_owned());
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            widgets::compact_toggle(
                ui,
                show_prerelease,
                t!("bclash.core.releases.show_prerelease"),
                colors,
            );
            ui.label(
                RichText::new(t!("bclash.core.releases.show_prerelease"))
                    .size(12.0)
                    .color(colors.muted),
            );
        });
    });

    ui.add_space(6.0);

    let visible: Vec<&KernelRelease> = releases
        .items
        .iter()
        .filter(|release| *show_prerelease || !release.prerelease)
        .collect();
    let list_height = RELEASE_VISIBLE_ROWS * RELEASE_ROW_HEIGHT;
    let core_busy = data.kernel_download.is_some()
        || matches!(
            data.core,
            CoreStatus::Preparing | CoreStatus::Extras { .. } | CoreStatus::Stopping
        );

    Frame::new()
        .fill(colors.panel)
        .stroke(Stroke::new(1.0_f32, colors.line))
        .corner_radius(8)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if visible.is_empty() {
                let (box_rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), list_height),
                    Sense::hover(),
                );
                if releases.loading {
                    let text = t!("bclash.common.loading");
                    let galley = ui.painter().layout_no_wrap(
                        text.to_owned(),
                        egui::FontId::proportional(12.5),
                        colors.muted,
                    );
                    let spinner_size = 13.0;
                    let gap = 7.0;
                    let total_width = spinner_size + gap + galley.size().x;
                    let content_rect = Rect::from_center_size(
                        box_rect.center(),
                        Vec2::new(total_width.min(box_rect.width()), 20.0),
                    );
                    let mut row = ui.new_child(
                        UiBuilder::new()
                            .max_rect(content_rect)
                            .layout(Layout::left_to_right(Align::Center)),
                    );
                    row.spacing_mut().item_spacing.x = gap;
                    row.add(
                        egui::Spinner::new()
                            .size(spinner_size)
                            .color(colors.accent_text),
                    );
                    row.add(
                        Label::new(RichText::new(text).size(12.5).color(colors.muted))
                            .selectable(false),
                    );
                } else if let Some(load_error) = &releases.error {
                    let content_rect = Rect::from_center_size(
                        box_rect.center(),
                        Vec2::new((box_rect.width() - 32.0).max(80.0), 54.0),
                    );
                    let mut column = ui.new_child(
                        UiBuilder::new()
                            .max_rect(content_rect)
                            .layout(Layout::top_down(Align::Center)),
                    );
                    column.spacing_mut().item_spacing.y = 8.0;
                    column.label(RichText::new(load_error).size(12.0).color(colors.red));
                    if column.button(t!("bclash.core.retry")).clicked() {
                        *requested_releases_page = 1;
                        *error = (!backend.send(Command::FetchReleases(ReleasesRequest::Refresh)))
                            .then(|| t!("bclash.core.busy").to_owned());
                    }
                } else {
                    ui.painter().text(
                        box_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        t!("bclash.core.releases.empty"),
                        egui::FontId::proportional(12.5),
                        colors.muted,
                    );
                }
                return;
            }

            let scroll = egui::ScrollArea::vertical()
                .id_salt("core-releases")
                .min_scrolled_height(list_height)
                .max_height(list_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let has_footer = releases.loading || releases.error.is_some();
                    for (index, release) in visible.iter().enumerate() {
                        let is_current = current_version.is_some_and(|current| {
                            current == release.version || current == release.tag
                        });
                        let download_state = data
                            .kernel_download
                            .as_ref()
                            .filter(|download| download.version == release.version)
                            .map(|download| {
                                if download.total > 0 && download.received >= download.total {
                                    RowDownloadState::Installing
                                } else {
                                    RowDownloadState::Downloading
                                }
                            });
                        if let Some(action) = release_row(
                            ui,
                            colors,
                            release,
                            is_current,
                            download_state,
                            installed,
                            core_busy,
                        ) {
                            let command = match action {
                                ReleaseAction::Switch(target) => Command::SwitchKernel(target),
                                ReleaseAction::Cancel => Command::CancelDownload,
                            };
                            *error =
                                (!backend.send(command)).then(|| t!("bclash.core.busy").to_owned());
                        }
                        if index + 1 < visible.len() || has_footer {
                            let y = ui.cursor().top();
                            let rect = ui.max_rect();
                            ui.painter().hline(
                                (rect.left() + 10.0)..=(rect.right() - 10.0),
                                y,
                                Stroke::new(1.0_f32, colors.line),
                            );
                        }
                    }

                    if releases.loading {
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), RELEASE_ROW_HEIGHT),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.add_space(12.0);
                                ui.add(egui::Spinner::new().size(12.0).color(colors.accent_text));
                                ui.label(
                                    RichText::new(t!("bclash.common.loading"))
                                        .size(12.0)
                                        .color(colors.muted),
                                );
                            },
                        );
                    } else if let Some(load_error) = &releases.error {
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), RELEASE_ROW_HEIGHT),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.add_space(12.0);
                                ui.add(
                                    Label::new(
                                        RichText::new(load_error).size(12.0).color(colors.red),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.add_space(10.0);
                                    if ui.button(t!("bclash.core.retry")).clicked() {
                                        *requested_releases_page = releases.next_page;
                                        *error = (!backend
                                            .send(Command::FetchReleases(ReleasesRequest::More)))
                                        .then(|| t!("bclash.core.busy").to_owned());
                                    }
                                });
                            },
                        );
                    }
                });

            let near_bottom = scroll.state.offset.y + scroll.inner_rect.height()
                >= scroll.content_size.y - RELEASE_ROW_HEIGHT * 1.5;
            let need_more_for_filter = visible.len() < RELEASE_VISIBLE_ROWS as usize;
            if releases.loaded
                && releases.has_more
                && !releases.loading
                && releases.error.is_none()
                && (near_bottom || need_more_for_filter)
                && *requested_releases_page < releases.next_page
                && backend.send(Command::FetchReleases(ReleasesRequest::More))
            {
                *requested_releases_page = releases.next_page;
            }
        });
}

#[derive(Clone, Copy)]
enum RowDownloadState {
    Downloading,
    Installing,
}

enum ReleaseAction {
    Switch(KernelRelease),
    Cancel,
}

fn release_row(
    ui: &mut Ui,
    colors: Palette,
    release: &KernelRelease,
    is_current: bool,
    download_state: Option<RowDownloadState>,
    installed: bool,
    core_busy: bool,
) -> Option<ReleaseAction> {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), RELEASE_ROW_HEIGHT),
        Sense::hover(),
    );
    let hover = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered() || ui.rect_contains_pointer(rect),
        0.14,
    );
    if is_current {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(3.0, 2.0)),
            6.0,
            colors.selected.gamma_multiply(0.35),
        );
    }
    if hover > 0.001 {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(3.0, 2.0)),
            6.0,
            colors.overlay.gamma_multiply(14.0 / 255.0 * hover),
        );
    }

    let mut action = None;
    let inner = rect.shrink2(Vec2::new(10.0, 0.0));
    let mut row = ui.new_child(
        UiBuilder::new()
            .id_salt((&release.tag, &release.asset_name))
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 8.0;

    let display_version = release
        .commit
        .as_deref()
        .and_then(|hash| {
            release
                .version
                .strip_suffix(hash)
                .and_then(|prefix| prefix.strip_suffix('-'))
                .filter(|prefix| !prefix.is_empty())
        })
        .unwrap_or(release.version.as_str());
    let version_text = if is_current {
        RichText::new(display_version).size(13.0).color(colors.text)
    } else {
        RichText::new(display_version)
            .size(13.0)
            .color(colors.secondary)
    };
    row.add(Label::new(version_text).truncate().selectable(false));
    if let Some(commit) = &release.commit {
        widgets::code_pill(&mut row, commit, colors.raised, colors.muted);
    }
    if release.prerelease {
        widgets::tag_pill(
            &mut row,
            "Pre-Release",
            colors.orange.gamma_multiply(0.18),
            colors.orange,
        );
    }

    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        match download_state {
            Some(RowDownloadState::Downloading) => {
                let button = ui.add(
                    Button::new(
                        RichText::new(t!("bclash.core.cancel"))
                            .size(12.0)
                            .color(colors.red),
                    )
                    .min_size(Vec2::new(RELEASE_ACTION_WIDTH, 22.0))
                    .corner_radius(6),
                );
                if button.clicked() {
                    action = Some(ReleaseAction::Cancel);
                }
            }
            Some(RowDownloadState::Installing) => {
                let (slot, _) =
                    ui.allocate_exact_size(Vec2::new(RELEASE_ACTION_WIDTH, 22.0), Sense::hover());
                ui.painter().text(
                    slot.center(),
                    egui::Align2::CENTER_CENTER,
                    t!("bclash.core.releases.switching"),
                    egui::FontId::proportional(12.0),
                    colors.accent_text,
                );
            }
            None if is_current => {
                let (slot, _) =
                    ui.allocate_exact_size(Vec2::new(RELEASE_ACTION_WIDTH, 22.0), Sense::hover());
                ui.painter().text(
                    slot.center(),
                    egui::Align2::CENTER_CENTER,
                    t!("bclash.core.releases.current"),
                    egui::FontId::proportional(12.0),
                    colors.accent_text,
                );
            }
            None => {
                let label = if installed {
                    t!("bclash.core.releases.switch")
                } else {
                    t!("bclash.core.releases.install")
                };
                let button = ui.add_enabled(
                    !core_busy,
                    Button::new(RichText::new(label).size(12.0).color(colors.secondary))
                        .min_size(Vec2::new(RELEASE_ACTION_WIDTH, 22.0))
                        .corner_radius(6),
                );
                if core_busy {
                    button.on_disabled_hover_text(t!("bclash.core.busy"));
                } else if button.clicked() {
                    action = Some(ReleaseAction::Switch(release.clone()));
                }
            }
        }
        if !release.published_at.is_empty() {
            ui.label(
                RichText::new(&release.published_at)
                    .size(11.5)
                    .color(colors.muted),
            );
        }
    });

    action
}

pub fn status(ui: &mut Ui, colors: Palette, data: &BackendState) {
    let (label, tint) = match &data.core {
        CoreStatus::Starting | CoreStatus::Running if data.version.error.is_some() => {
            (t!("bclash.core.status.controller"), colors.orange)
        }
        CoreStatus::Preparing => (t!("bclash.core.status.preparing"), colors.muted),
        CoreStatus::Extras { .. } => (t!("bclash.core.status.extras"), colors.accent_text),
        CoreStatus::Starting => (t!("bclash.core.start_kernel"), colors.accent_text),
        CoreStatus::Stopping => (t!("bclash.core.status.stopping"), colors.muted),
        CoreStatus::Running => (t!("bclash.core.status.running"), colors.green),
        CoreStatus::Stopped | CoreStatus::Failed(_) if data.kernel_download.is_some() => {
            (t!("bclash.core.status.downloading"), colors.accent_text)
        }
        CoreStatus::Stopped => (t!("bclash.core.status.stopped"), colors.muted),
        CoreStatus::Failed(_) => (t!("bclash.core.status.failed"), colors.red),
    };
    let hover = match &data.core {
        CoreStatus::Failed(error) if data.kernel_download.is_none() => error,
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
                let icon = if data.kernel_download.is_some()
                    || matches!(data.core, CoreStatus::Extras { .. })
                {
                    Icon::Download
                } else {
                    Icon::Options
                };
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                ui.painter().rect_filled(rect, 8.0, colors.selected);
                icon.paint(ui, rect.center(), 16.0, colors.accent_text);
                ui.label(
                    RichText::new(t!("bclash.options.entry.core"))
                        .size(15.0)
                        .strong(),
                );
            });
            ui.add_space(4.0);
            stage(ui, colors, data);
            ui.add_space(4.0);
            ui.button(t!("bclash.core.welcome_action")).clicked()
        })
        .inner
}

fn stage(ui: &mut Ui, colors: Palette, data: &BackendState) {
    if let Some(download) = &data.kernel_download {
        let fraction = if download.total > 0 {
            (download.received as f32 / download.total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        ui.add(
            ProgressBar::new(fraction)
                .fill(colors.accent_text)
                .show_percentage(),
        );
        let text = if download.total > 0 && download.received >= download.total {
            t!("bclash.core.stage.verifying").to_owned()
        } else if matches!(data.core, CoreStatus::Starting | CoreStatus::Running) {
            t!("bclash.core.stage.downloading_restart", download.version)
        } else {
            t!("bclash.core.stage.downloading", download.version)
        };
        ui.label(RichText::new(text).color(colors.muted));
        return;
    }

    let hint = match &data.core {
        CoreStatus::Preparing => t!("bclash.core.stage.preparing"),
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
                RichText::new(t!("bclash.core.stage.extras", label, index, count))
                    .color(colors.muted),
            );
            return;
        }
        CoreStatus::Starting => t!("bclash.core.stage.waiting"),
        CoreStatus::Running => t!("bclash.core.stage.running"),
        CoreStatus::Stopping => t!("bclash.core.stage.stopping"),
        CoreStatus::Stopped => t!("bclash.core.stage.stopped"),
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
        t!("bclash.options.file_edit")
    } else {
        t!("bclash.options.file_open")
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
        return Err(t!("bclash.options.file_missing").to_owned());
    }
    let result = if edit {
        edit_config(path)
    } else {
        open::that_detached(path)
    };
    result.map_err(|_| t!("bclash.options.file_open_failed").to_owned())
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

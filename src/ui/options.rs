use std::{io, path::Path};

use eframe::egui::{
    self, Align, Button, Color32, Label, Layout, Margin, ProgressBar, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};

use crate::{
    core::{Action, Managed},
    desktop,
    model::{CoreStatus, Dashboard},
    settings::{Accent, CloseBehavior, GithubProxy, Preferences, Settings, Theme},
};

use super::{
    theme::{self, Palette},
    widgets::{self, Icon, Transition},
};

const ROW_HEIGHT: f32 = 40.0;
const SELECT_WIDTH: f32 = 180.0;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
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
            Self::General => "通用",
            Self::Appearance => "外观",
            Self::Window => "窗口",
            Self::Core => "内核",
            Self::Files => "文件",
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
            ],
            Self::Appearance => &[Entry::Theme, Entry::Accent, Entry::Zoom],
            Self::Window => &[Entry::RememberSize, Entry::SystemFrame],
            Self::Core => &[Entry::Core],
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
    Accent,
    Zoom,
    Theme,
    RememberSize,
    SystemFrame,
    Core,
    Config,
    ConfigDirectory,
    WorkDirectory,
}

impl Entry {
    fn title(self) -> &'static str {
        match self {
            Self::Autostart => "随系统启动",
            Self::SilentStart => "静默启动",
            Self::CloseBehavior => "关闭后行为",
            Self::AutoElevate => "自提权至管理员",
            Self::GithubProxy => "GitHub 代理加速",
            Self::Accent => "主题色",
            Self::Zoom => "界面缩放",
            Self::Theme => "主题",
            Self::RememberSize => "记住窗口大小",
            Self::SystemFrame => "使用系统窗口边框",
            Self::Core => "mihomo 内核",
            Self::Config => "mihomo 配置文件",
            Self::ConfigDirectory => "配置目录",
            Self::WorkDirectory => "内核工作目录",
        }
    }

    fn keywords(self) -> &'static str {
        match self {
            Self::Autostart => "登录 开机 自启",
            Self::SilentStart => "托盘 后台 隐藏",
            Self::CloseBehavior => "退出 托盘",
            Self::AutoElevate => "tun uac 提权 权限",
            Self::GithubProxy => "下载 加速 镜像 代理 github gh-proxy githubproxy releases raw",
            Self::Accent => "颜色 强调色 调色板 恢复默认 accent",
            Self::Zoom => "比例 dpi scale zoom",
            Self::Theme => "简约 深色 浅色 iridium dark light",
            Self::RememberSize => "保存 尺寸 最大化",
            Self::SystemFrame => "标题栏 原生 关闭 最大化",
            Self::Core => {
                "重启 启动 停止 重试 取消 版本 加载配置 控制器 下载 更新 内核 github geo geosite geoip asn mmdb 补齐 额外 文件"
            }
            Self::Config => "config.yaml yaml 编辑",
            Self::ConfigDirectory => "配置文件夹 打开",
            Self::WorkDirectory => "工作文件夹 打开",
        }
    }
}

#[derive(Default)]
pub struct Options {
    section: Section,
    query: String,
    transition: Transition,
    reveal: Option<Reveal>,
    error: Option<String>,
    general: General,
}

#[derive(Default)]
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

    pub fn enter(&mut self, core: bool) {
        self.query.clear();
        self.reveal = None;
        self.transition = Transition::default();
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
        data: &Dashboard,
        managed: &Managed,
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
            ui.vertical(|ui| self.content(ui, colors, data, managed, preferences));
        });
    }

    fn content(
        &mut self,
        ui: &mut Ui,
        colors: Palette,
        data: &Dashboard,
        managed: &Managed,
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
                    let rect = core_card(ui, colors, data, managed, error);
                    highlight(ui, colors, reveal, Entry::Core, rect);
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
                                        managed,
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
                            widgets::caption(ui, "这些选项目前仅支持 Windows", colors);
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
        let search = widgets::search(ui, colors, &mut self.query, "搜索选项", width);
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
                    ("应用选项", &Section::ALL[..3]),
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
            ui.label(RichText::new("没有匹配的选项").color(colors.muted));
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
    managed: &Managed,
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
                        general.error = Some(format!("无法读取系统启动项（{error}）"));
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
                    Err(error) => general.error = Some(format!("无法更新系统启动项（{error}）")),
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
                200.0_f32.min(ui.available_width()),
                colors,
            )
            .show_ui(ui, |ui| {
                for proxy in GithubProxy::ALL {
                    ui.selectable_value(&mut settings.github_proxy, proxy, proxy.label());
                }
            });
        }),
        Entry::Accent => setting_row(ui, entry, |ui| {
            accent_picker(ui, colors, label, &mut settings.accent);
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
                    Entry::Config => (&managed.paths.config, true),
                    Entry::ConfigDirectory => (&managed.paths.config_dir, false),
                    _ => (&managed.paths.work, false),
                };
                if file_control(ui, colors, path, edit) {
                    *error = open_path(path, edit).err();
                }
            })
        }
        Entry::Core => unreachable!(),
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

fn accent_picker(ui: &mut Ui, colors: Palette, label: &str, accent: &mut Accent) {
    let [r, g, b] = accent.0;
    let mut color = Color32::from_rgb(r, g, b);
    let response = widgets::swatch(ui, label, color, colors);
    egui::Popup::from_toggle_button_response(&response)
        .gap(5.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if egui::color_picker::color_picker_color32(
                ui,
                &mut color,
                egui::color_picker::Alpha::Opaque,
            ) {
                accent.0 = [color.r(), color.g(), color.b()];
            }
            ui.horizontal(|ui| {
                if ui.button("复制色值").clicked() {
                    ui.ctx().copy_text(String::from(*accent));
                }
                if ui
                    .add_enabled(*accent != Accent::default(), Button::new("恢复默认"))
                    .clicked()
                {
                    *accent = Accent::default();
                }
            });
        });
    response.on_hover_text(format!("选择主题色 · {}", String::from(*accent)));
}

fn core_card(
    ui: &mut Ui,
    colors: Palette,
    data: &Dashboard,
    managed: &Managed,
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
                let installed = managed
                    .paths
                    .binary()
                    .metadata()
                    .is_ok_and(|info| info.is_file() && info.len() > 0);
                let action = match data.core {
                    CoreStatus::Starting | CoreStatus::Running => {
                        if ui.button("重启并加载配置").clicked() {
                            Some(Action::Start)
                        } else if ui.button("停止").clicked() {
                            Some(Action::Stop)
                        } else {
                            None
                        }
                    }
                    CoreStatus::Failed(_) | CoreStatus::Stopped => {
                        if installed {
                            let label = if matches!(data.core, CoreStatus::Stopped) {
                                "启动"
                            } else {
                                "重试"
                            };
                            if ui
                                .add(
                                    Button::new(RichText::new(label).color(colors.accent_text))
                                        .fill(colors.selected),
                                )
                                .clicked()
                            {
                                Some(Action::Start)
                            } else if ui.button("重新下载内核").clicked() {
                                Some(Action::Download)
                            } else {
                                None
                            }
                        } else if ui
                            .add(
                                Button::new(RichText::new("下载内核").color(colors.accent_text))
                                    .fill(colors.selected),
                            )
                            .clicked()
                        {
                            Some(Action::Download)
                        } else {
                            None
                        }
                    }
                    CoreStatus::Preparing
                    | CoreStatus::Downloading { .. }
                    | CoreStatus::Extras { .. } => {
                        ui.button("取消").clicked().then_some(Action::Stop)
                    }
                    CoreStatus::Stopping => None,
                };
                if let Some(action) = action {
                    *error = (!managed.request(action)).then(|| "正在处理内核操作".into());
                }
                if matches!(data.core, CoreStatus::Starting | CoreStatus::Running) {
                    ui.add_enabled(false, Button::new("下载内核"))
                        .on_disabled_hover_text("请先停止内核再下载");
                }
            });
        })
        .response
        .rect
}

pub fn status(ui: &mut Ui, colors: Palette, data: &Dashboard) {
    let (label, tint) = match &data.core {
        CoreStatus::Starting | CoreStatus::Running if data.version.error.is_some() => {
            ("控制器未连接", colors.orange)
        }
        CoreStatus::Preparing => ("准备内核", colors.muted),
        CoreStatus::Downloading { .. } => ("下载内核", colors.accent_text),
        CoreStatus::Extras { .. } => ("补齐额外文件", colors.accent_text),
        CoreStatus::Starting => ("启动内核", colors.accent_text),
        CoreStatus::Stopping => ("正在停止", colors.muted),
        CoreStatus::Stopped => ("内核已停止", colors.muted),
        CoreStatus::Failed(_) => ("内核不可用", colors.red),
        CoreStatus::Running => ("内核已连接", colors.green),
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

pub fn welcome(ui: &mut Ui, colors: Palette, data: &Dashboard) -> bool {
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
                ui.label(RichText::new("mihomo 内核").size(15.0).strong());
            });
            ui.add_space(4.0);
            stage(ui, colors, data);
            ui.add_space(4.0);
            ui.button("查看内核").clicked()
        })
        .inner
}

fn stage(ui: &mut Ui, colors: Palette, data: &Dashboard) {
    let hint = match &data.core {
        CoreStatus::Preparing => "正在准备独立实例…",
        CoreStatus::Downloading { received, total } => {
            if *total == 0 {
                ui.label(RichText::new("正在查询 mihomo 官方发布…").color(colors.muted));
            } else {
                let fraction = *received as f32 / *total as f32;
                ui.add(
                    ProgressBar::new(fraction)
                        .fill(colors.accent_text)
                        .show_percentage(),
                );
                let text = if received == total {
                    "正在校验并安装内核…"
                } else {
                    "正在从 GitHub 下载内核…"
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
                RichText::new(format!("正在补齐额外文件 {index}/{count} · {label}"))
                    .color(colors.muted),
            );
            return;
        }
        CoreStatus::Starting => "正在等待 mihomo 控制器…",
        CoreStatus::Running => "修改配置文件后，重启内核以应用配置。",
        CoreStatus::Stopping => "正在停止独立实例…",
        CoreStatus::Stopped => "独立实例已停止。",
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
    let label = if edit { "编辑" } else { "打开" };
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
        return Err("路径尚未创建，请先初始化内核".into());
    }
    if edit {
        edit_config(path).map_err(|_| "无法打开系统编辑器".into())
    } else {
        open::that_detached(path).map_err(|_| "无法打开内核工作目录".into())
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

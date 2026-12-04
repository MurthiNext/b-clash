use std::{io, path::Path};

use eframe::egui::{
    self, Align, Button, Label, Layout, ProgressBar, RichText, Sense, ThemePreference, Ui, Vec2,
};

use crate::{
    core::{Action, Managed},
    model::{CoreStatus, Dashboard},
};

use super::theme::{self, Icon, Palette};

#[derive(Default)]
pub struct Options {
    preference: ThemePreference,
    error: Option<String>,
}

impl Options {
    pub fn show(&mut self, ui: &mut Ui, colors: Palette, data: &Dashboard, managed: &Managed) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                section(ui, colors, "内核", |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("mihomo").size(15.0).strong());
                        if let Some(version) = &data.version.value {
                            ui.label(theme::digits(&version.version, 14.0, colors.muted));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            status(ui, colors, data)
                        });
                    });
                    stage(ui, colors, data);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if matches!(data.core, CoreStatus::Starting | CoreStatus::Running) {
                            if ui.button("重启并加载配置").clicked() {
                                self.request(managed, Action::Start);
                            }
                            if ui.button("停止").clicked() {
                                self.request(managed, Action::Stop);
                            }
                        } else if matches!(data.core, CoreStatus::Failed(_) | CoreStatus::Stopped) {
                            let label = if matches!(data.core, CoreStatus::Stopped) {
                                "启动"
                            } else {
                                "重试"
                            };
                            if ui
                                .add(
                                    Button::new(RichText::new(label).color(colors.blue))
                                        .fill(colors.selected),
                                )
                                .clicked()
                            {
                                self.request(managed, Action::Start);
                            }
                        } else if matches!(
                            data.core,
                            CoreStatus::Preparing | CoreStatus::Downloading { .. }
                        ) && ui.button("取消").clicked()
                        {
                            self.request(managed, Action::Stop);
                        }
                    });
                });
                ui.add_space(8.0);
                section(ui, colors, "文件", |ui| {
                    if file_row(
                        ui,
                        colors,
                        "配置文件",
                        &managed.paths.config,
                        Icon::External,
                        "编辑",
                    ) {
                        self.error = open_path(&managed.paths.config, true).err();
                    }
                    ui.separator();
                    if file_row(
                        ui,
                        colors,
                        "内核工作目录",
                        &managed.paths.work,
                        Icon::Folder,
                        "打开",
                    ) {
                        self.error = open_path(&managed.paths.work, false).err();
                    }
                });
                ui.add_space(8.0);
                section(ui, colors, "外观", |ui| {
                    ui.horizontal(|ui| {
                        ui.label("配色");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            for (preference, label) in [
                                (ThemePreference::Dark, "深色"),
                                (ThemePreference::Light, "浅色"),
                                (ThemePreference::System, "跟随系统"),
                            ] {
                                if ui
                                    .selectable_value(&mut self.preference, preference, label)
                                    .changed()
                                {
                                    ui.ctx().set_theme(preference);
                                }
                            }
                        });
                    });
                });
                if let Some(error) = &self.error {
                    ui.label(RichText::new(error).size(12.0).color(colors.red));
                }
            });
    }

    fn request(&mut self, managed: &Managed, action: Action) {
        self.error = if managed.request(action) {
            None
        } else {
            Some("正在处理内核操作".into())
        };
    }
}

pub fn status(ui: &mut Ui, colors: Palette, data: &Dashboard) {
    let (label, tint) = match &data.core {
        CoreStatus::Starting | CoreStatus::Running if data.version.error.is_some() => {
            ("控制器未连接", colors.orange)
        }
        CoreStatus::Preparing => ("准备内核", colors.muted),
        CoreStatus::Downloading { .. } => ("下载内核", colors.blue),
        CoreStatus::Starting => ("启动内核", colors.blue),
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
        ui.add(Label::new(RichText::new(label).size(11.0).color(colors.muted)).truncate())
            .on_hover_text(hover);
    });
}

pub fn welcome(ui: &mut Ui, colors: Palette, data: &Dashboard) -> bool {
    colors
        .card(16)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let icon = if matches!(data.core, CoreStatus::Downloading { .. }) {
                    Icon::Download
                } else {
                    Icon::Options
                };
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                ui.painter().rect_filled(rect, 8.0, colors.selected);
                icon.paint(ui, rect.center(), 16.0, colors.blue);
                ui.label(RichText::new("mihomo 内核").size(15.0).strong());
            });
            ui.add_space(4.0);
            stage(ui, colors, data);
            ui.add_space(4.0);
            ui.button("打开选项").clicked()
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
                        .fill(colors.blue)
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

fn section(ui: &mut Ui, colors: Palette, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.label(RichText::new(title).size(12.0).color(colors.muted));
    colors.card(13).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        add(ui);
    });
}

fn file_row(
    ui: &mut Ui,
    colors: Palette,
    label: &str,
    path: &Path,
    icon: Icon,
    button: &str,
) -> bool {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(19.0), Sense::hover());
        icon.paint(ui, rect.center(), 16.0, colors.muted);
        ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let clicked = ui.button(button).clicked();
            let display = path.to_string_lossy();
            ui.add(
                Label::new(
                    RichText::new(display.as_ref())
                        .size(12.0)
                        .color(colors.muted),
                )
                .truncate(),
            )
            .on_hover_text(display.as_ref());
            clicked
        })
        .inner
    })
    .inner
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

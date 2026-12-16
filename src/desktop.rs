use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, Frame, Id, Layout, Margin, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};
use wiz_ui::{Button, Icon, Palette, Product, fonts};

use crate::Feed;
use crate::model::{Identity, Snapshot, Sort, Task, bytes, rows};

const HISTORY: Duration = Duration::from_secs(60);
const DETAILS_WIDTH: f32 = 282.0;
const WIDE_LAYOUT: f32 = 1000.0;
const ROW_HEIGHT: f32 = 40.0;

pub fn run() -> Result<(), String> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/taskwiz.png"))
        .map_err(|error| format!("Could not load the TaskWiz icon: {error}"))?;
    let demo = crate::demo();
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_app_id("com.batchrouter.TaskWiz")
            .with_icon(icon.clone())
            .with_inner_size([1216.0, 780.0])
            .with_min_inner_size([620.0, 530.0]),
        ..Default::default()
    };
    eframe::run_native(
        "TaskWiz",
        options,
        Box::new(move |creation| {
            let ctx = &creation.egui_ctx;
            // The pinned Wiz UI catalog predates TaskWiz.
            if demo {
                wiz_ui::configure_product_local(ctx, Product::CoreWiz);
            } else {
                wiz_ui::configure_product(ctx, Product::CoreWiz);
            }
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            );
            let mark = ctx.load_texture("TaskWiz", image, egui::TextureOptions::LINEAR);
            Ok(Box::new(Desktop::new(demo, mark)))
        }),
    )
    .map_err(|error| error.to_string())
}

struct Desktop {
    mark: egui::TextureHandle,
    feed: Feed,
    snapshot: Option<Snapshot>,
    history: VecDeque<Sample>,
    query: String,
    sort: Sort,
    descending: bool,
    selection: Option<Identity>,
    compact_details: bool,
    pending_end: Option<PendingEnd>,
    notice: Option<(String, bool)>,
    paused: bool,
    demo: bool,
}

struct PendingEnd {
    id: Identity,
    name: String,
    focus_cancel: bool,
}

struct Sample {
    at: Instant,
    values: [f32; 4],
}

impl Desktop {
    fn new(demo: bool, mark: egui::TextureHandle) -> Self {
        let mut desktop = Self {
            mark,
            feed: Feed::new(),
            snapshot: None,
            history: VecDeque::new(),
            query: String::new(),
            sort: Sort::Cpu,
            descending: true,
            selection: None,
            compact_details: false,
            pending_end: None,
            notice: None,
            paused: false,
            demo,
        };
        if demo {
            let now = Instant::now();
            for tick in 0..60 {
                desktop.accept(
                    crate::demo_snapshot(tick),
                    now - Duration::from_secs(60 - tick),
                );
            }
            desktop.selection = desktop.snapshot.as_ref().and_then(|snapshot| {
                rows(snapshot, "", Sort::Cpu, true)
                    .first()
                    .map(|task| task.id)
            });
        }
        desktop
    }

    fn accept(&mut self, snapshot: Snapshot, at: Instant) {
        while self
            .history
            .front()
            .is_some_and(|sample| at.duration_since(sample.at) > HISTORY)
        {
            self.history.pop_front();
        }
        self.history.push_back(Sample::new(&snapshot, at));
        if self
            .selection
            .is_some_and(|id| find_task(&snapshot, id).is_none())
        {
            self.selection = None;
            self.compact_details = false;
        }
        self.snapshot = Some(snapshot);
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        if self.paused {
            return;
        }
        if let Some(snapshot) = self.feed.latest() {
            self.accept(snapshot, Instant::now());
        }
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn selected(&self) -> Option<&Task> {
        find_task(self.snapshot.as_ref()?, self.selection?)
    }

    fn end_disabled(&self, task: &Task) -> Option<&'static str> {
        if self.demo {
            Some("Processes cannot be ended in demo mode.")
        } else if self.paused {
            Some("Resume live updates before ending a process.")
        } else if !task.can_end {
            Some("This process cannot be ended by TaskWiz.")
        } else {
            None
        }
    }

    fn draw(&mut self, root: &mut Ui) {
        self.refresh(root.ctx());
        let confirm_open = self.pending_end.is_some();
        let wide = root.available_width() >= WIDE_LAYOUT;
        if wide {
            self.compact_details = false;
        }
        if self.pending_end.is_none()
            && !self.compact_details
            && root.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
        {
            root.memory_mut(|memory| memory.request_focus(Id::new("process-search")));
        }

        let palette = wiz_ui::palette(root.ctx());
        self.header(root, palette);
        if let Some((notice, error)) = &self.notice {
            egui::Panel::bottom("task-action-result")
                .resizable(false)
                .frame(
                    Frame::new()
                        .fill(palette.panel)
                        .inner_margin(Margin::symmetric(20, 6)),
                )
                .show_inside(root, |ui| {
                    ui.horizontal(|ui| {
                        let color = if *error {
                            ui.visuals().error_fg_color
                        } else {
                            palette.text
                        };
                        ui.add(
                            egui::Label::new(egui::RichText::new(notice).color(color)).truncate(),
                        )
                        .on_hover_text(notice);
                    });
                });
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(palette.bg).inner_margin(20))
            .show_inside(root, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                self.overview(ui, palette);
                ui.add_space(16.0);
                if wide {
                    ui.horizontal_top(|ui| {
                        let width =
                            ui.available_width() - DETAILS_WIDTH - ui.spacing().item_spacing.x;
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            self.processes(ui, palette, false);
                        });
                        ui.vertical(|ui| {
                            ui.set_width(DETAILS_WIDTH);
                            self.details_panel(ui, palette);
                        });
                    });
                } else {
                    self.processes(ui, palette, true);
                }
            });
        if self.compact_details && self.pending_end.is_none() {
            let ctx = root.ctx();
            let response = egui::Modal::new(Id::new("compact-process-details"))
                .frame(card(palette).inner_margin(18))
                .show(ctx, |ui| {
                    ui.set_width(356.0);
                    self.details_panel_contents(ui, palette, true)
                });
            if response.inner || response.should_close() {
                self.compact_details = false;
            }
        }
        if confirm_open {
            self.confirm_end(root.ctx(), palette);
        }
    }

    fn header(&mut self, root: &mut Ui, palette: Palette) {
        egui::Panel::top("taskwiz-header")
            .exact_size(wiz_ui::header::HEIGHT)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(palette.bg)
                    .inner_margin(Margin::symmetric(20, 0)),
            )
            .show_inside(root, |ui| {
                let rect = ui.max_rect();
                ui.painter().hline(
                    rect.x_range().expand(20.0),
                    rect.bottom() - 0.5,
                    Stroke::new(1.0_f32, palette.line),
                );
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), wiz_ui::header::HEIGHT),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(
                            egui::Image::new(&self.mark)
                                .fit_to_exact_size(vec2(32.0, 32.0))
                                .alt_text("TaskWiz"),
                        );
                        ui.add_space(4.0);
                        ui.label(fonts::weight(ui.ctx(), "TaskWiz", fonts::BRAND).size(18.0));

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (icon, label) = if self.paused {
                                (Icon::Play, "Resume updates")
                            } else {
                                (Icon::Stop, "Pause updates")
                            };
                            if ui.add(Button::secondary(icon, label)).clicked() {
                                self.paused = !self.paused;
                                ui.ctx().request_repaint();
                            }
                            ui.add_space(4.0);
                            let (state, color) = if self.paused {
                                ("Paused", palette.muted)
                            } else if self.demo {
                                ("Demo data", palette.accent)
                            } else if self.snapshot.is_none() {
                                ("Sampling…", palette.muted)
                            } else {
                                ("Live", palette.accent)
                            };
                            ui.label(egui::RichText::new(state).size(12.0).color(color));
                            let (dot, _) = ui.allocate_exact_size(vec2(6.0, 6.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 3.0, color);
                        });
                    },
                );
            });
    }

    fn overview(&self, ui: &mut Ui, palette: Palette) {
        ui.horizontal(|ui| {
            heading(ui, "System activity", 25.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                caption(ui, "60-second history", palette.muted);
            });
        });
        ui.add_space(10.0);
        let width = ui.available_width();
        let columns = if width >= 820.0 { 4 } else { 2 };
        let gap = ui.spacing().item_spacing.x;
        let width = (width - (columns - 1) as f32 * gap) / columns as f32;
        let snapshot = self.snapshot.as_ref();
        let memory_description = snapshot
            .filter(|s| s.memory_total > 0)
            .map(|s| format!("of {}", bytes(s.memory_total)))
            .unwrap_or_else(|| "Physical memory".into());
        let values = snapshot.map(|s| {
            let (read, write) = throughputs(s);
            [
                format!("{:.1}%", s.cpu),
                bytes(s.memory_used),
                format!("{}/s", bytes(read)),
                format!("{}/s", bytes(write)),
            ]
        });
        let titles = [
            "CPU usage",
            "Memory used",
            "Process reads",
            "Process writes",
        ];
        let graph_colors = [
            palette.accent,
            Color32::from_rgb(180, 161, 248),
            Color32::from_rgb(114, 225, 203),
            Color32::from_rgb(248, 194, 125),
        ];

        for start in (0..4).step_by(columns) {
            if start != 0 {
                ui.add_space(gap);
            }
            ui.horizontal_top(|ui| {
                for metric in start..start + columns {
                    let chart_maximum = if metric < 2 {
                        100.0
                    } else {
                        throughput_ceiling(&self.history, metric)
                    };
                    let description = match metric {
                        0 => "Across all logical cores".into(),
                        1 => memory_description.clone(),
                        _ => format!("Chart max {}/s", bytes(chart_maximum as u64)),
                    };
                    ui.vertical(|ui| {
                        card(palette).show(ui, |ui| {
                            ui.set_width(width - 26.0);
                            ui.set_max_width(width - 26.0);
                            caption(ui, titles[metric], palette.muted);
                            ui.add_space(2.0);
                            let value = values
                                .as_ref()
                                .map_or("—", |values| values[metric].as_str());
                            heading(ui, value, 23.0);
                            ui.add_space(8.0);
                            trend(
                                ui,
                                &self.history,
                                metric,
                                chart_maximum,
                                graph_colors[metric],
                                palette,
                            );
                            ui.add_space(5.0);
                            caption(ui, description, palette.muted);
                        });
                    });
                }
            });
        }
    }

    fn processes(&mut self, ui: &mut Ui, palette: Palette, compact: bool) {
        let list = self
            .snapshot
            .as_ref()
            .map(|snapshot| rows(snapshot, &self.query, self.sort, self.descending));
        let total = self
            .snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.tasks.len());
        let visible = list.as_ref().map_or(0, Vec::len);
        let mut chosen = None;
        let mut new_sort = None;

        card(palette).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    heading(ui, "Processes", 18.0);
                    if self.snapshot.is_some() {
                        caption(
                            ui,
                            if visible == total {
                                format!(
                                    "{total} {}",
                                    if total == 1 { "process" } else { "processes" }
                                )
                            } else {
                                format!("{visible} of {total} processes")
                            },
                            palette.muted,
                        );
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let width = ui.available_width().clamp(150.0, 242.0);
                    if ui
                        .add(
                            wiz_ui::text_edit(ui, &mut self.query)
                                .id(Id::new("process-search"))
                                .desired_width(width)
                                .hint_text("Search name or PID"),
                        )
                        .on_hover_text("Search by process name or PID (Ctrl+F or ⌘F)")
                        .changed()
                    {
                        ui.ctx().request_repaint();
                    }
                    if !self.query.is_empty()
                        && ui
                            .add(Button::quiet(Icon::Close, "Clear search").icon_only())
                            .clicked()
                    {
                        self.query.clear();
                        ui.ctx().request_repaint();
                    }
                });
            });
            ui.add_space(12.0);

            let width = ui.available_width();
            let columns = TableColumns::new(width);
            let (header, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
            ui.painter().rect_filled(header, 5, palette.surface);
            ui.scope(|ui| {
                ui.spacing_mut().button_padding = vec2(5.0, 0.0);
                for (column, field) in Sort::ALL.into_iter().enumerate() {
                    let current = self.sort == field;
                    let name = match (current, self.descending) {
                        (true, true) => format!("{} ↓", field.label()),
                        (true, false) => format!("{} ↑", field.label()),
                        (false, _) => field.label().into(),
                    };
                    let text = fonts::weight(ui.ctx(), name, fonts::LABEL)
                        .size(12.0)
                        .color(if current {
                            palette.accent
                        } else {
                            palette.muted
                        });
                    let mut cell = columns.cell(header, column);
                    if column == 0 {
                        cell.min.x += 25.0;
                        cell.max.x = cell.min.x + 68.0;
                    }
                    if ui
                        .put(cell, egui::Button::new(text).frame(false).truncate())
                        .on_hover_text(format!("Sort by {}", field.label()))
                        .clicked()
                    {
                        new_sort = Some(field);
                    }
                }
            });

            let height = ui.available_height().max(80.0);
            if let Some(list) = list.filter(|list| !list.is_empty()) {
                egui::ScrollArea::vertical()
                    .id_salt("process-list")
                    .min_scrolled_height(0.0)
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show_rows(ui, ROW_HEIGHT, list.len(), |ui, range| {
                        for i in range {
                            let task = list[i];
                            if process_row(
                                ui,
                                &columns,
                                task,
                                self.selection == Some(task.id),
                                i,
                                palette,
                            ) {
                                chosen = Some(task.id);
                            }
                        }
                    });
            } else {
                ui.allocate_ui_with_layout(
                    vec2(width, height),
                    Layout::centered_and_justified(egui::Direction::TopDown),
                    |ui| {
                        caption(
                            ui,
                            match (self.snapshot.is_some(), self.query.trim().is_empty()) {
                                (false, _) => "Waiting for the first process sample…",
                                (true, true) => "No processes available.",
                                (true, false) => "No processes match this search.",
                            },
                            palette.muted,
                        );
                    },
                );
            }
        });

        if let Some(sort) = new_sort {
            self.descending = if self.sort == sort {
                !self.descending
            } else {
                sort.descending()
            };
            self.sort = sort;
            ui.ctx().request_repaint();
        }
        if let Some(id) = chosen {
            self.selection = Some(id);
            self.compact_details = compact;
            ui.ctx().request_repaint();
        }
    }

    fn details_panel(&mut self, ui: &mut Ui, palette: Palette) {
        card(palette).show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.details_panel_contents(ui, palette, false);
        });
    }

    fn details_panel_contents(&mut self, ui: &mut Ui, palette: Palette, compact: bool) -> bool {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut close = false;
        ui.horizontal(|ui| {
            heading(ui, "Process details", 18.0);
            if compact {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui
                        .add(Button::quiet(Icon::Close, "Close process details").icon_only())
                        .clicked();
                });
            }
        });
        ui.add_space(14.0);
        let Some(task) = self.selected() else {
            caption(
                ui,
                "Select a process to see its resource usage and executable path.",
                palette.muted,
            );
            return close;
        };
        let unavailable = self.end_disabled(task);
        let pending = PendingEnd {
            id: task.id,
            name: task.name.clone(),
            focus_cancel: true,
        };
        ui.add(
            egui::Label::new(fonts::weight(ui.ctx(), &task.name, fonts::HEADING).size(19.0))
                .truncate(),
        )
        .on_hover_text(&task.name);
        ui.add_space(4.0);
        let status = if task.status.trim().is_empty() {
            "Unknown state"
        } else {
            &task.status
        };
        caption(
            ui,
            format!("PID {}  ·  {status}", task.id.pid),
            palette.muted,
        );
        ui.add_space(14.0);
        ui.separator();
        ui.add_space(12.0);
        for (label, value) in [
            ("CPU", format!("{:.1}%", task.cpu)),
            ("Memory", bytes(task.memory)),
            ("Read rate", format!("{}/s", bytes(task.read_per_sec))),
            ("Write rate", format!("{}/s", bytes(task.write_per_sec))),
            (
                "Parent PID",
                task.parent
                    .map_or_else(|| "—".into(), |pid| pid.to_string()),
            ),
        ] {
            ui.horizontal(|ui| {
                caption(ui, label, palette.muted);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(egui::RichText::new(value).size(13.0));
                });
            });
            ui.add_space(8.0);
        }
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            caption(ui, "Executable path", palette.muted);
            if !task.path.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(Button::quiet(Icon::Copy, "Copy executable path").icon_only())
                        .clicked()
                    {
                        ui.ctx().copy_text(task.path.clone());
                    }
                });
            }
        });
        ui.add(
            egui::Label::new(
                egui::RichText::new(if task.path.is_empty() {
                    "Unavailable"
                } else {
                    &task.path
                })
                .size(12.0),
            )
            .truncate()
            .selectable(true),
        )
        .on_hover_text(&task.path);
        ui.add_space(16.0);

        let button = Button::secondary(Icon::Stop, "End process");
        let response = ui.add_enabled(unavailable.is_none(), button);
        if let Some(reason) = unavailable {
            response.on_disabled_hover_text(reason);
        } else if response.clicked() {
            self.pending_end = Some(pending);
            ui.ctx().request_repaint();
        }
        close
    }

    fn confirm_end(&mut self, ctx: &egui::Context, palette: Palette) {
        let Some(pending) = &self.pending_end else {
            return;
        };
        let can_end = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| find_task(snapshot, pending.id))
            .is_some_and(|task| self.end_disabled(task).is_none());
        let ui_frame = card(palette).inner_margin(20);
        let response = egui::Modal::new(Id::new("confirm-end-process"))
            .frame(ui_frame)
            .show(ctx, |ui| {
                ui.set_width(364.0);
                heading(ui, "End process?", 20.0);
                ui.add(
                    egui::Label::new(fonts::weight(ui.ctx(), &pending.name, fonts::LABEL))
                        .truncate(),
                )
                .on_hover_text(&pending.name);
                caption(ui, format!("PID {}", pending.id.pid), palette.muted);
                ui.label(if can_end {
                    "Unsaved work in this process may be lost."
                } else {
                    "This process is no longer available to end."
                });
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let danger = ui.visuals().error_fg_color;
                    let end = ui.add_enabled(
                        can_end,
                        egui::Button::new(
                            egui::RichText::new("End process").color(danger).strong(),
                        )
                        .stroke(Stroke::new(1.0_f32, danger)),
                    );
                    let cancel = ui.add(Button::secondary(Icon::Close, "Cancel"));
                    if pending.focus_cancel {
                        cancel.request_focus();
                    }
                    (end.clicked(), cancel.clicked())
                })
                .inner
            });
        let (confirm, cancel) = response.inner;
        if let Some(pending) = &mut self.pending_end {
            pending.focus_cancel = false;
        }
        if confirm && can_end {
            let pending = self
                .pending_end
                .take()
                .expect("a process has been confirmed");
            let (message, error) = match crate::engine::end(pending.id) {
                Ok(()) => (
                    format!(
                        "End requested for {} (PID {}).",
                        pending.name, pending.id.pid
                    ),
                    false,
                ),
                Err(error) => (
                    format!(
                        "Could not end {} (PID {}). {error}",
                        pending.name, pending.id.pid
                    ),
                    true,
                ),
            };
            self.notice = Some((message, error));
            ctx.request_repaint();
        } else if cancel || response.should_close() {
            self.pending_end = None;
            ctx.request_repaint();
        }
    }
}

impl eframe::App for Desktop {
    fn ui(&mut self, root: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(root);
    }
}

impl Sample {
    fn new(snapshot: &Snapshot, at: Instant) -> Self {
        let memory = if snapshot.memory_total == 0 {
            0.0
        } else {
            (100.0 * snapshot.memory_used as f64 / snapshot.memory_total as f64) as f32
        };
        let (read, write) = throughputs(snapshot);
        Self {
            at,
            values: [snapshot.cpu, memory, read as f32, write as f32],
        }
    }
}

fn find_task(snapshot: &Snapshot, id: Identity) -> Option<&Task> {
    snapshot.tasks.iter().find(|task| task.id == id)
}

fn throughputs(snapshot: &Snapshot) -> (u64, u64) {
    snapshot
        .tasks
        .iter()
        .fold((0_u64, 0_u64), |(read, write), task| {
            (
                read.saturating_add(task.read_per_sec),
                write.saturating_add(task.write_per_sec),
            )
        })
}

fn throughput_ceiling(history: &VecDeque<Sample>, metric: usize) -> f32 {
    history
        .iter()
        .map(|sample| sample.values[metric])
        .fold(1024.0_f32, f32::max)
        .log2()
        .ceil()
        .exp2()
}

fn trend(
    ui: &mut Ui,
    history: &VecDeque<Sample>,
    metric: usize,
    maximum: f32,
    color: Color32,
    palette: Palette,
) {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 4, palette.bg);

    let chart = area.shrink(2.0);
    for fraction in [0.0, 0.5, 1.0] {
        let y = egui::lerp(chart.y_range(), fraction);
        painter.hline(chart.x_range(), y, Stroke::new(0.5_f32, palette.line));
    }
    let Some(last) = history.back() else {
        return;
    };
    let point = |sample: &Sample| {
        let age = last.at.duration_since(sample.at).as_secs_f32();
        let fraction = (sample.values[metric] / maximum).clamp(0.0, 1.0);
        pos2(
            chart.right() - age / HISTORY.as_secs_f32() * chart.width(),
            chart.bottom() - fraction * chart.height(),
        )
    };
    let mut fill = egui::Mesh::default();
    let tint = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 64);
    for (a, b) in history.iter().zip(history.iter().skip(1)) {
        if b.at.duration_since(a.at) > Duration::from_millis(2500) {
            continue;
        }
        let (a, b) = (point(a), point(b));
        let base = fill.vertices.len() as u32;
        fill.colored_vertex(a, tint);
        fill.colored_vertex(b, tint);
        fill.colored_vertex(pos2(b.x, chart.bottom()), Color32::TRANSPARENT);
        fill.colored_vertex(pos2(a.x, chart.bottom()), Color32::TRANSPARENT);
        fill.add_triangle(base, base + 1, base + 2);
        fill.add_triangle(base, base + 2, base + 3);
    }
    painter.add(egui::Shape::mesh(fill));
    for (a, b) in history.iter().zip(history.iter().skip(1)) {
        if b.at.duration_since(a.at) <= Duration::from_millis(2500) {
            painter.line_segment([point(a), point(b)], Stroke::new(1.5_f32, color));
        }
    }
    painter.circle_filled(point(last), 2.4, color);
}

struct TableColumns {
    widths: [f32; 6],
}

impl TableColumns {
    fn new(width: f32) -> Self {
        let numeric = if width >= 720.0 {
            [64.0, 72.0, 104.0, 104.0, 104.0]
        } else {
            [56.0, 60.0, 82.0, 82.0, 82.0]
        };
        Self {
            widths: [
                width - numeric.iter().sum::<f32>(),
                numeric[0],
                numeric[1],
                numeric[2],
                numeric[3],
                numeric[4],
            ],
        }
    }

    fn cell(&self, row: Rect, column: usize) -> Rect {
        let left = row.left() + self.widths[..column].iter().sum::<f32>();
        Rect::from_min_size(
            pos2(left, row.top()),
            vec2(self.widths[column], row.height()),
        )
    }
}

fn process_row(
    ui: &mut Ui,
    columns: &TableColumns,
    task: &Task,
    selected: bool,
    index: usize,
    palette: Palette,
) -> bool {
    let (_, row) = ui.allocate_space(vec2(columns.widths.iter().sum(), ROW_HEIGHT));
    let response = ui.interact(row, ui.make_persistent_id(task.id), Sense::click());
    let values = [
        task.id.pid.to_string(),
        format!("{:.1}%", task.cpu),
        bytes(task.memory),
        bytes(task.read_per_sec),
        bytes(task.write_per_sec),
    ];
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            selected,
            format!(
                "{} (PID {}), CPU {}, memory {}, reads {}/s, writes {}/s",
                task.name, values[0], values[1], values[2], values[3], values[4]
            ),
        )
    });

    let fill = if selected {
        palette.active
    } else if response.hovered() {
        palette.hover
    } else if index.is_multiple_of(2) {
        palette.panel
    } else {
        wiz_ui::palette::blend(palette.panel, palette.surface, 0.35)
    };
    ui.painter().rect_filled(row, 0, fill);
    if selected {
        let indicator = Rect::from_min_size(
            row.left_top() + vec2(0.0, 5.0),
            vec2(2.0, row.height() - 10.0),
        );
        ui.painter().rect_filled(indicator, 1, palette.accent);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            row.shrink(1.0),
            4,
            Stroke::new(1.0_f32, palette.accent),
            egui::StrokeKind::Inside,
        );
    }

    let tile = Rect::from_center_size(pos2(row.left() + 22.0, row.center().y), vec2(25.0, 25.0));
    if ui.is_rect_visible(tile)
        && !process_art_identity(task)
            .is_some_and(|slug| paint_process_art(ui.painter(), tile, slug))
    {
        ui.painter().rect_filled(
            tile,
            5,
            if selected {
                palette.hover
            } else {
                palette.surface
            },
        );
        wiz_ui::icons::paint(
            ui.painter(),
            tile.shrink(5.0),
            Icon::Application,
            palette.muted,
            palette.accent,
        );
    }
    let name_rect = Rect::from_min_max(
        pos2(tile.right() + 8.0, row.top()),
        columns.cell(row, 0).right_bottom() - vec2(4.0, 0.0),
    );
    cell_label(ui, name_rect, &task.name, Align::Min, palette.text);

    for (index, value) in values.iter().enumerate() {
        let color = if index == 1 && task.cpu >= 1.0 {
            palette.accent
        } else {
            palette.muted
        };
        cell_label(
            ui,
            columns.cell(row, index + 1).shrink2(vec2(10.0, 0.0)),
            value,
            Align::Center,
            color,
        );
    }
    response.on_hover_text(&task.name).clicked()
}

fn process_art_identity(task: &Task) -> Option<&'static str> {
    app_art_identity(&task.path).or_else(|| app_art_identity(&task.name))
}

fn app_art_identity(source: &str) -> Option<&'static str> {
    if let Some(slug) = wiz_icons::identity::app(source) {
        return Some(slug);
    }
    // Executable aliases shipped by the suite and absent from the pinned catalog.
    let filename = source
        .trim()
        .rsplit(['/', '\\'])
        .next()?
        .to_ascii_lowercase();
    match filename.strip_suffix(".exe").unwrap_or(&filename) {
        "awz" => Some("apiwiz"),
        "bwiz" => Some("benchwiz"),
        "dwz" => Some("diskwiz"),
        "gwz" => Some("grepwiz"),
        "hwz" => Some("hashwiz"),
        "mwz" => Some("mcpwiz"),
        "taskwiz-desktop" => Some("taskwiz"),
        "wwz" => Some("watchwiz"),
        _ => None,
    }
}

#[derive(Clone, Default)]
struct ProcessArt {
    edge: u32,
    textures: HashMap<&'static str, egui::TextureHandle>,
}

fn paint_process_art(painter: &egui::Painter, tile: Rect, slug: &'static str) -> bool {
    let scale = painter.pixels_per_point();
    let edge = (tile.width() * scale).round().clamp(1.0, 256.0) as u32;
    let ctx = painter.ctx();
    let key = Id::new("taskwiz-process-art");
    let cached = ctx.data_mut(|data| {
        let art = data.get_temp_mut_or_default::<ProcessArt>(key);
        // All process rows share the same size. Drop old rasters when moving
        // to another display or zoom level.
        if art.edge != edge {
            art.edge = edge;
            art.textures.clear();
        }
        art.textures.get(slug).cloned()
    });
    let texture = if let Some(texture) = cached {
        texture
    } else {
        let Some(pixels) = wiz_icons::render(slug, edge) else {
            return false;
        };
        let image = egui::ColorImage::from_rgba_premultiplied([edge as usize; 2], pixels.data());
        let texture = ctx.load_texture(
            format!("taskwiz-{slug}-{edge}"),
            image,
            egui::TextureOptions::LINEAR,
        );
        ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<ProcessArt>(key)
                .textures
                .insert(slug, texture.clone());
        });
        texture
    };

    let origin = tile.center() * scale - vec2(edge as f32, edge as f32) / 2.0;
    let dest = Rect::from_min_size(
        pos2(origin.x.round(), origin.y.round()) / scale,
        vec2(edge as f32, edge as f32) / scale,
    );
    painter.image(
        texture.id(),
        dest,
        Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    true
}

fn cell_label(ui: &mut Ui, rect: Rect, text: &str, align: Align, color: Color32) {
    let mut cell = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center).with_main_align(align)),
    );
    cell.add(
        egui::Label::new(egui::RichText::new(text).size(13.0).color(color))
            .truncate()
            .selectable(false),
    );
}

fn card(palette: Palette) -> Frame {
    Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0_f32, palette.line))
        .corner_radius(8)
        .inner_margin(12)
}

fn heading(ui: &mut Ui, text: &str, size: f32) {
    ui.label(fonts::weight(ui.ctx(), text, fonts::HEADING).size(size));
}

fn caption(ui: &mut Ui, text: impl Into<egui::RichText>, color: Color32) {
    ui.label(text.into().size(12.0).color(color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_art_prefers_executables_and_uses_exact_aliases() {
        let task = Task {
            name: "Code.exe".into(),
            path: r"C:\Program Files\Mozilla Firefox\firefox.exe".into(),
            ..Default::default()
        };
        assert_eq!(process_art_identity(&task), Some("firefox"));
        assert_eq!(
            app_art_identity(r"C:\Program Files\TaskWiz\taskwiz-desktop.EXE"),
            Some("taskwiz")
        );
        assert_eq!(app_art_identity("/usr/bin/bwiz"), Some("benchwiz"));
        assert_eq!(app_art_identity("ZipWiz"), Some("zipwiz"));
        assert_eq!(app_art_identity("Steam tasks"), None);
        assert_eq!(app_art_identity("custom-taskwiz-desktop.exe"), None);

        for name in [
            "awz",
            "bwiz",
            "dwz",
            "gwz",
            "hwz",
            "mwz",
            "taskwiz-desktop",
            "wwz",
        ] {
            let slug = app_art_identity(name).expect("a shipped executable alias");
            assert!(
                wiz_icons::svg(slug).is_some(),
                "{name} maps to missing {slug}"
            );
        }
    }

    #[test]
    fn process_art_caches_the_physical_pixel_size() {
        let ctx = egui::Context::default();
        for (scale, edge, upload) in [(1.0, 25, true), (1.25, 31, true), (1.25, 31, false)] {
            let mut input = egui::RawInput::default();
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let output = ctx.run_ui(input, |ui| {
                let area = Rect::from_min_size(pos2(40.0, 40.0), vec2(25.0, 25.0));
                assert!(paint_process_art(ui.painter(), area, "benchwiz"));
            });
            let texture = ctx.data(|data| {
                let art = data
                    .get_temp::<ProcessArt>(Id::new("taskwiz-process-art"))
                    .unwrap();
                assert_eq!(art.edge, edge as u32);
                assert_eq!(art.textures.len(), 1);
                art.textures["benchwiz"].clone()
            });
            assert_eq!(texture.size(), [edge; 2]);
            assert_eq!(
                output
                    .textures_delta
                    .set
                    .iter()
                    .any(|(id, _)| *id == texture.id()),
                upload
            );
        }
    }

    #[test]
    fn overview_and_process_controls_fit_at_compact_and_wide_widths() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        wiz_ui::configure_product_local(&ctx, Product::CoreWiz);
        let texture = ctx.load_texture(
            "test-taskwiz",
            egui::ColorImage::filled([1, 1], Color32::WHITE),
            egui::TextureOptions::NEAREST,
        );
        let mut desktop = Desktop::new(true, texture);
        desktop.paused = true;
        for (width, height) in [
            (620.0, 530.0),
            (850.0, 590.0),
            (999.0, 630.0),
            (1000.0, 630.0),
            (1216.0, 780.0),
        ] {
            let frame = || egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height))),
                ..Default::default()
            };
            let _ = ctx.run_ui(frame(), |ui| desktop.draw(ui));
            let output = ctx.run_ui(frame(), |ui| desktop.draw(ui));
            let tree = output
                .platform_output
                .accesskit_update
                .expect("accessibility tree");
            let mut labels = vec![
                "Resume updates",
                "CPU usage",
                "Memory used",
                "Process reads",
                "Process writes",
                "Processes",
                "Write/s",
            ];
            if width >= WIDE_LAYOUT {
                labels.push("Process details");
            }
            for label in labels {
                let rect = tree
                    .nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some(label) || node.value() == Some(label))
                    .and_then(|(_, node)| node.bounds())
                    .unwrap_or_else(|| panic!("missing {label} at {width}"));
                assert!(
                    rect.x0 >= 0.0
                        && rect.x1 <= f64::from(width)
                        && rect.y0 >= 0.0
                        && rect.y1 <= f64::from(height),
                    "{label} exceeds {width}: {rect:?}"
                );
            }
        }
    }

    #[test]
    fn reused_pid_does_not_match_an_earlier_process() {
        let id = Identity {
            pid: 912,
            started: 100,
        };
        let snapshot = Snapshot {
            tasks: vec![Task {
                id: Identity { started: 200, ..id },
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(find_task(&snapshot, id).is_none());
    }

    #[test]
    fn process_io_is_summed_by_direction_without_overflow() {
        let snapshot = Snapshot {
            tasks: vec![
                Task {
                    read_per_sec: u64::MAX,
                    write_per_sec: 50,
                    ..Default::default()
                },
                Task {
                    read_per_sec: 1024,
                    write_per_sec: 75,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        assert_eq!(throughputs(&snapshot), (u64::MAX, 125));
    }
}

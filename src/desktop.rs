mod history;
mod pages;
mod preferences;
mod probe;
mod services;
mod storage;
use pages::{Hardware, search, section};
use preferences::{Page, Preferences};
use probe::Probe;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, Frame, Id, Layout, Margin, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};
use wiz_ui::{Button, Icon, Palette, Product, fonts};

use crate::Feed;
use crate::model::{Identity, Snapshot, Sort, Task, bytes, rows};

const HISTORY: Duration = Duration::from_secs(300);
const DETAILS_WIDTH: f32 = 282.0;
const WIDE_LAYOUT: f32 = 1080.0;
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
            Ok(Box::new(Desktop::new(demo, mark, ctx.clone())))
        }),
    )
    .map_err(|error| error.to_string())
}

struct Desktop {
    mark: egui::TextureHandle,
    feed: Feed,
    page: Page,
    prefs: Preferences,
    services: Probe<Vec<services::Service>>,
    volumes: Probe<Vec<storage::Volume>>,
    smart: Probe<Vec<storage::Drive>>,
    hardware: Probe<Hardware>,
    service_query: String,
    service_tree: bool,
    apps: HashMap<String, history::Usage>,
    history_sort: usize,
    reset_usage: bool,
    adapter_query: String,
    history_query: String,
    row_order: Vec<usize>,
    dirty: bool,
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
    values: [f32; 6],
    connected: bool,
}

impl Desktop {
    fn new(demo: bool, mark: egui::TextureHandle, ctx: egui::Context) -> Self {
        let prefs = Preferences::load(demo);

        let mut desktop = Self {
            page: prefs.start,
            prefs,
            services: Probe::new(demo.then(services::demo)),
            volumes: Probe::new(demo.then(storage::demo_volumes)),
            smart: Probe::new(demo.then(storage::demo_drives)),
            hardware: Probe::new(demo.then(Hardware::demo)),
            service_query: String::new(),
            service_tree: true,
            apps: HashMap::new(),
            history_sort: 0,
            reset_usage: false,
            adapter_query: String::new(),
            history_query: String::new(),
            row_order: Vec::new(),
            dirty: true,
            mark,
            feed: Feed::start(demo, true, move || ctx.request_repaint()),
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
        let mut sample = Sample::new(&snapshot, at);
        sample.connected = self.history.back().is_some_and(|last| {
            at.duration_since(last.at) <= Duration::from_millis(self.prefs.interval * 2 + 500)
        });
        self.history.push_back(sample);
        if self
            .selection
            .is_some_and(|id| find_task(&snapshot, id).is_none())
        {
            self.selection = None;
            self.compact_details = false;
        }
        let previous = if self.reset_usage {
            None
        } else {
            self.snapshot.as_ref()
        };
        history::record(&mut self.apps, previous, &snapshot);
        self.reset_usage = false;
        self.dirty = true;
        self.snapshot = Some(snapshot);
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        self.feed
            .interval
            .store(self.prefs.interval, std::sync::atomic::Ordering::Relaxed);
        if self.paused {
            return;
        }
        if let Some((at, snapshot)) = self.feed.take_sample() {
            self.accept(snapshot, at);
        }
        if !self.demo {
            let storage_page = matches!(self.page, Page::Storage | Page::Health);
            self.volumes
                .poll(ctx, storage_page && self.volumes.due(15), storage::volumes);
            self.services.poll(
                ctx,
                self.page == Page::Services && self.services.due(10),
                services::read,
            );
            self.hardware.poll(
                ctx,
                matches!(self.page, Page::Health | Page::Performance) && self.hardware.due(5),
                Hardware::read,
            );
            self.smart.poll(ctx, false, storage::smart);
        }
        if self.prefs.smooth
            && (matches!(self.page, Page::Performance | Page::Network)
                || (self.page == Page::Processes && self.prefs.charts))
        {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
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
        let wide = root.available_width() >= WIDE_LAYOUT && self.prefs.details;
        if wide {
            self.compact_details = false;
        }
        if self.pending_end.is_none()
            && !self.compact_details
            && root.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
        {
            if !matches!(self.page, Page::Services | Page::History | Page::Network) {
                self.page = Page::Processes;
            }
            root.memory_mut(|memory| memory.request_focus(Id::new(("search", self.page))));
        }

        let palette = wiz_ui::palette(root.ctx());
        self.header(root, palette);
        self.navigation(root, palette);
        let mut dismiss = false;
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
                        dismiss = ui.add(Button::icon(Icon::Close, "Dismiss")).clicked();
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
        if dismiss {
            self.notice = None;
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(palette.bg).inner_margin(16))
            .show_inside(root, |ui| {
                if self.page != Page::Processes {
                    ui.push_id(self.page, |ui| self.show_page(ui, palette));
                    return;
                }
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    heading(ui, "Processes", 25.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        wiz_ui::button::menu(ui, Button::secondary(Icon::Table, "View"), |ui| {
                            ui.set_min_width(180.);
                            wiz_ui::checkbox(ui, &mut self.prefs.charts, "Activity charts");
                            wiz_ui::checkbox(ui, &mut self.prefs.details, "Details pane");
                            wiz_ui::checkbox(ui, &mut self.prefs.compact, "Compact rows");
                            ui.separator();
                            self.prefs.column_options(ui);
                        });
                        self.dirty |=
                            search(ui, &mut self.query, Page::Processes, "Search name or PID");
                    });
                });
                ui.add_space(12.);
                if self.prefs.charts && ui.available_height() >= 350. {
                    self.overview(ui, palette);
                    ui.add_space(12.0);
                }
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
                            egui::ScrollArea::vertical()
                                .id_salt("detail-scroll")
                                .show(ui, |ui| self.details_panel(ui, palette));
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

                        ui.add_space(10.);
                        ui.separator();
                        if ui
                            .add_enabled(
                                rect.width() >= 930.,
                                Button::icon(Icon::Menu, "Toggle page names"),
                            )
                            .clicked()
                        {
                            self.prefs.sidebar = !self.prefs.sidebar;
                        }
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
                            let state = if self.paused {
                                state.to_string()
                            } else {
                                format!("{state}   ·   {} s", self.prefs.interval as f32 / 1000.)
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
        let width = ui.available_width();
        let columns = 4;
        let small = width < 790.;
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
            Color32::from_rgb(146, 212, 169),
            Color32::from_rgb(114, 225, 203),
            Color32::from_rgb(248, 194, 125),
        ];

        ui.horizontal_top(|ui| {
            for metric in 0..columns {
                let chart_maximum = if metric < 2 {
                    100.0
                } else {
                    throughput_ceiling(self, metric)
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
                        heading(ui, value, if small { 15. } else { 21. });
                        ui.add_space(8.0);
                        trend(
                            ui,
                            self,
                            metric,
                            chart_maximum,
                            graph_colors[metric],
                            palette,
                            if small { 26. } else { 38. },
                        );
                        if !small {
                            ui.add_space(5.0);
                            caption(ui, description, palette.muted);
                        }
                    });
                });
            }
        });
    }

    fn processes(&mut self, ui: &mut Ui, palette: Palette, compact: bool) {
        if let Some(index) = Sort::ALL.iter().position(|field| *field == self.sort)
            && index > 0
            && !self.prefs.columns[index - 1]
        {
            self.sort = Sort::Name;
            self.descending = false;
            self.dirty = true;
        }
        if self.dirty {
            self.row_order = self
                .snapshot
                .as_ref()
                .map(|s| {
                    let indices: HashMap<_, _> =
                        s.tasks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
                    rows(s, &self.query, self.sort, self.descending)
                        .into_iter()
                        .map(|t| indices[&t.id])
                        .collect()
                })
                .unwrap_or_default();
            self.dirty = false;
        }
        let list = &self.row_order;
        let total = self
            .snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.tasks.len());
        let visible = list.len();
        let mut chosen = None;
        let mut new_sort = None;

        card(palette).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                heading(
                    ui,
                    &if visible == total {
                        format!("{total} processes")
                    } else {
                        format!("{visible} of {total} processes")
                    },
                    15.,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    caption(
                        ui,
                        format!("Sorted by {}", self.sort.label()),
                        palette.muted,
                    );
                });
            });
            ui.add_space(8.);
            let columns = TableColumns::new(ui.available_width(), &self.prefs);
            let width = columns.widths.iter().sum();
            egui::ScrollArea::horizontal()
                .id_salt("columns")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(width);
                    let (header, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
                    ui.painter().rect_filled(header, 5, palette.surface);
                    ui.scope(|ui| {
                        ui.spacing_mut().button_padding = vec2(5.0, 0.0);
                        for (column, label) in [
                            "Name",
                            "PID",
                            "CPU",
                            "Memory",
                            "Read/s",
                            "Write/s",
                            "Status",
                            "Parent PID",
                            "Run time",
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            if columns.widths[column] == 0. {
                                continue;
                            }
                            let Some(&field) = Sort::ALL.get(column) else {
                                cell_label(
                                    ui,
                                    columns.cell(header, column),
                                    label,
                                    Align::Center,
                                    palette.muted,
                                );
                                continue;
                            };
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
                    if let Some(snapshot) = self.snapshot.as_ref().filter(|_| !list.is_empty()) {
                        egui::ScrollArea::vertical()
                            .id_salt("process-list")
                            .min_scrolled_height(0.0)
                            .max_height(height)
                            .auto_shrink([false, false])
                            .show_rows(ui, columns.height, list.len(), |ui, range| {
                                for i in range {
                                    let task = &snapshot.tasks[list[i]];
                                    let clicked = ui
                                        .push_id(task.id, |ui| {
                                            process_row(
                                                ui,
                                                &columns,
                                                task,
                                                self.selection == Some(task.id),
                                                i,
                                                palette,
                                            )
                                        })
                                        .inner;
                                    if clicked {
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
        });

        if let Some(sort) = new_sort {
            self.dirty = true;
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
            ("Run time", pages::duration(task.runtime)),
            ("CPU time", pages::duration(task.totals[0] / 1000)),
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
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::hover());
            cell_label(ui, rect, label, Align::Min, palette.muted);
            cell_label(ui, rect, &value, Align::Max, palette.text);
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
            connected: false,
            values: [
                snapshot.cpu,
                memory,
                read as f32,
                write as f32,
                snapshot
                    .machine
                    .adapters
                    .iter()
                    .map(|a| a.rates[0] as f32)
                    .sum(),
                snapshot
                    .machine
                    .adapters
                    .iter()
                    .map(|a| a.rates[1] as f32)
                    .sum(),
            ],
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

fn throughput_ceiling(desktop: &Desktop, metric: usize) -> f32 {
    let history = &desktop.history;
    let end = history.back().map(|s| s.at).unwrap_or_else(Instant::now);
    history
        .iter()
        .rev()
        .take_while(|s| end.duration_since(s.at).as_secs() <= desktop.prefs.seconds)
        .map(|sample| sample.values[metric])
        .fold(1024.0_f32, f32::max)
        .log2()
        .ceil()
        .exp2()
}

fn trend(
    ui: &mut Ui,
    desktop: &Desktop,
    metric: usize,
    maximum: f32,
    color: Color32,
    palette: Palette,
    height: f32,
) {
    let history = &desktop.history;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    if !ui.is_rect_visible(area) {
        return;
    }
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
    let now = if desktop.prefs.smooth && !desktop.paused {
        Instant::now()
    } else {
        last.at
    };
    let point = |sample: &Sample| {
        let age = now.saturating_duration_since(sample.at).as_secs_f32();
        let fraction = (sample.values[metric] / maximum).clamp(0.0, 1.0);
        pos2(
            chart.right() - age / desktop.prefs.seconds as f32 * chart.width(),
            chart.bottom() - fraction * chart.height(),
        )
    };
    let mut fill = egui::Mesh::default();
    let tint = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 64);
    let segments = history
        .iter()
        .zip(history.iter().skip(1))
        .rev()
        .take_while(|(_, b)| {
            now.saturating_duration_since(b.at).as_secs_f32() <= desktop.prefs.seconds as f32
        });
    for (a, b) in segments.clone() {
        if !b.connected {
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
    for (a, b) in segments {
        if b.connected {
            painter.line_segment([point(a), point(b)], Stroke::new(1.5_f32, color));
        }
    }
    painter.circle_filled(point(last), 2.4, color);
}

struct TableColumns {
    widths: [f32; 9],
    height: f32,
}

impl TableColumns {
    fn new(width: f32, prefs: &Preferences) -> Self {
        let mut widths = if width >= 690. {
            [0., 66., 70., 98., 98., 98., 92., 88., 92.]
        } else {
            [0., 56., 58., 80., 80., 80., 82., 82., 80.]
        };
        for (size, visible) in widths[1..].iter_mut().zip(prefs.columns) {
            if !visible {
                *size = 0.;
            }
        }
        widths[0] = (width - widths.iter().sum::<f32>()).max(150.);
        Self {
            widths,
            height: if prefs.compact { 30. } else { ROW_HEIGHT },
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
    let (_, row) = ui.allocate_space(vec2(columns.widths.iter().sum(), columns.height));
    let response = ui.interact(row, ui.make_persistent_id(task.id), Sense::click());
    let values = [
        task.id.pid.to_string(),
        format!("{:.1}%", task.cpu),
        bytes(task.memory),
        bytes(task.read_per_sec),
        bytes(task.write_per_sec),
        task.status.clone(),
        task.parent.map_or_else(|| "—".into(), |v| v.to_string()),
        pages::duration(task.runtime),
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
        if columns.widths[index + 1] == 0. {
            continue;
        }
        let color = if index == 1 && task.cpu >= 1.0 {
            palette.accent
        } else {
            palette.muted
        };
        cell_label(
            ui,
            columns.cell(row, index + 1).shrink2(vec2(2.0, 0.0)),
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
            .max_rect(Rect::from_center_size(
                rect.center(),
                vec2(rect.width(), 16.),
            ))
            .layout(Layout::top_down(align)),
    );
    cell.add(
        egui::Label::new(egui::RichText::new(text).size(13.0).color(color))
            .truncate()
            .halign(align)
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
        let mut desktop = Desktop::new(true, texture, ctx.clone());
        desktop.paused = true;
        for (width, height) in [
            (620.0, 530.0),
            (850.0, 590.0),
            (999.0, 630.0),
            (1080.0, 630.0),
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
    fn page_content_and_controls_are_reachable_in_both_layouts() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        wiz_ui::configure_product_local(&ctx, Product::CoreWiz);
        let texture = ctx.load_texture(
            "mark",
            egui::ColorImage::filled([1, 1], Color32::WHITE),
            egui::TextureOptions::NEAREST,
        );
        let mut desktop = Desktop::new(true, texture, ctx.clone());
        desktop.paused = true;
        for width in [620., 1216.] {
            for (page, expected) in [
                (Page::Services, "Running only"),
                (Page::Storage, "Check SMART"),
                (Page::Network, "Receive"),
                (Page::Health, "Resource checks"),
                (Page::History, "Reset"),
                (Page::Performance, "Logical processors"),
                (Page::Settings, "Save settings"),
            ] {
                desktop.page = page;
                let frame = || egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 530.))),
                    ..Default::default()
                };
                let _ = ctx.run_ui(frame(), |ui| desktop.draw(ui));
                let output = ctx.run_ui(frame(), |ui| desktop.draw(ui));
                let tree = output.platform_output.accesskit_update.unwrap();
                assert!(
                    tree.nodes
                        .iter()
                        .any(|(_, node)| (node.label() == Some(expected)
                            || node.value() == Some(expected))
                            && node.bounds().is_some_and(|r| r.x0 >= 0.
                                && r.x1 <= f64::from(width)
                                && r.y0 >= 0.
                                && r.y1 <= 530.)),
                    "Missing or clipped {expected} at {width}"
                );
            }
        }
        assert!(!desktop.services.busy() && !desktop.smart.busy() && !desktop.volumes.busy());
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "Requires a live Linux host with systemd and mounted volumes"]
    fn read_linux_monitors() {
        let services = services::read().expect("query services");
        assert!(services.iter().any(|s| s.running() && s.pid > 0));
        assert!(services.iter().any(|s| !s.dependencies.is_empty()));
        assert!(storage::volumes().unwrap().iter().any(|d| d.total > 0));
        let mut engine = crate::engine::Engine::new();
        engine.network = sysinfo::Networks::new().ok();
        let data = engine.sample();
        assert!(!data.machine.cores.is_empty() && !data.machine.adapters.is_empty());
        Hardware::read().expect("probe hardware");
    }

    #[test]
    fn view_options_survive_a_round_trip_and_hide_columns() {
        let prefs = Preferences {
            interval: 500,
            compact: true,
            columns: [false, true, true, false, false, false, true, true],
            ..Preferences::default()
        };
        let decoded =
            serde_json::from_slice::<Preferences>(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert!(prefs == decoded);
        let table = TableColumns::new(700., &decoded);
        assert_eq!(table.widths[1], 0.);
        assert!(table.widths[7] > 0. && table.height < ROW_HEIGHT);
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

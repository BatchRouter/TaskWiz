use super::*;
use services::Service;

pub fn duration(seconds: u64) -> String {
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

pub fn section(ui: &mut Ui, p: Palette, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.add_space(4.);
    card(p).inner_margin(16).show(ui, |ui| {
        ui.set_width(ui.available_width());
        heading(ui, title, 17.);
        ui.add_space(2.);
        body(ui);
    });
}

pub fn search(ui: &mut Ui, query: &mut String, page: Page, hint: &str) -> bool {
    let width = (ui.available_width() - 62.).clamp(110., 236.);
    let mut changed = ui
        .add(
            wiz_ui::text_edit(ui, query)
                .id(Id::new(("search", page)))
                .desired_width(width)
                .hint_text(hint),
        )
        .on_hover_text("Search (Ctrl+F or ⌘F)")
        .changed();
    if !query.is_empty() && ui.add(Button::icon(Icon::Close, "Clear search")).clicked() {
        query.clear();
        changed = true;
    }
    changed
}

fn pair(ui: &mut Ui, label: &str, value: impl Into<String>, color: Color32) {
    let value = value.into();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.), Sense::hover());
    let mut left = rect;
    left.max.x = rect.center().x - 6.;
    let mut right = rect;
    right.min.x = rect.center().x + 6.;
    let text = wiz_ui::palette(ui.ctx()).text;
    cell_label(ui, left, label, Align::Min, text);
    cell_label(ui, right, &value, Align::Max, color);
}

fn bar(ui: &mut Ui, percent: f32, color: Color32) {
    ui.add(
        egui::ProgressBar::new((percent / 100.).clamp(0., 1.))
            .fill(color)
            .desired_height(7.),
    );
}

fn result<'a, T: Send + 'static>(ui: &mut Ui, probe: &'a Probe<T>, p: Palette) -> Option<&'a T> {
    if probe.busy() {
        wiz_ui::activity_bar(ui);
    }
    match probe.result.as_ref()? {
        Ok(v) => Some(v),
        Err(error) => {
            caption(ui, error, p.muted);
            None
        }
    }
}

struct Graphics {
    name: String,
    usage: Option<f32>,
    used: Option<u64>,
    total: Option<u64>,
}

pub struct Hardware {
    sensors: Vec<(String, f32, Option<f32>)>,
    graphics: Vec<Graphics>,
}
impl Hardware {
    pub fn demo() -> Self {
        Self {
            sensors: vec![
                ("CPU package".into(), 54., Some(98.)),
                ("Graphics".into(), 47., Some(90.)),
                ("Motherboard".into(), 35., None),
            ],
            graphics: vec![Graphics {
                name: "Demo graphics".into(),
                usage: Some(28.),
                used: Some(2 << 30),
                total: Some(8 << 30),
            }],
        }
    }
    pub fn read() -> Result<Self, String> {
        let sensors = sysinfo::Components::new_with_refreshed_list()
            .map(|list| {
                list.iter()
                    .filter_map(|s| Some((s.label().to_string(), s.temperature()?, s.critical())))
                    .collect()
            })
            .unwrap_or_default();
        let graphics = sysinfo::Gpus::new_with_refreshed_list()
            .map(|list| {
                #[cfg(windows)]
                let list = {
                    // Windows GPU utilization is a delta between two PDH samples.
                    let mut list = list;
                    std::thread::sleep(Duration::from_millis(500));
                    list.refresh(true);
                    list
                };
                list.iter()
                    .map(|g| Graphics {
                        name: g
                            .model()
                            .or_else(|| g.vendor())
                            .unwrap_or("GPU")
                            .to_string(),
                        usage: g.usage(),
                        used: g.used_memory(),
                        total: g.total_memory(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self { sensors, graphics })
    }
}

impl Desktop {
    pub fn show_page(&mut self, ui: &mut Ui, p: Palette) {
        if self.paused
            && matches!(
                self.page,
                Page::Storage | Page::Health | Page::Services | Page::Performance
            )
        {
            caption(
                ui,
                "Updates are paused. Resume to load fresh system data.",
                p.muted,
            );
        }
        egui::ScrollArea::vertical()
            .id_salt(("page-scroll", self.page))
            .auto_shrink([false, false])
            .show(ui, |ui| match self.page {
                Page::Settings => self.settings(ui, p),
                Page::Performance => self.performance(ui, p),
                Page::Network => self.network(ui, p),
                Page::History => self.app_history(ui, p),
                Page::Health => self.health(ui, p),
                Page::Storage => self.storage(ui, p),
                Page::Services => self.services(ui, p),
                Page::Processes => unreachable!(),
            });
    }

    fn charts(&self, ui: &mut Ui, p: Palette, first: usize) {
        ui.add_space(4.);
        ui.columns(2, |columns| {
            for (offset, ui) in columns.iter_mut().enumerate() {
                let i = first + offset;
                let title = [
                    "CPU",
                    "Physical memory",
                    "Process reads",
                    "Process writes",
                    "Receive",
                    "Send",
                ][i];
                let color = if offset == 0 {
                    p.accent
                } else {
                    Color32::from_rgb(146, 212, 169)
                };
                let max = if i < 2 {
                    100.
                } else {
                    throughput_ceiling(self, i)
                };
                card(p).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let value = self.history.back().map(|s| s.values[i]).unwrap_or_default();
                    heading(ui, title, 15.);
                    heading(
                        ui,
                        &if i < 2 {
                            format!("{value:.1}%")
                        } else {
                            format!("{}/s", bytes(value as u64))
                        },
                        22.,
                    );
                    trend(ui, self, i, max, color, p, 104.);
                    caption(
                        ui,
                        format!(
                            "{} s   ·   {}",
                            self.prefs.seconds,
                            if i < 2 {
                                "0 – 100%".into()
                            } else {
                                format!("Max {}/s", bytes(max as u64))
                            }
                        ),
                        p.muted,
                    );
                });
            }
        });
    }

    fn performance(&self, ui: &mut Ui, p: Palette) {
        heading(ui, "Performance", 25.);
        let Some(s) = &self.snapshot else {
            ui.label("Waiting for measurements…");
            return;
        };
        let m = &s.machine;
        caption(
            ui,
            format!("{}   ·   {} logical processors", m.processor, m.cores.len()),
            p.muted,
        );
        self.charts(ui, p, 0);
        section(ui, p, "Logical processors", |ui| {
            let max_cols = (ui.available_width() / 110.).floor().clamp(2., 8.) as usize;
            let cols = m
                .cores
                .len()
                .div_ceil(m.cores.len().div_ceil(max_cols).max(1))
                .max(1);
            for (row, chunk) in m.cores.chunks(cols).enumerate() {
                ui.columns(cols, |columns| {
                    for (n, (ui, usage)) in columns.iter_mut().zip(chunk).enumerate() {
                        caption(
                            ui,
                            format!("CPU {}    {:.0}%", row * cols + n, usage),
                            p.text,
                        );
                        bar(ui, *usage, p.accent);
                    }
                });
            }
        });
        section(ui, p, "System", |ui| {
            pair(
                ui,
                "Up time",
                m.uptime
                    .map(duration)
                    .unwrap_or_else(|| "Unavailable".into()),
                p.text,
            );
            pair(
                ui,
                "Memory in use",
                format!("{} of {}", bytes(s.memory_used), bytes(s.memory_total)),
                p.text,
            );
            pair(
                ui,
                "Swap in use",
                format!("{} of {}", bytes(m.swap.0), bytes(m.swap.1)),
                p.text,
            );
            pair(ui, "Processes", s.tasks.len().to_string(), p.text);
        });
        self.charts(ui, p, 2);
        section(ui, p, "Graphics", |ui| {
            if let Some(hw) = result(ui, &self.hardware, p) {
                if hw.graphics.is_empty() {
                    caption(ui, "No graphics counters available.", p.muted);
                }
                for Graphics {
                    name,
                    usage,
                    used,
                    total,
                } in &hw.graphics
                {
                    pair(
                        ui,
                        name,
                        usage.map_or_else(|| "Usage unavailable".into(), |v| format!("{v:.1}%")),
                        p.text,
                    );
                    if let (Some(used), Some(total)) = (used, total) {
                        pair(
                            ui,
                            "Graphics memory",
                            format!("{} of {}", bytes(*used), bytes(*total)),
                            p.muted,
                        );
                    }
                }
            }
        });
    }

    fn network(&mut self, ui: &mut Ui, p: Palette) {
        ui.horizontal(|ui| {
            heading(ui, "Network", 25.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                search(
                    ui,
                    &mut self.adapter_query,
                    Page::Network,
                    "Find an adapter",
                );
            });
        });
        let Some(s) = &self.snapshot else {
            ui.label("Waiting for measurements…");
            return;
        };
        if s.machine.adapters.is_empty() {
            ui.label("No network interfaces available.");
            return;
        }
        caption(
            ui,
            "Traffic across all interfaces, including virtual adapters",
            p.muted,
        );
        self.charts(ui, p, 4);
        let q = self.adapter_query.trim().to_lowercase();
        let mut count = 0;
        for a in &s.machine.adapters {
            if !a.name.to_lowercase().contains(&q) {
                continue;
            }
            count += 1;
            section(ui, p, &a.name, |ui| {
                caption(ui, format!("{}    {}", a.state, a.addresses), p.muted);
                pair(
                    ui,
                    "Receive / send",
                    format!("{}/s   /   {}/s", bytes(a.rates[0]), bytes(a.rates[1])),
                    p.accent,
                );
                pair(
                    ui,
                    "Total received / sent",
                    format!("{}   /   {}", bytes(a.totals[0]), bytes(a.totals[1])),
                    p.text,
                );
                pair(
                    ui,
                    "Receive / send errors",
                    format!("{}   /   {}", a.errors[0], a.errors[1]),
                    p.text,
                );
            });
        }
        if count == 0 {
            ui.label("No matching adapters.");
        }
    }

    fn app_history(&mut self, ui: &mut Ui, p: Palette) {
        ui.horizontal(|ui| {
            heading(ui, "App history", 25.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::secondary(Icon::Refresh, "Reset")).clicked() {
                    self.apps.clear();
                    self.reset_usage = true;
                }
                search(ui, &mut self.history_query, Page::History, "Find an app");
            });
        });
        caption(
            ui,
            "Activity observed since launch or reset, grouped by process name. Peak memory is for one instance.",
            p.muted,
        );
        let q = self.history_query.trim().to_lowercase();
        let mut rows: Vec<_> = self
            .apps
            .iter()
            .filter(|(k, _)| k.to_lowercase().contains(&q))
            .collect();
        let key = |v: &history::Usage| {
            if self.history_sort == 3 {
                v.peak
            } else {
                v.totals[self.history_sort]
            }
        };
        rows.sort_by(|(a, x), (b, y)| key(y).cmp(&key(x)).then(a.cmp(b)));
        section(ui, p, "Resource totals", |ui| {
            let width = ui.available_width();
            let value = (width * 0.175).min(142.);
            let (mut cell, _) = ui.allocate_exact_size(vec2(width, 32.), Sense::hover());
            cell.max.x -= value * 4.;
            cell_label(ui, cell, "Name", Align::Min, p.muted);
            for (i, label) in ["CPU time", "Read", "Written", "Peak RAM"]
                .into_iter()
                .enumerate()
            {
                cell.min.x = cell.max.x;
                cell.max.x += value;
                let label = fonts::weight(ui.ctx(), label, fonts::LABEL)
                    .size(12.)
                    .color(if i == self.history_sort {
                        p.accent
                    } else {
                        p.muted
                    });
                if ui
                    .put(cell, egui::Button::new(label).frame(false))
                    .clicked()
                {
                    self.history_sort = i;
                }
            }
            ui.separator();
            for (name, app) in &rows {
                let (rect, _) = ui.allocate_exact_size(vec2(width, 26.), Sense::hover());
                let mut cell = rect;
                cell.max.x -= value * 4.;
                cell_label(ui, cell, name, Align::Min, p.text);
                for (i, text) in [
                    duration(app.totals[0] / 1000),
                    bytes(app.totals[1]),
                    bytes(app.totals[2]),
                    bytes(app.peak),
                ]
                .iter()
                .enumerate()
                {
                    cell.min.x = cell.max.x;
                    cell.max.x += value;
                    cell_label(
                        ui,
                        cell,
                        text,
                        Align::Center,
                        if i == self.history_sort {
                            p.accent
                        } else {
                            p.muted
                        },
                    );
                }
            }
            if rows.is_empty() {
                caption(ui, "No matching activity recorded.", p.muted);
            }
        });
    }

    fn storage(&mut self, ui: &mut Ui, p: Palette) {
        ui.horizontal(|ui| {
            heading(ui, "Storage", 25.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let enabled = !self.demo && !self.paused;
                if ui
                    .add_enabled(
                        enabled && !self.smart.busy(),
                        Button::primary(Icon::Test, "Check SMART"),
                    )
                    .clicked()
                {
                    self.smart.poll(ui.ctx(), true, storage::smart);
                }
                if ui
                    .add_enabled(
                        enabled && !self.volumes.busy(),
                        Button::secondary(Icon::Refresh, "Refresh"),
                    )
                    .clicked()
                {
                    self.volumes.poll(ui.ctx(), true, storage::volumes);
                }
            });
        });
        caption(
            ui,
            format!(
                "Capacity warnings start at {}% used. Change this in Settings.",
                self.prefs.warn
            ),
            p.muted,
        );
        section(ui, p, "Mounted volumes", |ui| {
            if let Some(list) = result(ui, &self.volumes, p) {
                for (i, d) in list.iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    let percent = d.used_percent();
                    let warn = percent.is_some_and(|v| v >= self.prefs.warn as f32);
                    let color = if warn {
                        ui.visuals().warn_fg_color
                    } else {
                        p.accent
                    };
                    pair(
                        ui,
                        &d.mount,
                        percent.map_or_else(
                            || "Capacity unavailable".into(),
                            |v| {
                                format!(
                                    "{}{v:.1}% used",
                                    if warn { "Low space   ·   " } else { "" }
                                )
                            },
                        ),
                        color,
                    );
                    if let Some(v) = percent {
                        bar(ui, v, color);
                        caption(
                            ui,
                            format!(
                                "{} available of {}   ·   {}",
                                bytes(d.free),
                                bytes(d.total),
                                d.detail
                            ),
                            p.muted,
                        );
                    } else {
                        caption(ui, &d.detail, p.muted);
                    }
                    if let Some([read, written]) = d.io {
                        caption(
                            ui,
                            format!(
                                "Device counters   ·   {} read   ·   {} written",
                                bytes(read),
                                bytes(written)
                            ),
                            p.muted,
                        );
                    }
                }
            }
        });
        section(ui, p, "Physical drives  ·  SMART", |ui| {
            caption(
                ui,
                "Read drive-reported health with smartctl. This does not start a self-test.",
                p.muted,
            );
            if let Some(time) = self.smart.updated {
                caption(
                    ui,
                    format!("Last check {} s ago", time.elapsed().as_secs()),
                    p.muted,
                );
            }
            if let Some(list) = result(ui, &self.smart, p) {
                for d in list {
                    ui.separator();
                    let (label, color) = match d.passed {
                        Some(true) => ("Passed", p.accent),
                        Some(false) => ("Failed", ui.visuals().error_fg_color),
                        None => ("Unavailable", p.muted),
                    };
                    pair(ui, &d.name, label, color);
                    if !d.detail.is_empty() {
                        caption(ui, &d.detail, p.muted);
                    }
                }
            } else if self.smart.result.is_none() && !self.smart.busy() {
                caption(
                    ui,
                    "No check yet. Select Check SMART to read accessible drives.",
                    p.text,
                );
            }
        });
    }

    fn health(&self, ui: &mut Ui, p: Palette) {
        heading(ui, "Health", 25.);
        section(ui, p, "Resource checks", |ui| {
            if let Some(s) = &self.snapshot {
                if s.memory_total != 0 {
                    let available = s.memory_total.saturating_sub(s.memory_used);
                    pair(
                        ui,
                        "Memory available",
                        bytes(available),
                        if available < s.memory_total / 10 {
                            ui.visuals().warn_fg_color
                        } else {
                            p.text
                        },
                    );
                }
                let errors: u64 = s
                    .machine
                    .adapters
                    .iter()
                    .flat_map(|a| a.errors)
                    .fold(0, u64::saturating_add);
                if !s.machine.adapters.is_empty() {
                    pair(
                        ui,
                        "Network errors since interface start",
                        errors.to_string(),
                        p.text,
                    );
                }
            }
            if let Some(list) = result(ui, &self.volumes, p) {
                for v in list {
                    if let Some(used) = v.used_percent() {
                        let warn = used >= self.prefs.warn as f32;
                        pair(
                            ui,
                            &v.mount,
                            format!(
                                "{}{used:.1}% used",
                                if warn { "Low space   ·   " } else { "" }
                            ),
                            if warn {
                                ui.visuals().warn_fg_color
                            } else {
                                p.accent
                            },
                        );
                    }
                }
            }
            if let Some(list) = result(ui, &self.smart, p) {
                let failed = list.iter().filter(|d| d.passed == Some(false)).count();
                let unknown = list.iter().filter(|d| d.passed.is_none()).count();
                pair(
                    ui,
                    "Last SMART check",
                    format!("{failed} failed   ·   {unknown} unavailable"),
                    if failed > 0 {
                        ui.visuals().error_fg_color
                    } else {
                        p.text
                    },
                );
            } else if self.smart.result.is_none() {
                caption(ui, "Open Storage to check SMART status.", p.muted);
            }
        });
        section(ui, p, "Temperatures", |ui| {
            if let Some(h) = result(ui, &self.hardware, p) {
                if h.sensors.is_empty() {
                    caption(ui, "No accessible temperature sensors.", p.muted);
                }
                for (label, temp, limit) in &h.sensors {
                    let warn = limit.is_some_and(|max| *temp >= max);
                    pair(
                        ui,
                        label,
                        format!(
                            "{temp:.1} °C{}",
                            limit.map_or_else(String::new, |v| format!(
                                "   ·   Critical at {v:.0} °C"
                            ))
                        ),
                        if warn {
                            ui.visuals().error_fg_color
                        } else {
                            p.text
                        },
                    );
                }
            }
        });
    }
}

impl Desktop {
    fn services(&mut self, ui: &mut Ui, p: Palette) {
        ui.horizontal(|ui| {
            heading(ui, "Services", 25.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !self.paused && !self.demo && !self.services.busy(),
                        Button::secondary(Icon::Refresh, "Refresh"),
                    )
                    .clicked()
                {
                    self.services.poll(ui.ctx(), true, services::read);
                }
                search(
                    ui,
                    &mut self.service_query,
                    Page::Services,
                    "Service or PID",
                );
            });
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(Button::tab(self.service_tree, Icon::Link, "Tree"))
                .clicked()
            {
                self.service_tree = true;
            }
            if ui
                .add(Button::tab(!self.service_tree, Icon::List, "List"))
                .clicked()
            {
                self.service_tree = false;
            }
            wiz_ui::switch(ui, &mut self.prefs.running, "Running only");
        });
        let Some(list) = result(ui, &self.services, p) else {
            return;
        };
        let query = self.service_query.trim().to_lowercase();
        let visible: Vec<_> = list
            .iter()
            .filter(|s| (!self.prefs.running || s.running()) && s.matches(&query))
            .collect();
        let service_age = self
            .services
            .updated
            .zip(self.history.back())
            .map_or(0, |(t, sample)| {
                sample.at.saturating_duration_since(t).as_secs()
            });
        let mut tree = ServiceTree {
            by_name: list.iter().map(|s| (s.name.as_str(), s)).collect(),
            tasks: self
                .snapshot
                .iter()
                .flat_map(|s| &s.tasks)
                // Never offer a process that started after this service snapshot.
                .filter(|t| self.demo || t.runtime >= service_age)
                .map(|t| (t.id.pid, t))
                .collect(),
            selected: None,
            p,
        };
        caption(
            ui,
            format!(
                "{} of {} services   ·   {}",
                visible.len(),
                list.len(),
                if self.service_tree {
                    "Expand a service to see its process and connections."
                } else {
                    "Select a PID to inspect its process."
                }
            ),
            p.muted,
        );
        if visible.is_empty() {
            ui.label("No services match these filters.");
        } else {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.;
                for (i, s) in visible.iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    ui.push_id(&s.name, |ui| {
                        if self.service_tree {
                            tree.branch(ui, s, &mut Vec::new(), self.demo && s.name == "Backup");
                        } else {
                            ui.horizontal(|ui| {
                                tree.pid(ui, s);
                                service_label(ui, s, p);
                            });
                            caption(ui, &s.description, p.muted);
                        }
                    });
                }
            });
        }
        if let Some(id) = tree.selected {
            self.selection = Some(id);
            self.query = id.pid.to_string();
            self.dirty = true;
            self.page = Page::Processes;
            self.compact_details =
                !self.prefs.details || ui.ctx().content_rect().width() < WIDE_LAYOUT;
        }
    }
}

fn service_label(ui: &mut Ui, s: &Service, p: Palette) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        caption(
            ui,
            &s.state,
            if s.running() {
                p.accent
            } else if s.state == "failed" {
                ui.visuals().error_fg_color
            } else {
                p.muted
            },
        );
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add(egui::Label::new(fonts::weight(ui.ctx(), &s.name, fonts::LABEL)).truncate())
                .on_hover_text(&s.description);
        });
    });
}

struct ServiceTree<'a> {
    by_name: HashMap<&'a str, &'a Service>,
    tasks: HashMap<u32, &'a Task>,
    selected: Option<Identity>,
    p: Palette,
}

impl<'a> ServiceTree<'a> {
    fn pid(&mut self, ui: &mut Ui, s: &Service) {
        if s.pid == 0 {
            caption(ui, "No PID", self.p.muted);
            return;
        }
        let task = self.tasks.get(&s.pid);
        if ui
            .add_enabled(
                task.is_some(),
                Button::quiet(Icon::Application, &format!("PID {}", s.pid)),
            )
            .on_disabled_hover_text("Process no longer visible")
            .clicked()
        {
            self.selected = task.map(|t| t.id);
        }
    }
    fn branch(&mut self, ui: &mut Ui, s: &'a Service, path: &mut Vec<&'a str>, open: bool) {
        let id = ui.make_persistent_id("branch");
        let p = self.p;
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open)
            .show_header(ui, |ui| {
                wiz_ui::icons::show(ui, Icon::Link, 16., p.muted);
                service_label(ui, s, p);
            })
            .body(|ui| {
                caption(ui, &s.description, p.muted);
                if s.pid > 0 {
                    ui.horizontal(|ui| {
                        self.pid(ui, s);
                        if let Some(t) = self.tasks.get(&s.pid) {
                            ui.add(
                                egui::Label::new(format!(
                                    "{}    {:.1}% CPU    {}",
                                    t.name,
                                    t.cpu,
                                    bytes(t.memory)
                                ))
                                .truncate(),
                            );
                        }
                    });
                }
                path.push(&s.name);
                if !s.dependencies.is_empty() {
                    caption(ui, "Dependencies", p.muted);
                    for dep in &s.dependencies {
                        if path.contains(&dep.as_str()) {
                            caption(ui, format!("{dep}  ·  Already shown"), p.muted);
                        } else if let Some(&next) = self.by_name.get(dep.as_str()) {
                            if path.len() < 8 && ui.available_width() > 320. {
                                ui.push_id(dep, |ui| self.branch(ui, next, path, false));
                            } else {
                                pair(ui, dep, &next.state, p.muted);
                            }
                        } else {
                            caption(ui, format!("{dep}  ·  Not listed"), p.muted);
                        }
                    }
                }
                path.pop();
                for (label, names) in [
                    (
                        "Used by",
                        self.by_name
                            .values()
                            .filter(|v| v.dependencies.contains(&s.name))
                            .map(|v| v.name.as_str())
                            .collect::<Vec<_>>(),
                    ),
                    (
                        "Same process",
                        self.by_name
                            .values()
                            .filter(|v| s.pid > 0 && v.pid == s.pid && v.name != s.name)
                            .map(|v| v.name.as_str())
                            .collect(),
                    ),
                ] {
                    if !names.is_empty() {
                        let mut names = names;
                        names.sort();
                        caption(ui, format!("{label}   ·   {}", names.join(", ")), p.muted);
                    }
                }
            });
    }
}

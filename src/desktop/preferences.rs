use super::*;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, Hash)]
pub enum Page {
    #[default]
    Processes,
    Performance,
    History,
    Services,
    Storage,
    Network,
    Health,
    Settings,
}

impl Page {
    const ALL: [(Self, Icon, &str); 8] = [
        (Self::Processes, Icon::Application, "Processes"),
        (Self::Performance, Icon::Map, "Performance"),
        (Self::History, Icon::Recent, "App history"),
        (Self::Services, Icon::Link, "Services"),
        (Self::Storage, Icon::Drive, "Storage"),
        (Self::Network, Icon::Network, "Network"),
        (Self::Health, Icon::Test, "Health"),
        (Self::Settings, Icon::Settings, "Settings"),
    ];
}

#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub interval: u64,
    pub seconds: u64,
    pub columns: [bool; 8],
    pub compact: bool,
    pub sidebar: bool,
    pub charts: bool,
    pub details: bool,
    pub smooth: bool,
    pub running: bool,
    pub warn: u8,
    pub start: Page,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            interval: 1000,
            seconds: 60,
            columns: [true, true, true, true, true, false, false, false],
            compact: false,
            sidebar: true,
            charts: true,
            details: true,
            smooth: true,
            running: true,
            warn: 90,
            start: Page::Processes,
        }
    }
}

fn path() -> Option<PathBuf> {
    let dir = |key| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    #[cfg(windows)]
    let base = dir("LOCALAPPDATA");
    #[cfg(target_os = "macos")]
    let base = dir("HOME").map(|p| p.join("Library/Application Support"));
    #[cfg(not(any(windows, target_os = "macos")))]
    let base = dir("XDG_CONFIG_HOME").or_else(|| dir("HOME").map(|p| p.join(".config")));
    base.map(|p| p.join("TaskWiz").join("view.json"))
}

impl Preferences {
    pub fn load(demo: bool) -> Self {
        if demo {
            return Self::default();
        }
        let mut prefs: Self = path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or_default();
        if !matches!(prefs.interval, 500 | 1000 | 2000 | 5000) {
            prefs.interval = 1000;
        }
        if !matches!(prefs.seconds, 30 | 60 | 300) {
            prefs.seconds = 60;
        }
        prefs.warn = prefs.warn.clamp(50, 99);
        prefs
    }

    fn save(&self) -> std::io::Result<()> {
        let path =
            path().ok_or_else(|| std::io::Error::other("No settings directory available"))?;
        self.save_to(&path)
    }

    fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        use std::{fs, io::Write};
        let directory = path.parent().unwrap();
        fs::create_dir_all(directory)?;
        let data = serde_json::to_vec_pretty(self)?;
        let tmp = directory.join(format!(
            ".view-{}-{}.tmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let mut file = fs::File::create_new(&tmp)?;
        let written = file.write_all(&data).and_then(|_| file.sync_all());
        drop(file);
        let result = written.and_then(|_| fs::rename(&tmp, path));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }

    pub fn column_options(&mut self, ui: &mut Ui) {
        for (field, label) in self.columns.iter_mut().zip([
            "PID",
            "CPU",
            "Memory",
            "Read/s",
            "Write/s",
            "Status",
            "Parent PID",
            "Run time",
        ]) {
            wiz_ui::checkbox(ui, field, label);
        }
    }
}

impl Desktop {
    pub fn navigation(&mut self, root: &mut Ui, p: Palette) {
        let narrow = root.available_width() < 970.0 || !self.prefs.sidebar;
        let width = if narrow { 52.0 } else { 166.0 };
        egui::Panel::left("pages")
            .exact_size(width)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(p.panel)
                    .inner_margin(Margin::symmetric(10, 16)),
            )
            .show_inside(root, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                for (page, icon, title) in Page::ALL {
                    if page == Page::Settings {
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);
                    }
                    let button = Button::tab(self.page == page, icon, title);
                    if ui
                        .add(if narrow { button.icon_only() } else { button })
                        .clicked()
                    {
                        self.page = page;
                    }
                }
            });
    }

    pub fn settings(&mut self, ui: &mut Ui, p: Palette) {
        ui.horizontal(|ui| {
            heading(ui, "Settings", 25.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(!self.demo, Button::primary(Icon::Check, "Save settings"))
                    .on_disabled_hover_text("Demo changes last until you close TaskWiz.")
                    .clicked()
                {
                    self.notice = Some(match self.prefs.save() {
                        Ok(()) => ("View settings saved.".into(), false),
                        Err(e) => (format!("Could not save settings. {e}"), true),
                    });
                }
                if ui.add(Button::quiet(Icon::Recovery, "Defaults")).clicked() {
                    self.prefs = Preferences::default();
                }
            });
        });
        caption(
            ui,
            if self.demo {
                "Demo settings apply to this window only."
            } else {
                "Changes apply now. Save to use them next time."
            },
            p.muted,
        );
        section(ui, p, "Live updates", |ui| {
            ui.horizontal_wrapped(|ui| {
                for (ms, name) in [(500, "0.5 s"), (1000, "1 s"), (2000, "2 s"), (5000, "5 s")] {
                    wiz_ui::radio_value(ui, &mut self.prefs.interval, ms, name);
                }
            });
            wiz_ui::switch(ui, &mut self.prefs.smooth, "Smooth chart scrolling");
            heading(ui, "Chart history", 15.);
            ui.horizontal_wrapped(|ui| {
                for (s, name) in [(30, "30 seconds"), (60, "1 minute"), (300, "5 minutes")] {
                    wiz_ui::radio_value(ui, &mut self.prefs.seconds, s, name);
                }
            });
        });
        section(ui, p, "Process list", |ui| {
            wiz_ui::switch(ui, &mut self.prefs.compact, "Compact rows");
            wiz_ui::switch(ui, &mut self.prefs.charts, "Activity charts");
            wiz_ui::switch(ui, &mut self.prefs.details, "Details pane in wide windows");
            heading(ui, "Visible columns", 15.);
            ui.horizontal_wrapped(|ui| self.prefs.column_options(ui));
        });
        section(ui, p, "Navigation and alerts", |ui| {
            wiz_ui::switch(
                ui,
                &mut self.prefs.sidebar,
                "Show page names in wide windows",
            );
            wiz_ui::switch(ui, &mut self.prefs.running, "Show running services only");
            ui.horizontal(|ui| {
                ui.label("Warn when a volume reaches");
                ui.add(egui::Slider::new(&mut self.prefs.warn, 50..=99).suffix("%"));
            });
            heading(ui, "Open TaskWiz on", 15.);
            ui.horizontal_wrapped(|ui| {
                for (page, _, title) in Page::ALL.into_iter().take(7) {
                    wiz_ui::radio_value(ui, &mut self.prefs.start, page, title);
                }
            });
        });
    }
}

#[test]
fn settings_replace_complete_files_and_clean_up_failed_writes() {
    let dir = std::env::temp_dir().join(format!("taskwiz-prefs-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("view.json");
    Preferences::default().save_to(&path).unwrap();
    let next = Preferences {
        interval: 500,
        ..Default::default()
    };
    next.save_to(&path).unwrap();
    assert!(serde_json::from_slice::<Preferences>(&std::fs::read(&path).unwrap()).unwrap() == next);
    let collision = dir.join("directory");
    std::fs::create_dir(&collision).unwrap();
    assert!(next.save_to(&collision).is_err());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

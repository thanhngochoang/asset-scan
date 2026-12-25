//! Tabs, details and everything that happens on a click.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use assetscan_agent::platform;
use assetscan_console::discover::{Device, Progress, discover};
use assetscan_console::inbox::{self, Computer, Inbox, Product};
use assetscan_console::ranges;
use assetscan_console::reconcile::{Row, Status, age_in_days, identity, reconcile};
use assetscan_console::report;
use assetscan_console::settings::Settings;
use assetscan_core::import::Category;
use assetscan_ui::egui::{
    self, Align, CentralPanel, DragValue, Layout, Panel, ProgressBar, RichText, ScrollArea,
    TextEdit, Ui,
};
use assetscan_ui::{Job, Tone, card, finished, notice, pick_folder, primary_button, properties};

use crate::table::View;

const CRASHED: &str = "An unexpected error occurred. Please start AssetScan Console again.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Computers,
    Software,
    Network,
    Settings,
}

type LoadResult = Result<(Inbox, Vec<Product>), String>;

pub struct App {
    context: egui::Context,
    settings: Settings,
    tab: Tab,
    inbox: Inbox,
    products: Vec<Product>,
    /// Devices of the last search.
    devices: Option<Vec<Device>>,
    found: Vec<Row>,
    computers_view: View,
    software_view: View,
    network_view: View,
    detail_filter: String,
    loading: Option<Job<LoadResult>>,
    searching: Option<Search>,
    exporting: Option<Job<Result<PathBuf, String>>>,
    message: Option<(Tone, String)>,
}

struct Search {
    job: Option<Job<Vec<Device>>>,
    progress: Arc<Progress>,
    addresses: usize,
}

enum Action {
    ChooseInbox,
    Reload,
    Search,
    Cancel,
    Export,
    Ignore(String, bool),
    ShowComputer(usize),
}

fn load(folder: &str) -> LoadResult {
    let explain = |error: &dyn std::fmt::Display| format!("Cannot read {folder}: {error}");
    let path = platform::open_destination(folder, true).map_err(|error| explain(&error))?;
    let inbox = inbox::load(&path).map_err(|error| explain(&error))?;
    let products = inbox::products(&inbox.computers);
    Ok((inbox, products))
}

impl App {
    pub fn new(context: &egui::Context) -> Self {
        let (mut settings, message) = match Settings::load() {
            Ok(settings) => (settings, None),
            Err(error) => (Settings::default(), Some((Tone::Bad, error))),
        };
        if settings.ranges.is_empty() {
            settings.ranges = ranges::own_network().unwrap_or_default();
        }
        let mut app = Self {
            context: context.clone(),
            settings,
            tab: Tab::Computers,
            inbox: Inbox::default(),
            products: Vec::new(),
            devices: None,
            found: Vec::new(),
            computers_view: View::new(&[90.0, 150.0, 110.0, 190.0, 170.0, 110.0, 80.0, 150.0]),
            software_view: View::new(&[320.0, 220.0, 260.0]),
            network_view: View::new(&[90.0, 120.0, 170.0, 160.0, 120.0, 90.0, 150.0]),
            detail_filter: String::new(),
            loading: None,
            searching: None,
            exporting: None,
            message,
        };
        app.reload();
        app
    }

    fn reload(&mut self) {
        if !self.settings.inbox.is_empty() {
            let folder = self.settings.inbox.clone();
            self.loading = Some(Job::start(&self.context, move || load(&folder)));
        }
    }

    fn save(&mut self) {
        if let Err(error) = self.settings.save() {
            self.message = Some((Tone::Bad, format!("Cannot save the settings: {error}")));
        }
    }

    fn compare(&mut self) {
        let today = platform::now();
        let stale_days = i64::from(self.settings.stale_days);
        let is_stale = |c: &Computer| age_in_days(c.file.collected_at, today) > stale_days;
        if let Some(devices) = &self.devices {
            let computers = &self.inbox.computers;
            self.found = reconcile(devices, computers, &self.settings.ignored, is_stale);
            self.network_view
                .set(report::network(&self.found, computers));
        }
    }

    fn receive(&mut self) {
        if let Some(result) = finished(&mut self.loading) {
            match result.unwrap_or_else(|()| Err(CRASHED.into())) {
                Ok((inbox, products)) => {
                    let today = platform::now();
                    self.computers_view
                        .set(report::computers(&inbox.computers, today));
                    self.software_view.set(report::software(&products));
                    self.message = (!inbox.problems.is_empty()).then(|| {
                        let count = inbox.problems.len();
                        let first = inbox.problems.iter().take(3).cloned().collect::<Vec<_>>();
                        let text = format!("{count} files cannot be used. {}", first.join("; "));
                        (Tone::Warning, text)
                    });
                    self.inbox = inbox;
                    self.products = products;
                    self.compare();
                }
                Err(error) => self.message = Some((Tone::Bad, error)),
            }
        }
        if let Some(search) = &mut self.searching {
            if let Some(result) = finished(&mut search.job) {
                let cancelled = search.progress.cancelled.load(Ordering::Relaxed);
                self.searching = None;
                match result {
                    // An incomplete list would look like missing computers.
                    Ok(_) if cancelled => {}
                    Ok(devices) => {
                        self.devices = Some(devices);
                        self.compare();
                    }
                    Err(()) => self.message = Some((Tone::Bad, CRASHED.into())),
                }
            } else {
                self.context
                    .request_repaint_after(Duration::from_millis(200));
            }
        }
        if let Some(result) = finished(&mut self.exporting) {
            self.message = Some(match result.unwrap_or_else(|()| Err(CRASHED.into())) {
                Ok(folder) => {
                    let text = format!("Saved report.xlsx and report.html in {}", folder.display());
                    (Tone::Good, text)
                }
                Err(error) => (Tone::Bad, error),
            });
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::ChooseInbox => {
                if let Some(folder) = pick_folder("Folder that receives the inventories") {
                    self.settings.inbox = folder.to_string_lossy().into_owned();
                    self.message = None;
                    self.save();
                    self.reload();
                }
            }
            Action::Reload => {
                self.save();
                self.reload();
            }
            Action::Search => match ranges::parse(&self.settings.ranges) {
                Ok(addresses) => {
                    self.message = None;
                    self.save();
                    let progress = Arc::new(Progress::default());
                    let shared = progress.clone();
                    self.searching = Some(Search {
                        addresses: addresses.len(),
                        job: Some(Job::start(&self.context, move || {
                            discover(&addresses, &shared)
                        })),
                        progress,
                    });
                }
                Err(error) => self.message = Some((Tone::Bad, error.to_string())),
            },
            Action::Cancel => {
                if let Some(search) = &self.searching {
                    search.progress.cancelled.store(true, Ordering::Relaxed);
                }
            }
            Action::Export => {
                if let Some(folder) = pick_folder("Folder for the report") {
                    self.export(folder);
                }
            }
            Action::Ignore(device, ignore) => {
                if ignore {
                    self.settings.ignored.insert(device);
                } else {
                    self.settings.ignored.remove(&device);
                }
                self.save();
                self.compare();
            }
            Action::ShowComputer(index) => {
                self.computers_view.selected = Some(index);
                self.tab = Tab::Computers;
            }
        }
    }

    fn export(&mut self, folder: PathBuf) {
        let (inbox, products) = (self.inbox.clone(), self.products.clone());
        let found = self.devices.is_some().then(|| self.found.clone());
        self.exporting = Some(Job::start(&self.context, move || {
            // A folder of its own never overwrites anything else.
            let now = platform::now();
            let folder = folder.join(format!("AssetScan report {}", now.compact()));
            report::write(&folder, &inbox, &products, found.as_deref(), now)
                .map(|()| folder.clone())
                .map_err(|error| format!("Cannot write to {}: {error}", folder.display()))
        }));
    }

    fn navigation(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        ui.horizontal(|ui| {
            for (tab, name) in [
                (Tab::Computers, "Computers"),
                (Tab::Software, "Software"),
                (Tab::Network, "Network"),
                (Tab::Settings, "Settings"),
            ] {
                let text = RichText::new(name).size(15.0);
                if ui.selectable_label(self.tab == tab, text).clicked() {
                    self.tab = tab;
                    self.detail_filter.clear();
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let idle = self.loading.is_none() && self.exporting.is_none();
                let has_data = !self.inbox.computers.is_empty() || self.devices.is_some();
                if ui
                    .add_enabled(idle && has_data, egui::Button::new("Export report…"))
                    .clicked()
                {
                    *action = Some(Action::Export);
                }
                let has_inbox = !self.settings.inbox.is_empty();
                if ui
                    .add_enabled(idle && has_inbox, egui::Button::new("Refresh"))
                    .clicked()
                {
                    *action = Some(Action::Reload);
                }
                if !idle {
                    ui.spinner();
                }
            });
        });
    }

    fn computers_tab(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        if self.settings.inbox.is_empty() {
            welcome(ui, action);
            return;
        }
        if let Some(computer) = self
            .computers_view
            .selected
            .and_then(|index| self.inbox.computers.get(index))
        {
            details(ui, |ui| {
                computer_details(ui, computer, &mut self.detail_filter)
            });
        }
        CentralPanel::default().show(ui, |ui| {
            self.computers_view.toolbar(ui, |_| ());
            if self.inbox.computers.is_empty() && self.loading.is_none() {
                ui.weak("No inventory has arrived in this folder yet.");
                return;
            }
            self.computers_view.show(ui, "computers", |_| None);
        });
    }

    fn software_tab(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        if let Some(product) = self
            .software_view
            .selected
            .and_then(|index| self.products.get(index))
        {
            let computers = &self.inbox.computers;
            details(ui, |ui| {
                ui.heading(&product.name);
                ui.weak(&product.vendor);
                for (version, users) in &product.versions {
                    ui.add_space(8.0);
                    let version = if version.is_empty() {
                        "No version"
                    } else {
                        version
                    };
                    ui.strong(format!("{version} ({})", users.len()));
                    for index in users {
                        if ui.link(computers[*index].name()).clicked() {
                            *action = Some(Action::ShowComputer(*index));
                        }
                    }
                }
            });
        }
        CentralPanel::default().show(ui, |ui| {
            self.software_view.toolbar(ui, |_| ());
            self.software_view.show(ui, "software", |_| None);
        });
    }

    fn network_tab(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        if let Some(index) = self.network_view.selected {
            let computers = &self.inbox.computers;
            details(ui, |ui| match self.found.get(index) {
                Some(row) => device_details(ui, row, computers, action),
                None => {
                    let missing = report::not_seen(&self.found, computers);
                    if let Some(index) = missing.get(index - self.found.len()) {
                        ui.heading(computers[*index].name());
                        ui.label("It has an inventory but did not answer. It may be switched off.");
                        if ui.button("Show computer").clicked() {
                            *action = Some(Action::ShowComputer(*index));
                        }
                    }
                }
            });
        }
        CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Network");
                let idle = self.searching.is_none();
                let field = TextEdit::singleline(&mut self.settings.ranges)
                    .hint_text("192.168.1.0/24, 192.168.2.10-50")
                    .margin(egui::vec2(8.0, 6.0))
                    .desired_width(320.0);
                ui.add_enabled(idle, field);
                if let Some(search) = &self.searching {
                    if ui.button("Cancel").clicked() {
                        *action = Some(Action::Cancel);
                    }
                    let done = search.progress.done.load(Ordering::Relaxed);
                    let share = done as f32 / (2 * search.addresses) as f32;
                    ui.add(ProgressBar::new(share).desired_width(200.0));
                } else if primary_button(ui, "Search").clicked() {
                    *action = Some(Action::Search);
                }
            });
            if self.devices.is_none() {
                ui.weak(
                    "Finds every device that is switched on and shows which computers have not \
                     sent an inventory. Search only networks that you manage.",
                );
                return;
            }
            ui.strong(report::summary(&self.found, &self.inbox.computers));
            self.network_view.toolbar(ui, |_| ());
            self.network_view.show(ui, "network", tone);
        });
    }

    fn settings_tab(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        CentralPanel::default().show(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(720.0);
                card(ui, |ui| {
                    ui.strong("Folder that receives the inventories");
                    ui.horizontal(|ui| {
                        ui.label(match self.settings.inbox.as_str() {
                            "" => "Not chosen yet",
                            folder => folder,
                        });
                        if ui.button("Choose…").clicked() {
                            *action = Some(Action::ChooseInbox);
                        }
                    });
                });
                card(ui, |ui| {
                    ui.strong("Old inventories");
                    ui.horizontal(|ui| {
                        ui.label("Stale after");
                        let days = DragValue::new(&mut self.settings.stale_days).range(1..=365);
                        let response = ui.add(days);
                        ui.label("days");
                        if response.drag_stopped() || response.lost_focus() {
                            self.save();
                            self.compare();
                        }
                    });
                });
                card(ui, |ui| {
                    ui.strong("Ignored devices");
                    if self.settings.ignored.is_empty() {
                        ui.weak("None. Select a printer or phone in Network to ignore it.");
                    }
                    for device in &self.settings.ignored {
                        ui.horizontal(|ui| {
                            ui.monospace(device);
                            if ui.button("Remove").clicked() {
                                *action = Some(Action::Ignore(device.clone(), false));
                            }
                        });
                    }
                });
                ui.weak(format!("AssetScan Console {}", env!("CARGO_PKG_VERSION")));
            });
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.receive();
        let mut action = None;
        Panel::top("navigation").show(ui, |ui| {
            ui.add_space(4.0);
            self.navigation(ui, &mut action);
            if let Some((tone, text)) = &self.message {
                notice(ui, *tone, text);
            }
            ui.add_space(4.0);
        });
        match self.tab {
            Tab::Computers => self.computers_tab(ui, &mut action),
            Tab::Software => self.software_tab(ui, &mut action),
            Tab::Network => self.network_tab(ui, &mut action),
            Tab::Settings => self.settings_tab(ui, &mut action),
        }
        if let Some(action) = action {
            self.act(action);
        }
    }
}

fn tone(status: &str) -> Option<Tone> {
    if status == Status::Covered.as_str() {
        Some(Tone::Good)
    } else if status == Status::Stale.as_str() {
        Some(Tone::Warning)
    } else if status == Status::NoAgent.as_str() {
        Some(Tone::Bad)
    } else {
        None
    }
}

fn welcome(ui: &mut Ui, action: &mut Option<Action>) {
    CentralPanel::default().show(ui, |ui| {
        ui.add_space(80.0);
        ui.vertical_centered(|ui| {
            ui.heading("Where do the inventories arrive?");
            ui.label("Choose the shared folder that AssetScan on every computer sends to.");
            ui.add_space(8.0);
            if primary_button(ui, "Choose folder…").clicked() {
                *action = Some(Action::ChooseInbox);
            }
        });
    });
}

fn details(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    Panel::right("details")
        .resizable(true)
        .default_size(340.0)
        .size_range(260.0..=620.0)
        .show(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.add_space(4.0);
                content(ui);
            });
        });
}

fn computer_details(ui: &mut Ui, computer: &Computer, filter: &mut String) {
    let file = &computer.file;
    let hardware = &file.hardware;
    ui.heading(&hardware.computer_name);
    let memory = size(&hardware.memory_bytes, 1 << 30);
    // Disks are sold in decimal units.
    let disk = size(&hardware.disk_bytes, 1_000_000_000);
    let last_report = file.collected_at.display();
    let mut values = vec![("Number", file.hardware_no.as_str())];
    values.extend(
        file.inputs
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str())),
    );
    values.extend([
        ("User", hardware.user_name.as_str()),
        ("System", &hardware.os_name),
        ("Manufacturer", &hardware.manufacturer),
        ("Model", &hardware.model),
        ("Serial", &hardware.serial),
        ("Processor", &hardware.cpu),
        ("Cores", &hardware.core_count),
        ("Memory", &memory),
        ("Disk", &disk),
        ("IP address", &hardware.ip_address),
        ("MAC address", &hardware.mac_address),
        ("Virtual", if hardware.is_virtual { "Yes" } else { "" }),
        ("Last report", &last_report),
    ]);
    properties(ui, "hardware", &values);
    ui.separator();
    ui.add(
        TextEdit::singleline(filter)
            .hint_text("Search in its software")
            .margin(egui::vec2(8.0, 6.0))
            .desired_width(f32::INFINITY),
    );
    let wanted = filter.to_lowercase();
    ui.spacing_mut().interact_size.y = 18.0;
    ui.spacing_mut().item_spacing.y = 4.0;
    for (category, title) in [
        (Category::Application, "Programs"),
        (Category::Hotfix, "Updates"),
    ] {
        let rows: Vec<_> = computer
            .software
            .iter()
            .filter(|row| row.category == category && row.name.to_lowercase().contains(&wanted))
            .collect();
        ui.add_space(6.0);
        ui.strong(format!("{title} ({})", rows.len()));
        for row in rows {
            ui.horizontal_wrapped(|ui| {
                ui.label(&row.name);
                ui.weak(&row.version);
            });
        }
    }
}

fn device_details(ui: &mut Ui, row: &Row, computers: &[Computer], action: &mut Option<Action>) {
    let device = &row.device;
    let ip = device.ip.to_string();
    ui.heading(if device.name.is_empty() {
        &ip
    } else {
        &device.name
    });
    let ports: Vec<String> = device.open_ports.iter().map(u16::to_string).collect();
    properties(
        ui,
        "device",
        &[
            ("Status", row.status.as_str()),
            ("IP address", &ip),
            ("MAC address", &device.mac),
            ("Kind", device.kind),
            ("Open ports", &ports.join(", ")),
        ],
    );
    ui.add_space(8.0);
    if let Some(index) = row.computer {
        if row.is_uncertain {
            let text = format!(
                "Only the IP address matches {}. Another device may use it now.",
                computers[index].name()
            );
            notice(ui, Tone::Warning, &text);
        }
        if ui.button("Show computer").clicked() {
            *action = Some(Action::ShowComputer(index));
        }
    } else if row.status == Status::NoAgent {
        ui.label(
            "Install AssetScan on it if it is a computer. Ignore printers, phones and routers.",
        );
    }
    let is_ignored = row.status == Status::Ignored;
    let text = if is_ignored {
        "Stop ignoring"
    } else {
        "Ignore this device"
    };
    if ui.button(text).clicked() {
        *action = Some(Action::Ignore(identity(device), !is_ignored));
    }
}

fn size(bytes: &str, unit: u64) -> String {
    match bytes.parse::<u64>() {
        Ok(bytes) => format!("{} GB", (bytes + unit / 2) / unit),
        Err(_) => bytes.to_owned(),
    }
}

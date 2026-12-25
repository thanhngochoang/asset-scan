//! The window of AssetScan: enter the management number and send the inventory.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

use assetscan_agent::platform;
use assetscan_agent::run::{Outcome, Run};
use assetscan_agent::settings::Settings;
use assetscan_core::config::Config;
use assetscan_core::model::{Hardware, Registration};
use assetscan_ui::egui::{
    self, Align, CentralPanel, Frame, Layout, RichText, ScrollArea, TextEdit, Ui,
};
use assetscan_ui::{Job, Tone, card, finished, notice, pick_folder, primary_button, properties};

const TITLE: &str = "AssetScan";
/// The old form had the same limit.
const MAX_CHARS: usize = 255;

fn main() -> ExitCode {
    let icon = include_bytes!("../../../assets/assetscan.png");
    if assetscan_ui::run(TITLE, [560.0, 760.0], icon, App::new) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// What the window knows about this computer.
struct Loaded {
    settings: Settings,
    hardware: Hardware,
    programs: usize,
    updates: usize,
    /// Values set by the administrator, which cannot be changed here.
    assigned: Registration,
    values: Registration,
    is_daily: bool,
}

struct App {
    context: egui::Context,
    loading: Option<Job<Result<Loaded, String>>>,
    sending: Option<Job<Result<Outcome, String>>>,
    installing: Option<Job<Result<(), String>>>,
    loaded: Option<Loaded>,
    message: Option<(Tone, String)>,
}

fn load() -> Result<Loaded, String> {
    let run = Run::collect(None, |_| ()).map_err(|error| error.to_string())?;
    Ok(Loaded {
        hardware: run.inventory.hardware,
        programs: run.inventory.software.len(),
        updates: run.inventory.patches.len(),
        values: run.inventory.registration,
        assigned: run.assigned,
        settings: run.settings,
        is_daily: platform::is_installed(),
    })
}

fn send(values: Registration) -> Result<Outcome, String> {
    Run::collect(None, |_| ())
        .and_then(|run| run.deliver(values, true))
        .map_err(|error| error.to_string())
}

impl App {
    fn new(context: &egui::Context) -> Self {
        Self {
            loading: Some(Job::start(context, load)),
            context: context.clone(),
            sending: None,
            installing: None,
            loaded: None,
            message: None,
        }
    }

    fn is_busy(&self) -> bool {
        self.loading.is_some() || self.sending.is_some() || self.installing.is_some()
    }

    fn fail(&mut self, error: String) {
        self.message = Some((Tone::Bad, error));
    }

    fn receive(&mut self) {
        const CRASHED: &str = "An unexpected error occurred. Please start AssetScan again.";
        if let Some(result) = finished(&mut self.loading) {
            match result.unwrap_or_else(|()| Err(CRASHED.into())) {
                Ok(mut loaded) => {
                    // Choosing a folder reloads; keep what was typed meanwhile.
                    if let Some(before) = self.loaded.take() {
                        loaded.values = before.values;
                    }
                    self.loaded = Some(loaded);
                }
                Err(error) => self.fail(error),
            }
        }
        if let Some(result) = finished(&mut self.sending) {
            match result.unwrap_or_else(|()| Err(CRASHED.into())) {
                Ok(outcome) => self.message = Some(describe(&outcome)),
                Err(error) => self.fail(error),
            }
        }
        if let Some(result) = finished(&mut self.installing) {
            match result.unwrap_or_else(|()| Err(CRASHED.into())) {
                Ok(()) => {
                    let text = "This computer now reports every day by itself.";
                    self.message = Some((Tone::Good, text.into()));
                }
                Err(error) => self.fail(error),
            }
            if let Some(loaded) = &mut self.loaded {
                loaded.is_daily = platform::is_installed();
            }
        }
    }

    fn choose_folder(&mut self) {
        let Some(folder) = pick_folder("Folder that receives the inventory") else {
            return;
        };
        let Some(loaded) = &self.loaded else {
            return;
        };
        match loaded.settings.choose_output(&folder.to_string_lossy()) {
            Ok(()) => {
                self.message = None;
                self.loading = Some(Job::start(&self.context, load));
            }
            Err(error) => self.fail(error.to_string()),
        }
    }

    fn start_sending(&mut self) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let config = &loaded.settings.config;
        if config.hardware_no.enabled
            && let Err(error) = config.complete_hardware_no(&loaded.values.hardware_no)
        {
            self.fail(error.to_string());
            return;
        }
        let values = loaded.values.clone();
        self.message = None;
        self.sending = Some(Job::start(&self.context, move || send(values)));
    }

    fn start_installing(&mut self) {
        self.message = None;
        self.installing = Some(Job::start(&self.context, || {
            Settings::load(None, false)
                .and_then(|settings| platform::request_install(&settings))
                .map_err(|error| error.to_string())
        }));
    }
}

fn describe(outcome: &Outcome) -> (Tone, String) {
    match &outcome.waiting {
        None => (Tone::Good, "Sent. Thank you!".into()),
        Some((_, reason)) => (
            Tone::Warning,
            format!(
                "The folder cannot be reached: {reason}. The data is kept on this computer and \
                 sent next time."
            ),
        ),
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.receive();
        let mut action = None;
        let frame = Frame::central_panel(ui.style()).inner_margin(20);
        CentralPanel::default().frame(frame).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.add_space(4.0);
                ui.heading("Register this computer");
                let busy = self.is_busy();
                let Some(loaded) = &mut self.loaded else {
                    if busy {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Reading this computer…");
                        });
                    }
                    if let Some((tone, text)) = &self.message {
                        notice(ui, *tone, text);
                    }
                    return;
                };
                card(ui, |ui| summary(ui, loaded));
                card(ui, |ui| ui.add_enabled_ui(!busy, |ui| form(ui, loaded)));
                card(ui, |ui| {
                    if let Some(chosen) = delivery(ui, loaded, busy) {
                        action = Some(chosen);
                    }
                });
                if let Some((tone, text)) = &self.message {
                    notice(ui, *tone, text);
                }
                ui.horizontal(|ui| {
                    let ready = !busy && loaded.settings.config.output_path.is_some();
                    ui.add_enabled_ui(ready, |ui| {
                        if primary_button(ui, "Send").clicked() {
                            action = Some(Action::Send);
                        }
                    });
                    if self.sending.is_some() {
                        ui.spinner();
                        ui.label("Sending…");
                    } else if !ready && !busy {
                        ui.weak("Choose a folder first.");
                    }
                });
            });
        });
        match action {
            Some(Action::ChooseFolder) => self.choose_folder(),
            Some(Action::Send) => self.start_sending(),
            Some(Action::Install) => self.start_installing(),
            None => {}
        }
    }
}

enum Action {
    ChooseFolder,
    Send,
    Install,
}

fn summary(ui: &mut Ui, loaded: &Loaded) {
    let hardware = &loaded.hardware;
    ui.label(RichText::new(&hardware.computer_name).strong().size(16.0));
    let found = format!("{} programs, {} updates", loaded.programs, loaded.updates);
    properties(
        ui,
        "summary",
        &[
            ("Model", &hardware.model),
            ("Serial", &hardware.serial),
            ("System", &hardware.os_name),
            ("IP address", &hardware.ip_address),
            ("Installed", &found),
        ],
    );
}

fn form(ui: &mut Ui, loaded: &mut Loaded) {
    let config: &Config = &loaded.settings.config;
    let label = |given: &Option<String>, built_in: String| given.clone().unwrap_or(built_in);
    if config.hardware_no.enabled {
        let name = label(&config.hardware_no.label, "Management number".into());
        let hint = match (
            config.hardware_no_prefix.as_str(),
            config.hardware_no_digits,
        ) {
            ("", 0) => String::new(),
            ("", digits) => format!("up to {digits} digits"),
            (prefix, 0) => format!("{prefix}…"),
            (prefix, digits) => format!("{prefix} and up to {digits} digits"),
        };
        let assigned = &loaded.assigned.hardware_no;
        field(ui, &name, &hint, &mut loaded.values.hardware_no, assigned);
    }
    for (index, input) in config.inputs.iter().enumerate() {
        if input.enabled {
            let name = label(&input.label, format!("Input {}", index + 1));
            let assigned = &loaded.assigned.inputs[index];
            field(ui, &name, "", &mut loaded.values.inputs[index], assigned);
        }
    }
}

fn field(ui: &mut Ui, name: &str, hint: &str, value: &mut String, assigned: &str) {
    ui.horizontal(|ui| {
        let label = ui
            .allocate_ui_with_layout(
                egui::vec2(170.0, 30.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(170.0);
                    ui.add(egui::Label::new(name).truncate())
                },
            )
            .inner;
        let edit = TextEdit::singleline(value)
            .hint_text(hint)
            .char_limit(MAX_CHARS)
            .margin(egui::vec2(8.0, 6.0))
            .desired_width(f32::INFINITY);
        ui.add_enabled(assigned.is_empty(), edit)
            .labelled_by(label.id)
            .on_disabled_hover_text("Assigned by your administrator");
    });
}

fn delivery(ui: &mut Ui, loaded: &Loaded, busy: bool) -> Option<Action> {
    let mut action = None;
    let folder = loaded.settings.config.output_path.as_deref();
    ui.horizontal(|ui| {
        ui.weak("Sends to");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if loaded.settings.may_choose_output()
                && ui
                    .add_enabled(!busy, egui::Button::new("Choose…"))
                    .clicked()
            {
                action = Some(Action::ChooseFolder);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(folder.unwrap_or("No folder chosen yet")).truncate());
            });
        });
    });
    ui.horizontal(|ui| {
        ui.weak("Every day");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !loaded.is_daily
                && ui
                    .add_enabled(!busy && folder.is_some(), egui::Button::new("Turn on…"))
                    .clicked()
            {
                action = Some(Action::Install);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(if loaded.is_daily {
                    "Reports by itself every day"
                } else {
                    "Only when you press Send"
                });
            });
        });
    });
    action
}

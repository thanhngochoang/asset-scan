//! Look and common parts of both windows.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

pub use eframe::egui;
use egui::{
    Button, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Grid,
    Label, Margin, Response, RichText, Stroke, TextStyle, Theme, Ui, Vec2, Visuals,
};

/// Fonts of the operating system, which also cover Vietnamese.
const FONT_FILES: [&str; 2] = [
    r"C:\Windows\Fonts\segoeui.ttf",
    "/System/Library/Fonts/SFNS.ttf",
];

/// Colors that egui has no name for.
pub struct Palette {
    pub accent: Color32,
    pub good: Color32,
    pub warning: Color32,
    pub bad: Color32,
    pub card: Color32,
    pub border: Color32,
    text: Color32,
    weak_text: Color32,
}

const LIGHT: Palette = Palette {
    accent: Color32::from_rgb(0x1F, 0x5F, 0xBF),
    good: Color32::from_rgb(0x1B, 0x7A, 0x3D),
    warning: Color32::from_rgb(0x96, 0x5A, 0x00),
    bad: Color32::from_rgb(0xB4, 0x23, 0x18),
    card: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    border: Color32::from_rgb(0xD9, 0xDD, 0xE3),
    text: Color32::from_rgb(0x1B, 0x1E, 0x23),
    weak_text: Color32::from_rgb(0x5A, 0x64, 0x72),
};
const DARK: Palette = Palette {
    accent: Color32::from_rgb(0x7A, 0xAE, 0xF5),
    good: Color32::from_rgb(0x6C, 0xCB, 0x8B),
    warning: Color32::from_rgb(0xE8, 0xB1, 0x4F),
    bad: Color32::from_rgb(0xF2, 0x8B, 0x82),
    card: Color32::from_rgb(0x26, 0x2A, 0x30),
    border: Color32::from_rgb(0x3B, 0x41, 0x49),
    text: Color32::from_rgb(0xE6, 0xE8, 0xEB),
    weak_text: Color32::from_rgb(0xA0, 0xA8, 0xB4),
};

pub fn palette(ui: &Ui) -> &'static Palette {
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

/// Shows a window until it is closed. Problems with the graphics system are
/// shown in a message box.
pub fn run<A: eframe::App + 'static>(
    title: &str,
    size: [f32; 2],
    icon: &[u8],
    create: impl FnOnce(&egui::Context) -> A + 'static,
) -> bool {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size(size)
        .with_min_inner_size([size[0].min(720.0), size[1].min(480.0)]);
    // The bundle provides a better icon on a Mac.
    if !cfg!(target_os = "macos")
        && let Ok(icon) = eframe::icon_data::from_png_bytes(icon)
    {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        title,
        options,
        Box::new(move |context| {
            set_up(&context.egui_ctx);
            Ok(Box::new(create(&context.egui_ctx)))
        }),
    );
    if let Err(error) = &result {
        show_error(title, &format!("The window cannot be opened: {error}"));
    }
    result.is_ok()
}

fn set_up(context: &egui::Context) {
    if let Some(font) = FONT_FILES.iter().find_map(|file| std::fs::read(file).ok()) {
        let mut fonts = FontDefinitions::default();
        fonts
            .font_data
            .insert("system".into(), Arc::new(FontData::from_owned(font)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "system".into());
        context.set_fonts(fonts);
    }
    for (theme, mut visuals, colors, background) in [
        (
            Theme::Light,
            Visuals::light(),
            &LIGHT,
            Color32::from_rgb(0xF5, 0xF6, 0xF8),
        ),
        (
            Theme::Dark,
            Visuals::dark(),
            &DARK,
            Color32::from_rgb(0x1B, 0x1E, 0x23),
        ),
    ] {
        visuals.panel_fill = background;
        visuals.window_fill = background;
        visuals.weak_text_color = Some(colors.weak_text);
        visuals.hyperlink_color = colors.accent;
        visuals.selection.bg_fill = colors.accent.gamma_multiply(0.25);
        visuals.selection.stroke = Stroke::new(1.0, colors.accent);
        for widget in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.corner_radius = CornerRadius::same(6);
            widget.fg_stroke.color = colors.text;
        }
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, colors.border);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, colors.border);
        visuals.widgets.inactive.weak_bg_fill = colors.card;
        context.style_mut_of(theme, |style| {
            style.visuals = visuals;
            style.spacing.item_spacing = Vec2::new(8.0, 8.0);
            style.spacing.button_padding = Vec2::new(12.0, 6.0);
            style.spacing.interact_size.y = 30.0;
            for (text_style, size) in [
                (TextStyle::Heading, 20.0),
                (TextStyle::Body, 14.0),
                (TextStyle::Button, 14.0),
                (TextStyle::Small, 12.0),
            ] {
                style
                    .text_styles
                    .insert(text_style, FontId::new(size, FontFamily::Proportional));
            }
        });
    }
}

pub fn show_error(title: &str, message: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(title)
        .set_description(message)
        .show();
}

pub fn pick_folder(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).pick_folder()
}

pub fn save_file(name: &str, extension: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_file_name(name)
        .add_filter(extension.to_uppercase(), &[extension])
        .save_file()
}

/// Names and values, one pair in each line. Empty values are left out.
pub fn properties(ui: &mut Ui, id: &str, values: &[(&str, &str)]) {
    ui.scope(|ui| {
        // Lines of text need less room than buttons.
        ui.spacing_mut().interact_size.y = 20.0;
        Grid::new(id)
            .num_columns(2)
            .spacing([16.0, 4.0])
            .show(ui, |ui| {
                for (name, value) in values.iter().filter(|(_, value)| !value.is_empty()) {
                    ui.weak(*name);
                    ui.add(Label::new(*value).wrap());
                    ui.end_row();
                }
            });
    });
}

/// The one button that a view is about.
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    let colors = palette(ui);
    let on_accent = if ui.visuals().dark_mode {
        Color32::from_rgb(0x10, 0x1B, 0x2B)
    } else {
        Color32::WHITE
    };
    ui.add(Button::new(RichText::new(text).color(on_accent)).fill(colors.accent))
}

pub fn card<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    let colors = palette(ui);
    Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui)
        })
        .inner
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Good,
    Warning,
    Bad,
}

impl Tone {
    pub fn color(self, ui: &Ui) -> Color32 {
        let colors = palette(ui);
        match self {
            Self::Good => colors.good,
            Self::Warning => colors.warning,
            Self::Bad => colors.bad,
        }
    }
}

/// A message with a colored edge.
pub fn notice(ui: &mut Ui, tone: Tone, text: &str) {
    let color = tone.color(ui);
    Frame::new()
        .fill(color.gamma_multiply(0.12))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.colored_label(color, text);
        });
}

/// Work on another thread, so that the window stays responsive.
pub struct Job<T>(Receiver<T>);

impl<T: Send + 'static> Job<T> {
    pub fn start(context: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Self {
        let (sender, receiver) = channel();
        let context = context.clone();
        thread::spawn(move || {
            let _ = sender.send(work());
            context.request_repaint();
        });
        Self(receiver)
    }
}

/// Takes the result out of a finished job. `Err` means that the work crashed.
pub fn finished<T>(job: &mut Option<Job<T>>) -> Option<Result<T, ()>> {
    let result = match job.as_ref()?.0.try_recv() {
        Ok(value) => Ok(value),
        Err(TryRecvError::Disconnected) => Err(()),
        Err(TryRecvError::Empty) => return None,
    };
    *job = None;
    Some(result)
}

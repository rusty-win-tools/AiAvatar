#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod art;
mod design;
mod gallery;
mod ollama;

use design::{
    Backdrop, Badge, Crown, Design, Editor, Eyes, MAX_SEED, Mouth, PROMPT_LIMIT, Palette,
    Shell as Head,
};
use gallery::{FILE, Gallery, MAX_DESIGNS, MAX_NAME};
use ollama::{Catalog, Client, ENDPOINT};
use pulse_ui::{self as p, Shell, eframe, egui::*};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

const STUDIO: usize = 0;
const PROMPT: usize = 1;
const GALLERY: usize = 2;

fn main() {
    pulse_ui::run("AiAvatar", |_, shell| Avatar::new(shell));
}

struct Task<T> {
    rx: Receiver<Result<T, String>>,
    since: Instant,
}

impl<T: Send + 'static> Task<T> {
    fn start(
        ctx: &Context,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        let wake = ctx.clone();
        thread::Builder::new()
            .name("avatar".into())
            .spawn(move || {
                let _ = tx.send(work());
                wake.request_repaint();
            })
            .map_err(|e| format!("Could not start worker: {e}"))?;
        ctx.request_repaint();
        Ok(Self {
            rx,
            since: Instant::now(),
        })
    }

    fn poll(&self, ctx: &Context) -> Option<Result<T, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                None
            }
            Err(TryRecvError::Disconnected) => {
                Some(Err("The worker stopped unexpectedly. Please retry.".into()))
            }
        }
    }
}

#[derive(Default)]
struct Preview {
    task: Option<(Design, Task<ColorImage>)>,
    texture: Option<(Design, TextureHandle)>,
    error: Option<(Design, String)>,
}

impl Preview {
    fn draw(&mut self, ui: &mut Ui, t: p::Palette, design: Design, size: f32) {
        if let Some((pending, task)) = &self.task
            && let Some(result) = task.poll(ui.ctx())
        {
            if *pending == design {
                match result {
                    Ok(image) => {
                        self.texture = Some((
                            design,
                            ui.ctx()
                                .load_texture("robot", image, TextureOptions::LINEAR),
                        ));
                        self.error = None;
                    }
                    Err(error) => self.error = Some((design, error)),
                }
            }
            self.task = None;
        }
        if let Some((failed, error)) = &self.error
            && *failed == design
        {
            ui.colored_label(t.warning, error);
            if ui.button("Retry preview").clicked() {
                self.error = None;
            }
            return;
        }
        let (r, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, design.description()));
        if let Some((drawn, texture)) = &self.texture
            && *drawn == design
        {
            if design.features.background == Backdrop::Clear {
                let tile = r.width() / 16.;
                ui.painter().rect_filled(r, 0, t.base);
                for i in 0..16 {
                    for j in 0..16 {
                        if (i + j) % 2 == 0 {
                            let at = r.left_top() + vec2(i as f32, j as f32) * tile;
                            ui.painter().rect_filled(
                                Rect::from_min_size(at, Vec2::splat(tile)),
                                0,
                                t.line,
                            );
                        }
                    }
                }
            }
            ui.painter().image(
                texture.id(),
                r,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
            return;
        }
        ui.painter().rect_filled(r, p::RADIUS, t.surface);
        ui.put(
            Rect::from_center_size(r.center(), Vec2::splat(32.)),
            Spinner::new(),
        );
        // One image in flight at a time; rapid edits coalesce into the latest design.
        if self.task.is_none() {
            match Task::start(ui.ctx(), move || {
                let pixmap = art::render(design, art::PREVIEW)?;
                Ok(ColorImage::from_rgba_premultiplied(
                    [art::PREVIEW as usize; 2],
                    pixmap.data(),
                ))
            }) {
                Ok(task) => self.task = Some((design, task)),
                Err(e) => self.error = Some((design, e)),
            }
        }
    }
}

enum Reply {
    Models(Catalog),
    Suggestion(Design),
}

struct Request {
    task: Task<Reply>,
    client: Client,
    scanning: bool,
}

impl Drop for Request {
    fn drop(&mut self) {
        self.client.stop();
    }
}

enum Dialog {
    Save {
        name: String,
        focus: bool,
        error: Option<String>,
    },
    Open(u16),
    Delete(u16),
    Close,
    GalleryError,
}

struct Avatar {
    shell: Shell,
    page: usize,
    editor: Editor,
    preview: Preview,
    side: u32,
    exporting: Option<Task<String>>,
    gallery: Gallery,
    gallery_error: Option<String>,
    selected: Option<u16>,
    filter: String,
    catalog: Catalog,
    checked: bool,
    model: String,
    prompt: String,
    prompt_error: Option<String>,
    request: Option<Request>,
    suggestion: Option<Design>,
    dialog: Option<Dialog>,
    closing: bool,
}

impl Avatar {
    fn new(shell: Shell) -> Self {
        let (gallery, gallery_error) = match Gallery::load(&shell.dir.join(FILE)) {
            Ok(gallery) => (gallery, None),
            Err(e) => (Gallery::default(), Some(e)),
        };
        let selected = gallery.entries.first().map(|e| e.id);
        Self {
            shell,
            page: STUDIO,
            editor: Editor::default(),
            preview: Preview::default(),
            side: 1024,
            exporting: None,
            gallery,
            gallery_error,
            selected,
            filter: String::new(),
            catalog: Catalog::default(),
            checked: false,
            model: String::new(),
            prompt: String::new(),
            prompt_error: None,
            request: None,
            suggestion: None,
            dialog: None,
            closing: false,
        }
    }

    fn poll(&mut self, ctx: &Context) {
        if let Some(request) = &self.request
            && let Some(result) = request.task.poll(ctx)
        {
            let scanning = request.scanning;
            let stopped = request.client.stopped();
            self.request = None;
            if stopped {
                self.prompt_error = Some("Stopped. Your studio design has not changed.".into());
            } else {
                match result {
                    Ok(Reply::Models(catalog)) => {
                        if catalog.find(&self.model).is_none() {
                            self.model.clear();
                        }
                        self.catalog = catalog;
                        self.checked = true;
                    }
                    Ok(Reply::Suggestion(design)) => self.suggestion = Some(design),
                    Err(error) => {
                        if scanning {
                            self.catalog = Catalog::default();
                            self.model.clear();
                            self.checked = false;
                        }
                        self.prompt_error = Some(error);
                    }
                }
            }
            if self.page != PROMPT {
                self.shell
                    .notice("Local request finished. Open From a prompt to review.");
            }
        }
        if let Some(task) = &self.exporting
            && let Some(result) = task.poll(ctx)
        {
            self.exporting = None;
            self.shell.notice(result.unwrap_or_else(|e| e));
        }
    }

    fn start_request(&mut self, ctx: &Context, scanning: bool) {
        if self.request.is_some() || self.suggestion.is_some() {
            return;
        }
        self.prompt_error = None;
        let client = Client::default();
        let local = client.clone();
        let task = if scanning {
            Task::start(ctx, move || local.list().map(Reply::Models))
        } else {
            let Some(model) = self.catalog.find(&self.model).cloned() else {
                self.prompt_error =
                    Some("Check models and select an installed model first.".into());
                return;
            };
            if self.prompt.trim().is_empty() {
                self.prompt_error = Some("Describe the colors or features you want.".into());
                return;
            }
            let prompt = self.prompt.clone();
            let seed = self.editor.current.seed;
            Task::start(ctx, move || {
                let features = local.suggest(&model, &prompt)?;
                Ok(Reply::Suggestion(Design { seed, features }))
            })
        };
        match task {
            Ok(task) => {
                self.request = Some(Request {
                    client,
                    task,
                    scanning,
                })
            }
            Err(e) => self.prompt_error = Some(e),
        }
    }

    fn activity(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        if let Some(request) = &self.request {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                let label = if request.client.stopped() {
                    "Stopping…"
                } else if request.scanning {
                    "Checking local models"
                } else {
                    "Choosing features locally"
                };
                ui.label(RichText::new(label).color(t.accent));
                ui.label(p::small(
                    t,
                    format!("{} s", request.task.since.elapsed().as_secs()),
                ));
                if ui
                    .add_enabled(!request.client.stopped(), Button::new("Stop  ·  Esc"))
                    .clicked()
                {
                    request.client.stop();
                }
            });
        }
        if self.gallery_error.is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    t.warning,
                    "Saved designs could not be loaded. The file is protected.",
                );
                if ui.button("Details").clicked() {
                    self.dialog = Some(Dialog::GalleryError);
                }
            });
        }
    }

    fn visible(&self) -> Option<Design> {
        match self.page {
            GALLERY => self
                .selected
                .and_then(|id| self.gallery.get(id))
                .map(|e| e.design),
            PROMPT => Some(self.suggestion.unwrap_or(self.editor.current)),
            _ => Some(self.editor.current),
        }
    }

    fn export(&mut self, ctx: &Context) {
        if self.exporting.is_some() {
            return;
        }
        let Some(design) = self.visible() else { return };
        let side = self.side;
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export illustrated avatar")
            .add_filter("PNG image", &["png"])
            .set_file_name(format!("Robot-{}-{side}.png", design.seed))
            .save_file()
        else {
            return;
        };
        match Task::start(ctx, move || {
            art::export(&path, design, side)?;
            Ok(format!("Saved {side} × {side} PNG to {}", path.display()))
        }) {
            Ok(task) => self.exporting = Some(task),
            Err(e) => self.shell.notice(e),
        }
    }

    fn save_dialog(&mut self) {
        let name = self
            .editor
            .entry_id
            .and_then(|id| self.gallery.get(id))
            .map(|e| e.name.clone())
            .unwrap_or_else(|| format!("Robot {}", self.editor.current.seed));
        self.dialog = Some(Dialog::Save {
            name,
            focus: true,
            error: None,
        });
    }

    fn canvas(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        let Some(design) = self.visible() else {
            p::empty(
                ui,
                t,
                "\u{e8b9}",
                "No preview",
                "Select a saved design or return to Studio.",
            );
            return;
        };
        let label = match self.page {
            GALLERY => self
                .selected
                .and_then(|id| self.gallery.get(id))
                .map(|e| e.name.clone())
                .unwrap_or_default(),
            PROMPT if self.suggestion.is_some() => "Suggested design".into(),
            _ => {
                let name = self
                    .editor
                    .entry_id
                    .and_then(|id| self.gallery.get(id))
                    .map(|e| e.name.as_str())
                    .unwrap_or("Studio preview");
                if self.editor.changed() {
                    format!("{name}  *")
                } else {
                    name.to_owned()
                }
            }
        };
        p::panel(ui, t, |ui| {
            ui.vertical_centered(|ui| {
                ui.add(Label::new(p::section(label.clone())).truncate())
                    .on_hover_text(&label);
                let side = ui
                    .available_width()
                    .min((ui.available_height() - 84.).max(116.));
                self.preview.draw(ui, t, design, side);
                let text = design.description();
                ui.add(Label::new(p::small(t, &text)).truncate())
                    .on_hover_text(text);
            });
            if self.exporting.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Rendering PNG…");
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ComboBox::from_id_salt("size")
                        .width(106.)
                        .selected_text(format!("{} px", self.side))
                        .show_ui(ui, |ui| {
                            for size in art::SIZES {
                                ui.selectable_value(
                                    &mut self.side,
                                    size,
                                    format!("{size} × {size} px"),
                                );
                            }
                        });
                    if ui
                        .button("Export PNG…")
                        .on_hover_text("Save this preview  ·  Ctrl+E")
                        .clicked()
                    {
                        self.export(ui.ctx());
                    }
                });
            }
        });
        if design.features.background == Backdrop::Clear && ui.available_height() > 24. {
            ui.label(p::small(
                t,
                "Checkerboard shows transparency and is not exported.",
            ));
        }
    }

    fn controls(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        let mut next = self.editor.current;
        p::panel(ui, t, |ui| {
            ui.horizontal_wrapped(|ui| {
                if p::primary(ui, t, "Randomize")
                    .on_hover_text("New palette, features and seed  ·  Ctrl+R")
                    .clicked()
                {
                    next = next.randomize();
                }
                if ui
                    .button("Variation")
                    .on_hover_text("Next seed, same palette and features")
                    .clicked()
                {
                    next = next.variation();
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Seed");
                ui.add(DragValue::new(&mut next.seed).range(0..=MAX_SEED).speed(1.))
                    .on_hover_text("Click to type, or drag to vary the pose and details.");
                ui.label(p::small(t, "0 – 999999"));
            });
        });
        p::panel(ui, t, |ui| {
            ui.label(p::section("Palette"));
            let sw = (ui.available_width() - ui.spacing().item_spacing.x) / 2.;
            for row in Palette::ALL.chunks(2) {
                ui.horizontal(|ui| {
                    for &color in row {
                        if swatch(ui, t, color, next.features.palette == color, sw).clicked() {
                            next.features.palette = color;
                        }
                    }
                });
            }
        });
        p::panel(ui, t, |ui| {
            ui.label(p::section("Layers"));
            let f = &mut next.features;
            choice(ui, "Shell", &mut f.shell, Head::ALL, Head::label);
            choice(ui, "Crown", &mut f.crown, Crown::ALL, Crown::label);
            choice(ui, "Eyes", &mut f.eyes, Eyes::ALL, Eyes::label);
            choice(ui, "Mouth", &mut f.mouth, Mouth::ALL, Mouth::label);
            choice(ui, "Badge", &mut f.badge, Badge::ALL, Badge::label);
            choice(
                ui,
                "Backdrop",
                &mut f.background,
                Backdrop::ALL,
                Backdrop::label,
            );
            ui.label(p::small(t, "Clear exports transparency. A variation keeps these layers and changes pose, expression details and scenery."));
        });
        if ui.button("Choose features from a prompt…").clicked() {
            self.page = PROMPT;
        }
        ui.label(p::small(
            t,
            "Optional local model. The Studio draws every pixel offline.",
        ));
        if next != self.editor.current {
            self.editor.apply(next);
            ui.ctx().request_repaint();
        }
    }

    fn prompt_controls(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        if let Some(design) = self.suggestion {
            p::panel(ui, t, |ui| {
                ui.label(p::section("Review choices"));
                ui.label("Your studio design hasn't changed. Apply these choices to edit them, or dismiss them.");
                ui.horizontal_wrapped(|ui| {
                    if p::primary(ui, t, "Use in Studio").clicked() {
                        self.editor.apply(design);
                        self.page = STUDIO;
                        self.suggestion = None;
                    }
                    if ui.button("Dismiss").clicked() {
                        self.suggestion = None;
                    }
                });
                ui.separator();
                let f = design.features;
                for (label, value) in [
                    ("Palette", f.palette.label()),
                    ("Shell", f.shell.label()),
                    ("Crown", f.crown.label()),
                    ("Eyes", f.eyes.label()),
                    ("Mouth", f.mouth.label()),
                    ("Badge", f.badge.label()),
                    ("Backdrop", f.background.label()),
                ] {
                    p::property(ui, t, label, value);
                }
                ui.label(p::small(t, "Only preset features were chosen by the local model. The preview is drawn here."));
            });
            return;
        }
        if let Some(error) = &self.prompt_error {
            ui.colored_label(t.warning, error);
        }
        ui.add_enabled_ui(self.request.is_none(), |ui| {
            p::panel(ui, t, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(p::section("Local Ollama"));
                    if ui.button("Check models").clicked() { self.start_request(ui.ctx(), true); }
                });
                if self.checked && self.catalog.models.is_empty() {
                    ui.colored_label(t.warning, "No verified local GGUF models found. Install a chat model separately and check again.");
                } else if !self.checked {
                    ui.label(p::small(t, format!("Optional. Start Ollama separately at {ENDPOINT} with a local model supporting structured output.")));
                } else {
                    let label = if self.model.is_empty() { "Choose installed model" } else { &self.model };
                    ComboBox::from_id_salt("models").width(ui.available_width()).selected_text(label).truncate().show_ui(ui, |ui| {
                        for model in &self.catalog.models {
                            ui.selectable_value(&mut self.model, model.name.clone(), format!("{} · {}", model.name,p::bytes(model.size)));
                        }
                    });
                    ui.label(p::small(t, format!("{} verified · {} hidden (cloud or unverified)", self.catalog.models.len(), self.catalog.skipped)));
                }
            });
            p::panel(ui, t, |ui| {
                ui.label(p::section("Describe a robot"));
                ScrollArea::vertical().id_salt("description").max_height(160.).show(ui, |ui| {
                    ui.add(TextEdit::multiline(&mut self.prompt).desired_width(f32::INFINITY)
                        .hint_text("Try a mint explorer with joyful eyes, a sprout and a warm glow…")
                        .char_limit(PROMPT_LIMIT).desired_rows(4).margin(8));
                });
                ui.label(p::small(t, format!("{} / {PROMPT_LIMIT}  ·  Session only", self.prompt.chars().count())));
                if self.prompt.chars().count() == PROMPT_LIMIT {
                    ui.colored_label(t.warning, "Limit reached. Check for truncated text before sending.");
                }
                if p::primary(ui, t, "Suggest design").on_hover_text("Send this text to local Ollama  ·  Ctrl+Enter").clicked() {
                    self.start_request(ui.ctx(), false);
                }
                ui.label(p::small(t, format!("Sends only your description and feature instructions to {ENDPOINT}. No images or gallery data. Use a trusted local installation with cloud disabled.")));
            });
        });
        ui.label(p::small(t, "Only an original robot can be drawn. No real people, named characters, image files or arbitrary shapes. Studio works without Ollama."));
    }

    fn open(&mut self, id: u16) {
        if let Some(entry) = self.gallery.get(id) {
            self.editor.open(id, entry.design);
            self.page = STUDIO;
        }
    }

    fn gallery_controls(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        if self.gallery.entries.is_empty() {
            p::empty(
                ui,
                t,
                "\u{e8b9}",
                "Your gallery is empty",
                "Save a design from Studio to keep its seed and editable layers on this device.",
            );
            if ui.button("Go to Studio").clicked() {
                self.page = STUDIO;
            }
            return;
        }
        p::panel(ui, t, |ui| {
            ui.label(p::section(format!(
                "{} / {MAX_DESIGNS} saved",
                self.gallery.entries.len()
            )));
            p::search(
                ui,
                &mut self.filter,
                "Find by name, palette or seed",
                ui.available_width() - 22.,
            );
            let mut filter = p::TextFilter::new(self.filter.trim());
            let entries: Vec<_> = self
                .gallery
                .entries
                .iter()
                .filter(|e| filter.matches(&e.name) || filter.matches(&e.design.description()))
                .collect();
            if !entries.iter().any(|e| Some(e.id) == self.selected)
                && self.selected != entries.first().map(|e| e.id)
            {
                self.selected = entries.first().map(|e| e.id);
                ui.ctx().request_repaint();
            }
            if let Some(id) = self.selected {
                ui.horizontal_wrapped(|ui| {
                    if p::primary(ui, t, "Open in Studio").clicked() {
                        self.dialog = Some(Dialog::Open(id));
                    }
                    if ui.button("Delete").clicked() {
                        self.dialog = Some(Dialog::Delete(id));
                    }
                });
            } else {
                ui.label("No matches.");
                if ui.button("Clear search").clicked() {
                    self.filter.clear();
                }
            }
            for entry in entries {
                if p::item(
                    ui,
                    t,
                    &entry.name,
                    &entry.design.description(),
                    self.selected == Some(entry.id),
                )
                .clicked()
                {
                    self.selected = Some(entry.id);
                    ui.ctx().request_repaint();
                }
            }
        });
        ui.label(p::small(
            t,
            format!(
                "Designs only. Prompts aren't saved. Stored in {}",
                self.shell.dir.join(FILE).display()
            ),
        ));
    }

    fn header(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        match self.page {
            STUDIO => p::header(ui, "Studio", |ui| {
                if p::primary(ui, t, "Save design…")
                    .on_hover_text("Save editable layers  ·  Ctrl+S")
                    .clicked()
                {
                    self.save_dialog();
                }
                if ui
                    .add_enabled(self.editor.can_redo(), Button::new("Redo"))
                    .on_hover_text("Ctrl+Y")
                    .clicked()
                {
                    self.editor.redo();
                }
                if ui
                    .add_enabled(self.editor.can_undo(), Button::new("Undo"))
                    .on_hover_text("Ctrl+Z")
                    .clicked()
                {
                    self.editor.undo();
                }
            }),
            page => p::header(
                ui,
                if page == PROMPT {
                    "From a prompt"
                } else {
                    "Saved designs"
                },
                |ui| {
                    if ui.button("Back to Studio").clicked() {
                        self.page = STUDIO;
                    }
                },
            ),
        }
    }

    fn save(&mut self, id: Option<u16>, name: &str) -> Result<(), String> {
        let path = self.shell.dir.join(FILE);
        let id = self.gallery.put(
            &path,
            self.gallery_error.is_some(),
            id,
            name,
            self.editor.current,
        )?;
        self.editor.mark_saved(id);
        self.gallery_error = None;
        self.selected = Some(id);
        self.filter.clear();
        self.shell.notice("Saved editable design in your gallery.");
        Ok(())
    }

    fn dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let t = self.shell.t;
        let mut accept = false;
        let mut copy = false;
        let close = match &mut dialog {
            Dialog::Save { name, focus, error } => {
                p::dialog(ctx, t, "Save editable design", |ui| {
                    ui.label("Name");
                    let field = ui.add(
                        TextEdit::singleline(name)
                            .char_limit(MAX_NAME)
                            .desired_width(f32::INFINITY)
                            .margin(8),
                    );
                    if std::mem::take(focus) {
                        field.request_focus();
                    }
                    if let Some(e) = error {
                        ui.colored_label(t.warning, &*e);
                    }
                    let update = self.editor.entry_id.is_some();
                    ui.label(p::small(t, if update { "Update replaces the saved version. Give your copy a new name to keep both." }
                    else { "Only the name, seed and seven layer choices are stored on this device." }));
                    ui.horizontal_wrapped(|ui| {
                        accept = p::primary(
                            ui,
                            t,
                            if update {
                                "Update design"
                            } else {
                                "Save design"
                            },
                        )
                        .clicked();
                        if update {
                            copy = ui.button("Save as new").clicked();
                        }
                        ui.button("Cancel").clicked()
                    })
                    .inner
                })
            }
            Dialog::Open(id) => {
                if !self.editor.changed() {
                    self.open(*id);
                    return;
                }
                p::dialog(ctx, t, "Replace unsaved edits?", |ui| {
                    ui.label("Opening this design will discard unsaved changes in Studio. Go back to save them first.");
                    ui.horizontal(|ui| {
                        if ui.button("Return to Studio").clicked() {
                            self.page = STUDIO;
                            return true;
                        }
                        accept = ui.button("Discard & open").clicked();
                        accept
                    })
                    .inner
                })
            }
            Dialog::Delete(id) => p::dialog(ctx, t, "Delete saved design?", |ui| {
                if let Some(entry) = self.gallery.get(*id) {
                    ui.label(format!("Delete “{}” from this device? This can't be undone. Exported PNGs are not affected.", entry.name));
                }
                ui.horizontal(|ui| {
                    let cancel = ui.button("Cancel").clicked();
                    accept = ui.button("Delete design").clicked();
                    accept || cancel
                })
                .inner
            }),
            Dialog::GalleryError => p::dialog(ctx, t, "Gallery unavailable", |ui| {
                ui.label(self.gallery_error.as_deref().unwrap_or_default());
                ui.label(format!("No entries were overwritten. Keep a backup and move {} aside to save a new gallery, or repair the file and reopen the app.", self.shell.dir.join(FILE).display()));
                ui.button("OK").clicked()
            }),
            Dialog::Close => p::dialog(ctx, t, "Close Avatar?", |ui| {
                if self.editor.changed() {
                    ui.colored_label(t.warning, "Your studio design has unsaved changes.");
                }
                ui.label("Prompts and unaccepted suggestions will be discarded. Any local model request will stop.");
                ui.horizontal_wrapped(|ui| {
                    if p::primary(ui, t, "Return to Studio").clicked() {
                        self.page = STUDIO;
                        return true;
                    }
                    accept = ui.button("Discard & close").clicked();
                    accept
                })
                .inner
            }),
        };
        if accept || copy {
            match &mut dialog {
                Dialog::Save { name, error, .. } => {
                    let id = if copy { None } else { self.editor.entry_id };
                    if let Err(e) = self.save(id, name) {
                        *error = Some(e);
                        self.dialog = Some(dialog);
                    }
                }
                Dialog::Open(id) => self.open(*id),
                Dialog::Delete(id) => {
                    let mut next = self.gallery.clone();
                    next.entries.retain(|e| e.id != *id);
                    match self.gallery.commit(
                        &self.shell.dir.join(FILE),
                        self.gallery_error.is_some(),
                        next,
                    ) {
                        Ok(()) => {
                            if self.editor.entry_id == Some(*id) {
                                self.editor.entry_id = None;
                            }
                            self.selected = self.gallery.entries.first().map(|e| e.id);
                            self.shell.notice("Removed saved design.");
                        }
                        Err(e) => self.shell.notice(e),
                    }
                }
                Dialog::Close => {
                    self.request = None;
                    self.closing = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                Dialog::GalleryError => {}
            }
        } else if !close {
            self.dialog = Some(dialog);
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        let ctrl = |key| ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, key));
        if ctrl(Key::E) {
            self.export(ctx);
        }
        if self.page == STUDIO {
            if ctrl(Key::S) {
                self.save_dialog();
            }
            if ctrl(Key::R) {
                self.editor.apply(self.editor.current.randomize());
            }
            if !ctx.wants_keyboard_input() {
                if ctrl(Key::Z) {
                    self.editor.undo();
                }
                if ctrl(Key::Y) {
                    self.editor.redo();
                }
            }
        }
        if self.page == PROMPT && ctrl(Key::Enter) {
            self.start_request(ctx, false);
        }
        if let Some(request) = &self.request
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            request.client.stop();
        }
    }
}

impl eframe::App for Avatar {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.poll(ctx);
        if !self.closing && ctx.input(|i| i.viewport().close_requested()) {
            if self.exporting.is_some() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.shell
                    .notice("Please wait for PNG export to finish before closing.");
            } else if self.editor.changed()
                || self.request.is_some()
                || !self.prompt.is_empty()
                || self.suggestion.is_some()
            {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.dialog = Some(Dialog::Close);
            }
        }
        if self.dialog.is_none() {
            self.shortcuts(ctx);
        }
        self.shell.nav(
            ctx,
            &mut self.page,
            &[
                ("\u{e790}", "Studio"),
                ("\u{e8bd}", "From a prompt"),
                ("\u{e8b9}", "Saved designs"),
            ],
            "Ctrl+S   Save design\nCtrl+E   Export PNG\nCtrl+R   Randomize",
        );
        let t = self.shell.t;
        p::body(t).show(ctx, |ui| {
            self.header(ui);
            self.activity(ui);
            ui.columns(2, |cols| {
                self.canvas(&mut cols[0]);
                ScrollArea::vertical()
                    .id_salt((
                        "controls",
                        self.page,
                        self.page == PROMPT && self.suggestion.is_some(),
                        self.page == PROMPT && self.prompt_error.is_some(),
                    ))
                    .auto_shrink([false, false])
                    .show(&mut cols[1], |ui| match self.page {
                        STUDIO => self.controls(ui),
                        PROMPT => self.prompt_controls(ui),
                        _ => self.gallery_controls(ui),
                    });
            });
        });
        self.dialog(ctx);
        self.shell.finish(ctx);
    }
}

fn swatch(ui: &mut Ui, t: p::Palette, color: Palette, selected: bool, width: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 54.), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            color.label(),
        )
    });
    let painter = ui.painter();
    painter.rect_filled(rect, p::RADIUS, if selected { t.hover } else { t.surface });
    let active = selected || response.hovered() || response.has_focus();
    painter.rect_stroke(
        rect,
        p::RADIUS,
        Stroke::new(
            if selected { 2_f32 } else { 1_f32 },
            if active { t.accent } else { t.line },
        ),
        StrokeKind::Inside,
    );
    let colors = art::colors(color);
    let chip = (rect.width() - 24.) / 4.;
    for (i, index) in [0, 1, 2, 5].into_iter().enumerate() {
        let value = colors[index];
        let fill = Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8);
        let at = rect.left_top() + vec2(9. + i as f32 * (chip + 2.), 9.);
        painter.rect_filled(Rect::from_min_size(at, vec2(chip, 14.)), 3, fill);
    }
    painter.text(
        pos2(rect.center().x, rect.bottom() - 16.),
        Align2::CENTER_CENTER,
        color.label(),
        p::bold(14.),
        if selected { t.accent } else { t.ink },
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    title: &str,
    current: &mut T,
    choices: &[T],
    label: fn(T) -> &'static str,
) {
    ui.horizontal(|ui| {
        ui.add_sized([77., p::CONTROL], Label::new(title).halign(Align::Min));
        ComboBox::from_id_salt(title)
            .width(ui.available_width())
            .selected_text(label(*current))
            .show_ui(ui, |ui| {
                for &value in choices {
                    ui.selectable_value(current, value, label(value));
                }
            });
    });
}

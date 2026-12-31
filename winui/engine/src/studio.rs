use crate::{
    art,
    design::{Backdrop, Design, Editor, Features, MAX_SEED, Palette},
    gallery::{Entry, Gallery},
    ollama::{Catalog, Client},
    store,
};
use anyhow::{Context, Error, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

enum Reply {
    Models(Catalog),
    Suggestion(Design),
}

struct Pending {
    client: Client,
    reply: Receiver<Result<Reply, String>>,
}

struct Removed {
    entry: Entry,
    index: usize,
    linked: bool,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.client.stop();
    }
}

pub struct Studio {
    path: PathBuf,
    gallery: Gallery,
    warning: Option<String>,
    editor: Editor,
    detached: bool,
    removed: Option<Removed>,
    catalog: Catalog,
    pending: Option<Pending>,
    suggestion: Option<Design>,
}

fn preview(design: Design) -> Result<Value> {
    let mut image = art::render(design, art::PREVIEW).map_err(Error::msg)?;
    if design.features.background == Backdrop::Clear {
        // Composite the preview only; exported PNGs keep the renderer's alpha.
        for (index, pixel) in image.pixels_mut().iter_mut().enumerate() {
            let side = art::PREVIEW as usize;
            let light = (index % side / 16 + index / side / 16).is_multiple_of(2);
            let shade = if light { 236 } else { 196 };
            let delta = ((255 - u16::from(pixel.alpha())) * shade / 255) as u8;
            *pixel = tiny_skia::PremultipliedColorU8::from_rgba(
                pixel.red() + delta,
                pixel.green() + delta,
                pixel.blue() + delta,
                255,
            )
            .unwrap();
        }
    }
    Ok(json!({
        "design":design, "description":design.description(),
        "png":STANDARD.encode(image.encode_png()?)
    }))
}

impl Studio {
    pub fn load(path: PathBuf) -> Self {
        let (gallery, warning) = match Gallery::load(&path) {
            Ok(saved) => (saved, None),
            Err(error) => (
                Gallery::default(),
                Some(format!(
                    "Gallery unavailable. The file is protected. Back it up and move it aside before saving. {error}"
                )),
            ),
        };
        Self {
            path,
            gallery,
            warning,
            editor: Editor::default(),
            detached: false,
            removed: None,
            catalog: Catalog::default(),
            pending: None,
            suggestion: None,
        }
    }

    fn state(&self) -> Result<Value> {
        let entry = self.editor.entry_id.and_then(|id| self.gallery.get(id));
        let palettes: Vec<_> = Palette::ALL.iter().copied().map(art::colors).collect();
        let entries: Vec<_> = self
            .gallery
            .entries
            .iter()
            .map(|entry| {
                json!({
                    "id":entry.id, "name":entry.name, "description":entry.design.description()
                })
            })
            .collect();
        Ok(json!({
            "view":preview(self.editor.current)?, "warning":self.warning, "entries":entries,
            "removed":self.removed.as_ref().map(|r|json!({"name":r.entry.name,"id":r.entry.id})),
            "id":self.editor.entry_id, "name":entry.map(|e| e.name.as_str()),
            "changed":self.editor.changed() || self.detached, "undo":self.editor.can_undo(),
            "redo":self.editor.can_redo(), "choices":Features::schema()["properties"],
            "palettes":palettes, "sizes":art::SIZES
        }))
    }

    fn check_gallery(&self) -> Result<()> {
        if self.warning.is_none() {
            ensure!(
                Gallery::load(&self.path).map_err(Error::msg)? == self.gallery,
                "Gallery changed in another window. Reopen to load it before writing."
            );
        }
        Ok(())
    }

    fn select(&self, request: &Value) -> Result<Design> {
        match request["source"].as_str() {
            Some("studio") => Ok(self.editor.current),
            Some("gallery") => self
                .gallery
                .get(serde_json::from_value(request["id"].clone())?)
                .map(|e| e.design)
                .context("Choose a saved design."),
            Some("suggestion") => self.suggestion.context("No suggested design to preview."),
            _ => bail!("Choose a design to preview."),
        }
    }

    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        match request["op"].as_str().unwrap_or_default() {
            "studio" => {}
            "layer" => {
                let key = request["layer"].as_str().context("Choose a layer.")?;
                let mut next = self.editor.current;
                let mut features = serde_json::to_value(next.features)?;
                features[key] = request["value"].clone();
                next.features = Features::parse(&features.to_string()).map_err(Error::msg)?;
                self.editor.apply(next);
            }
            "seed" | "trySeed" => {
                let seed: u32 = serde_json::from_value(request["seed"].clone())?;
                ensure!(seed <= MAX_SEED, "Choose a seed between 0 and {MAX_SEED}.");
                let next = Design {
                    seed,
                    ..self.editor.current
                };
                if request["op"] == "trySeed" {
                    return preview(next);
                }
                self.editor.apply(next);
            }
            "variation" => self.editor.apply(self.editor.current.variation()),
            "randomize" => self.editor.apply(self.editor.current.randomize()),
            "undo" => self.editor.undo(),
            "redo" => self.editor.redo(),
            "save" => {
                self.check_gallery()?;
                let update = if request["update"] == true {
                    Some(
                        self.editor
                            .entry_id
                            .context("Save as a new design first.")?,
                    )
                } else {
                    None
                };
                let name = request["name"].as_str().context("Enter a unique name.")?;
                let id = self
                    .gallery
                    .put(
                        &self.path,
                        self.warning.is_some(),
                        update,
                        name,
                        self.editor.current,
                    )
                    .map_err(Error::msg)?;
                self.editor.mark_saved(id);
                self.detached = false;
                self.removed = None;
                self.warning = None;
            }
            "delete" => {
                self.check_gallery()?;
                let id: u16 = serde_json::from_value(request["id"].clone())?;
                let mut next = self.gallery.clone();
                let index = next
                    .entries
                    .iter()
                    .position(|e| e.id == id)
                    .context("Choose a saved design.")?;
                let entry = next.entries.remove(index);
                self.gallery
                    .commit(&self.path, self.warning.is_some(), next)
                    .map_err(Error::msg)?;
                let linked = self.editor.entry_id == Some(id);
                self.removed = Some(Removed {
                    entry,
                    index,
                    linked,
                });
                if linked {
                    self.editor.entry_id = None;
                    self.detached = true;
                }
            }
            "restore" => {
                self.check_gallery()?;
                let removed = self
                    .removed
                    .as_ref()
                    .context("No gallery deletion to undo.")?;
                ensure!(
                    request["id"] == removed.entry.id,
                    "The last deletion changed. Check the gallery."
                );
                let mut next = self.gallery.clone();
                next.entries.insert(removed.index, removed.entry.clone());
                self.gallery
                    .commit(&self.path, self.warning.is_some(), next)
                    .map_err(Error::msg)?;
                if removed.linked && self.detached {
                    self.editor.entry_id = Some(removed.entry.id);
                    self.detached = false;
                }
                self.removed = None;
            }
            "open" => {
                ensure!(
                    !(self.editor.changed()
                        || self.detached
                        || self.editor.can_undo()
                        || self.editor.can_redo())
                        || request["discard"] == true,
                    "Review unsaved edits and undo history before opening."
                );
                let id: u16 = serde_json::from_value(request["id"].clone())?;
                let entry = self.gallery.get(id).context("Choose a saved design.")?;
                self.editor.open(id, entry.design);
                self.detached = false;
            }
            "preview" => return preview(self.select(request)?),
            "export" => {
                let design = self.select(request)?;
                if let Some(expected) = request.get("expected") {
                    ensure!(
                        design == serde_json::from_value::<Design>(expected.clone())?,
                        "The preview changed. Check the visible design and export again."
                    );
                }
                let path = Path::new(request["path"].as_str().context("Choose a PNG file.")?);
                let size = serde_json::from_value(request["size"].clone())?;
                ensure!(
                    store::local(path),
                    "Choose a local file on a Windows drive."
                );
                if path.try_exists()? {
                    let info = fs::symlink_metadata(path)?;
                    ensure!(
                        info.is_file() && info.len() == 0,
                        "Choose a new name. Existing images are not replaced."
                    );
                }
                art::export(path, design, size).map_err(Error::msg)?;
                return Ok(Value::Null);
            }
            "models" | "suggest" => return self.start(request),
            "poll" => return self.poll(),
            "stop" => {
                if let Some(pending) = &self.pending {
                    pending.client.stop();
                }
                return Ok(Value::Null);
            }
            "accept" => self
                .editor
                .apply(self.suggestion.take().context("No suggestion to apply.")?),
            "dismiss" => {
                self.suggestion = None;
                return Ok(Value::Null);
            }
            _ => bail!("Unknown studio action."),
        }
        self.state()
    }

    fn start(&mut self, request: &Value) -> Result<Value> {
        ensure!(
            self.pending.is_none() && self.suggestion.is_none(),
            "Finish the previous request first."
        );
        let selected = if request["op"] == "models" {
            self.catalog = Catalog::default();
            None
        } else {
            let name = request["model"].as_str().unwrap_or_default();
            let model = self
                .catalog
                .find(name)
                .cloned()
                .context("Select a verified model first.")?;
            let prompt = request["prompt"].as_str().context("Enter a description.")?;
            Some((model, prompt.to_owned(), self.editor.current.seed))
        };
        let client = Client::default();
        let worker = client.clone();
        let (sender, reply) = mpsc::channel();
        thread::Builder::new()
            .name("local-suggestion".into())
            .spawn(move || {
                let result = match selected {
                    None => worker.list().map(Reply::Models),
                    Some((model, prompt, seed)) => worker
                        .suggest(&model, &prompt)
                        .map(|features| Reply::Suggestion(Design { seed, features })),
                };
                let _ = sender.send(result);
            })?;
        self.pending = Some(Pending { client, reply });
        Ok(Value::Null)
    }

    fn poll(&mut self) -> Result<Value> {
        let pending = self.pending.as_ref().context("No pending local request.")?;
        let response = match pending.reply.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return Ok(json!({"pending":true})),
            Err(TryRecvError::Disconnected) => Err("The local worker stopped unexpectedly.".into()),
        };
        let stopped = pending.client.stopped();
        self.pending = None;
        ensure!(!stopped, "Stopped. Your studio design has not changed.");
        match response.map_err(Error::msg)? {
            Reply::Models(catalog) => {
                self.catalog = catalog;
                let models: Vec<_> = self
                    .catalog
                    .models
                    .iter()
                    .map(|m| json!({"name":m.name,"size":m.size}))
                    .collect();
                Ok(json!({"pending":false, "models":models, "skipped":self.catalog.skipped}))
            }
            Reply::Suggestion(design) => {
                let view = preview(design)?;
                self.suggestion = Some(design);
                Ok(json!({"pending":false, "view":view}))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studio(name: &str) -> Studio {
        Studio::load(PathBuf::from("src").join(format!(".{name}-{}.json", std::process::id())))
    }

    #[test]
    fn separate_gallery_preview_and_explicit_discard_protect_edits() {
        let mut app = studio("open");
        let saved = app.handle(&json!({"op":"save","name":"Fern"})).unwrap();
        let id = saved["id"].clone();
        app.handle(&json!({"op":"variation"})).unwrap();
        let selected = app
            .handle(&json!({"op":"preview","source":"gallery","id":id}))
            .unwrap();
        assert_eq!(selected, saved["view"]);
        assert!(app.handle(&json!({"op":"open","id":id})).is_err());
        assert!(app.editor.changed());
        app.handle(&json!({"op":"open","id":id,"discard":true}))
            .unwrap();
        assert!(!app.editor.changed());
        app.handle(&json!({"op":"delete","id":id})).unwrap();
        assert!(app.editor.entry_id.is_none());
        assert!(app.gallery.entries.is_empty());
        fs::remove_file(&app.path).unwrap();
    }

    #[test]
    fn undo_delete_restores_the_gallery_link_without_losing_later_studio_edits() {
        let mut app = studio("restore");
        let saved = app.handle(&json!({"op":"save","name":"Orchid"})).unwrap();
        let id = saved["id"].as_u64().unwrap();
        let removed = app.handle(&json!({"op":"delete","id":id})).unwrap();
        assert_eq!(removed["removed"]["name"], "Orchid");
        app.handle(&json!({"op":"variation"})).unwrap();
        let draft = app.editor.current;
        assert!(app.handle(&json!({"op":"restore","id":id+1})).is_err());
        let restored = app.handle(&json!({"op":"restore","id":id})).unwrap();
        assert_eq!(restored["view"]["design"], json!(draft));
        assert_eq!(restored["name"], "Orchid");
        assert_eq!(restored["changed"], true);
        assert!(app.handle(&json!({"op":"restore","id":id})).is_err());
        let reverted = app.handle(&json!({"op":"undo"})).unwrap();
        assert_eq!(reverted["changed"], false);
        assert!(app.handle(&json!({"op":"open","id":id})).is_err());
        assert_eq!(Gallery::load(&app.path).unwrap().entries.len(), 1);
        fs::remove_file(app.path).unwrap();
    }

    #[test]
    fn rejected_features_leave_history_alone_and_a_suggestion_requires_acceptance() {
        let mut app = studio("choices");
        for request in [
            json!({"op":"layer","layer":"palette","value":"not-a-palette"}),
            json!({"op":"layer","layer":"url","value":"anything"}),
            json!({"op":"seed","seed":1_000_000}),
            json!({"op":"suggest","model":"not-checked","prompt":"A robot"}),
        ] {
            assert!(app.handle(&request).is_err());
        }
        let (sender, reply) = mpsc::channel();
        app.pending = Some(Pending {
            client: Client::default(),
            reply,
        });
        let suggested = Design::default().variation();
        sender.send(Ok(Reply::Suggestion(suggested))).unwrap();
        assert_eq!(app.poll().unwrap()["view"]["design"], json!(suggested));
        assert!(!app.editor.can_undo());
        app.handle(&json!({"op":"accept"})).unwrap();
        assert_eq!(app.editor.current, suggested);
        app.handle(&json!({"op":"undo"})).unwrap();
        assert_eq!(app.editor.current, Design::default());
    }

    #[test]
    fn exploring_seeds_does_not_change_history_and_stale_previews_cannot_export() {
        let mut app = studio("explore");
        let original = app.editor.current;
        for seed in [0, MAX_SEED, 642] {
            let picture = app.handle(&json!({"op":"trySeed","seed":seed})).unwrap();
            assert_eq!(picture["design"]["seed"], seed);
            assert_eq!(app.editor.current, original);
            assert!(!app.editor.can_undo());
        }
        app.handle(&json!({"op":"seed","seed":642})).unwrap();
        let path = std::path::absolute(app.path.with_extension("png")).unwrap();
        assert!(
            app.handle(&json!({
                "op":"export","source":"studio","expected":original,"path":path,"size":128
            }))
            .is_err()
        );
        assert!(!path.exists());
        app.handle(&json!({"op":"undo"})).unwrap();
        assert_eq!(app.editor.current, original);
        assert!(app.editor.can_redo());
    }

    #[test]
    fn checkerboard_is_only_on_screen_and_export_never_replaces_an_image() {
        let mut app = studio("png");
        let edited = app
            .handle(&json!({"op":"layer","layer":"background","value":"clear"}))
            .unwrap();
        let bytes = STANDARD
            .decode(edited["view"]["png"].as_str().unwrap())
            .unwrap();
        let preview = tiny_skia::Pixmap::decode_png(&bytes).unwrap();
        assert_eq!(preview.pixel(0, 0).unwrap().alpha(), 255);
        let path = std::path::absolute(app.path.with_extension("png")).unwrap();
        let export = json!({"op":"export","source":"studio","size":128,"path":path});
        app.handle(&export).unwrap();
        let bytes = fs::read(&path).unwrap();
        let image = tiny_skia::Pixmap::decode_png(&bytes).unwrap();
        assert_eq!(image.pixel(0, 0).unwrap().alpha(), 0);
        assert!(app.handle(&export).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::remove_file(path).unwrap();
    }
}

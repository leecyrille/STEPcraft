//! Note skins by name: the procedural flat / classic skins, and textured
//! StepMania skins (the bundled Cyber, or any from a `NoteSkins` folder)
//! baked on worker threads and installed into the renderer when ready.
//!
//! Screens ask [`Skins::resolve`] for the render skin of a name; until a
//! textured skin is baked (about a second) the flat skin stands in, and a
//! skin that fails to load falls back to Cyber (the error is logged and
//! shown in Settings > Theme).

use std::collections::HashMap;
use std::path::PathBuf;
use std::thread::JoinHandle;

use stepcraft_config::assets;
use stepcraft_config::ConfigStore;
use stepcraft_render::skin::{self, SkinImages};
use stepcraft_render::{NoteSkin, Renderer, SkinId};

enum Entry {
    Baking(JoinHandle<Result<SkinImages, String>>),
    Ready(SkinId, Vec<String>),
    Failed(String),
}

/// What a skin name is doing.
#[derive(Debug, Clone, PartialEq)]
pub enum SkinStatus {
    /// Flat / classic: always ready.
    Builtin,
    /// Being baked.
    Loading,
    /// Ready; any warnings (parts taken from the fallback skin).
    Ready(Vec<String>),
    /// Couldn't be loaded: Cyber is drawn instead.
    Failed(String),
    /// Not asked for yet.
    Unknown,
}

/// Loaded textured skins, by lower-case name.
#[derive(Default)]
pub struct Skins {
    entries: HashMap<String, Entry>,
    /// Baked size of a note, for the screen's resolution (see
    /// [`skin::tile_for`]).
    tile: u32,
    /// Asked for by a screen (Settings preview) besides the players' skins.
    pub preview: Option<String>,
}

fn procedural(name: &str) -> Option<NoteSkin> {
    match name.trim().to_ascii_lowercase().as_str() {
        "flat" => Some(NoteSkin::Flat),
        "classic" => Some(NoteSkin::Classic),
        _ => None,
    }
}

impl Skins {
    /// The render skin for a name: procedural, the installed textured skin,
    /// Cyber when it failed, flat while baking.
    pub fn resolve(&self, name: &str) -> NoteSkin {
        if let Some(p) = procedural(name) {
            return p;
        }
        match self.entries.get(&name.to_ascii_lowercase()) {
            Some(Entry::Ready(id, _)) => NoteSkin::Textured(*id),
            Some(Entry::Failed(_)) if !name.eq_ignore_ascii_case(assets::DEFAULT_SKIN) => {
                self.resolve(assets::DEFAULT_SKIN)
            }
            _ => NoteSkin::Flat,
        }
    }

    /// Status for menus.
    pub fn status(&self, name: &str) -> SkinStatus {
        if procedural(name).is_some() {
            return SkinStatus::Builtin;
        }
        match self.entries.get(&name.to_ascii_lowercase()) {
            Some(Entry::Baking(_)) => SkinStatus::Loading,
            Some(Entry::Ready(_, w)) => SkinStatus::Ready(w.clone()),
            Some(Entry::Failed(e)) => SkinStatus::Failed(e.clone()),
            None => SkinStatus::Unknown,
        }
    }

    /// Start baking a textured skin if it isn't loaded or loading.
    pub fn want(&mut self, store: &ConfigStore, name: &str) {
        if procedural(name).is_some() {
            return;
        }
        let key = name.to_ascii_lowercase();
        if self.entries.contains_key(&key) {
            return;
        }
        let dir = store.dir().to_path_buf();
        let extra = store.machine().library.noteskin_dirs;
        let name = name.to_string();
        let tile = self.tile.max(skin::TILE);
        log::info!("note skin {name}: loading ({tile} px notes)");
        let handle = std::thread::spawn(move || {
            let info = assets::find_skin(&dir, &extra, &name)
                .ok_or_else(|| format!("no note skin named {name:?}"))?;
            let path = info.path.ok_or("not a textured skin")?;
            let bundled = assets::bundled_skins_root();
            let mut roots: Vec<PathBuf> = assets::skin_roots(&dir, &extra);
            roots.extend(bundled.clone());
            let last = bundled.map(|b| b.join(assets::DEFAULT_SKIN));
            let load = |tile| SkinImages::load(&path, &roots, last.as_deref(), tile);
            // A skin whose parts are too big at the finer size still loads.
            load(tile).or_else(|e| {
                if tile > skin::TILE {
                    load(skin::TILE)
                } else {
                    Err(e)
                }
            })
        });
        self.entries.insert(key, Entry::Baking(handle));
    }

    /// Every frame: keep the skins the players (and the preview) use
    /// loading, install finished bakes, free skins nobody uses.
    /// `session` = skins picked in the traditional player options.
    pub fn update(
        &mut self,
        store: &ConfigStore,
        session: &[Option<String>],
        renderer: &mut Renderer,
    ) {
        // A bigger screen (the window went full screen): bake sharper notes.
        let tile = skin::tile_for(renderer.screen_scale());
        if tile > self.tile {
            self.tile = tile;
            for (_, e) in self.entries.drain() {
                if let Entry::Ready(id, _) = e {
                    renderer.free_skin(id);
                }
            }
        }
        let g = &store.settings().gameplay;
        let mut wanted: Vec<String> = (1..=4).map(|p| g.noteskin_for(p).to_string()).collect();
        wanted.extend(session.iter().flatten().cloned());
        wanted.push(assets::DEFAULT_SKIN.into());
        wanted.extend(self.preview.clone());
        for w in &wanted {
            self.want(store, w);
        }
        let done: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, e)| matches!(e, Entry::Baking(h) if h.is_finished()))
            .map(|(k, _)| k.clone())
            .collect();
        for k in done {
            let Some(Entry::Baking(h)) = self.entries.remove(&k) else {
                continue;
            };
            let entry = match h.join() {
                Ok(Ok(imgs)) => {
                    let warnings = imgs.table.warnings.clone();
                    log::info!(
                        "note skin {}: loaded ({} warnings)",
                        imgs.table.name,
                        warnings.len()
                    );
                    Entry::Ready(renderer.install_skin(imgs), warnings)
                }
                Ok(Err(e)) => {
                    log::warn!("note skin {k}: {e}; drawing cyber instead");
                    Entry::Failed(e)
                }
                Err(_) => Entry::Failed("the loader crashed".into()),
            };
            self.entries.insert(k, entry);
        }
        // Free textured skins nobody uses once more than a few are loaded.
        let ready = self
            .entries
            .values()
            .filter(|e| matches!(e, Entry::Ready(..)))
            .count();
        if ready > 4 {
            let unused: Vec<String> = self
                .entries
                .keys()
                .filter(|k| !wanted.iter().any(|w| w.eq_ignore_ascii_case(k)))
                .cloned()
                .collect();
            for k in unused {
                if let Some(Entry::Ready(id, _)) = self.entries.get(&k) {
                    renderer.free_skin(*id);
                    self.entries.remove(&k);
                }
            }
        }
    }

    /// Forget a skin so it is loaded again (its files changed).
    pub fn reload(&mut self, renderer: &mut Renderer, name: &str) {
        if let Some(Entry::Ready(id, _)) = self.entries.remove(&name.to_ascii_lowercase()) {
            renderer.free_skin(id);
        }
    }
}

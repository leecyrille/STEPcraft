//! MilkDrop preset discovery and rotation for projectM.
//!
//! Presets are user-installed (their licences vary, so none ship with
//! StepStream): `*.milk` files anywhere under `<config>/Visualizer` or a
//! `Visualizer` folder next to the executable. "Curated" mode uses the
//! names listed in a `curated.txt` at the root of either folder; without
//! one it picks the lighter half (smallest files: fewer custom shapes,
//! waves and shader code, so cheaper to render).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use stepcraft_config::VisualizerPresets;

/// The preset folders' name.
pub const DIR_NAME: &str = "Visualizer";
/// List of curated preset names, at the root of a preset folder.
pub const CURATED_FILE: &str = "curated.txt";
/// Deepest folder level searched below a preset folder.
const MAX_DEPTH: usize = 6;

/// Where presets are looked for: `<config>/Visualizer`, then
/// `<exe dir>/Visualizer`.
pub fn preset_dirs(config_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![config_dir.join(DIR_NAME)];
    if let Some(exe_dir) = crate::visualizer::exe_dir() {
        let d = exe_dir.join(DIR_NAME);
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    dirs
}

/// One preset file found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    pub path: PathBuf,
    /// Path below its preset folder, `/`-separated (what curated.txt lists).
    pub rel: String,
    pub size: u64,
}

fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<Preset>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let path = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth < MAX_DEPTH {
                walk(root, &path, depth + 1, out);
            }
        } else if path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("milk"))
        {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let size = e.metadata().map_or(0, |m| m.len());
            out.push(Preset { path, rel, size });
        }
    }
}

/// Curated names: one preset per line (file name or path below the preset
/// folder, case-insensitive); a line ending in `/` takes a whole folder;
/// lines starting with `#` are comments.
fn curated_names(dirs: &[PathBuf]) -> Option<Vec<String>> {
    let mut names = Vec::new();
    let mut found = false;
    for d in dirs {
        if let Ok(text) = std::fs::read_to_string(d.join(CURATED_FILE)) {
            found = true;
            for line in text.lines() {
                let line = line.trim();
                if !line.is_empty() && !line.starts_with('#') {
                    names.push(line.replace('\\', "/").to_lowercase());
                }
            }
        }
    }
    found.then_some(names)
}

fn matches_curated(p: &Preset, names: &[String]) -> bool {
    let rel = p.rel.to_lowercase();
    let file = rel.rsplit('/').next().unwrap_or(&rel);
    names.iter().any(|n| {
        if let Some(folder) = n.strip_suffix('/') {
            rel.starts_with(&format!("{folder}/"))
        } else {
            let full = if n.ends_with(".milk") {
                n.clone()
            } else {
                format!("{n}.milk")
            };
            rel == full || file == full
        }
    })
}

/// Every preset installed, sorted by path below their folder.
pub fn installed(dirs: &[PathBuf]) -> Vec<Preset> {
    let mut all = Vec::new();
    for d in dirs {
        walk(d, d, 0, &mut all);
    }
    all.sort_by_key(|p| p.rel.to_lowercase());
    all.dedup_by(|a, b| a.path == b.path);
    all
}

/// Finds the presets to rotate through, sorted by path below their folder.
pub fn scan(dirs: &[PathBuf], mode: VisualizerPresets) -> Vec<Preset> {
    choose(installed(dirs), dirs, mode)
}

/// Those of `all` that `mode` rotates through.
pub fn choose(all: Vec<Preset>, dirs: &[PathBuf], mode: VisualizerPresets) -> Vec<Preset> {
    if mode == VisualizerPresets::All || all.len() <= 1 {
        return all;
    }
    if let Some(names) = curated_names(dirs) {
        let picked: Vec<Preset> = all
            .iter()
            .filter(|p| matches_curated(p, &names))
            .cloned()
            .collect();
        if !picked.is_empty() {
            return picked;
        }
        log::warn!("visualizer: {CURATED_FILE} names no installed preset; using the lighter half");
    }
    // The lighter half: smallest files (ties by name).
    let mut by_size: Vec<usize> = (0..all.len()).collect();
    by_size.sort_by_key(|&i| all[i].size);
    let keep: HashSet<usize> = by_size[..all.len().div_ceil(2)].iter().copied().collect();
    all.into_iter()
        .enumerate()
        .filter(|(i, _)| keep.contains(i))
        .map(|(_, p)| p)
        .collect()
}

/// The presets that come with the game, drawn for it: only songs that ask for
/// one show them.
pub fn shipped() -> Vec<Preset> {
    let dirs: Vec<PathBuf> = crate::assets::asset_dirs()
        .into_iter()
        .map(|d| d.join("visualizer").join("presets"))
        .collect();
    installed(&dirs)
}

/// The preset a song asks for by name (as a line in curated.txt), the
/// player's own first.
pub fn named<'a>(name: &str, own: &'a [Preset], shipped: &'a [Preset]) -> Option<&'a Preset> {
    let name = [name.trim().replace('\\', "/").to_lowercase()];
    own.iter()
        .chain(shipped)
        .find(|p| matches_curated(p, &name))
}

/// How much is going on in a picked preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Energy {
    /// While something is explained or shown.
    Calm,
    Steady,
    /// Songs and last tests.
    Big,
}

/// Presets picked by hand for a screen that says itself when the next one
/// comes ([`super::Visualizer::next_of`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Picks {
    /// As a line in curated.txt names them.
    pub names: Vec<(String, Energy)>,
    /// Else in the order listed.
    pub shuffle: bool,
}

/// The lessons' picks: `lessons.txt` in a preset folder (the player's own),
/// else the one shipped with the game.
pub const LESSONS_FILE: &str = "lessons.txt";

impl Picks {
    /// `[calm]`, `[steady]` and `[big]` head the lists; `#` starts a comment.
    pub fn parse(text: &str) -> Vec<(String, Energy)> {
        let mut energy = Energy::Steady;
        let mut out = Vec::new();
        for line in text.lines().map(str::trim) {
            match line.to_lowercase().as_str() {
                "[calm]" => energy = Energy::Calm,
                "[steady]" => energy = Energy::Steady,
                "[big]" => energy = Energy::Big,
                l if l.is_empty() || l.starts_with('#') => {}
                l => out.push((l.replace('\\', "/"), energy)),
            }
        }
        out
    }

    pub fn lessons(preset_dirs: &[PathBuf]) -> Vec<(String, Energy)> {
        let own = preset_dirs.iter().map(|d| d.join(LESSONS_FILE));
        let shipped = crate::assets::asset_dirs()
            .into_iter()
            .map(|d| d.join("visualizer").join(LESSONS_FILE));
        own.chain(shipped)
            .find_map(|p| std::fs::read_to_string(p).ok())
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    /// The installed ones, in the order listed.
    fn of(&self, all: &[Preset]) -> Vec<(Preset, Energy)> {
        let mut out: Vec<(Preset, Energy)> = Vec::new();
        for (name, energy) in &self.names {
            let name = std::slice::from_ref(name);
            for p in all.iter().filter(|p| matches_curated(p, name)) {
                if !out.iter().any(|(o, _)| o.path == p.path) {
                    out.push((p.clone(), *energy));
                }
            }
        }
        out
    }
}

/// The presets to show: the installed picks with their energy, or without
/// any of those the usual rotation (no energies).
pub fn line_up(
    all: &[Preset],
    dirs: &[PathBuf],
    mode: VisualizerPresets,
    picks: Option<&Picks>,
) -> (Vec<Preset>, Vec<Energy>) {
    let picked = picks.map(|p| p.of(all)).unwrap_or_default();
    if picked.is_empty() {
        return (choose(all.to_vec(), dirs, mode), Vec::new());
    }
    picked.into_iter().unzip()
}

/// Image files projectM loads as textures.
const IMAGE_EXTENSIONS: [&str; 7] = ["jpg", "jpeg", "dds", "png", "tga", "bmp", "dib"];

/// Texture folders for presets that use images: only the folders that hold
/// images. projectM goes through every file below these folders again for each
/// preset that uses an image, which took 0.6 s a time when they included the
/// 9,795 presets of Cream of the Crop.
pub fn texture_dirs(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for d in dirs {
        image_folders(d, 0, &mut out);
    }
    out
}

/// Adds the topmost folders at or below `dir` that hold images (projectM
/// searches their subfolders itself).
fn image_folders(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subfolders = Vec::new();
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let path = e.path();
        // A linked folder counts as a folder.
        if ft.is_dir() || (ft.is_symlink() && path.is_dir()) {
            subfolders.push(path);
        } else if path.extension().is_some_and(|x| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|known| x.eq_ignore_ascii_case(known))
        }) {
            out.push(dir.to_path_buf());
            return;
        }
    }
    if depth < MAX_DEPTH {
        subfolders.sort();
        for s in subfolders {
            image_folders(&s, depth + 1, out);
        }
    }
}

/// Which preset comes next: shuffled (no repeats until all have shown) or
/// in order, skipping presets that failed to load.
#[derive(Debug, Clone)]
pub struct Rotation {
    len: usize,
    shuffle: bool,
    order: Vec<usize>,
    pos: usize,
    last: Option<usize>,
    bad: HashSet<usize>,
    rng: u64,
}

impl Rotation {
    pub fn new(len: usize, shuffle: bool, seed: u64) -> Self {
        let mut r = Rotation {
            len,
            shuffle,
            order: Vec::new(),
            pos: 0,
            last: None,
            bad: HashSet::new(),
            rng: seed | 1,
        };
        r.refill();
        r
    }

    fn rand(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn refill(&mut self) {
        self.order = (0..self.len).collect();
        if self.shuffle {
            for i in (1..self.order.len()).rev() {
                let j = (self.rand() % (i as u64 + 1)) as usize;
                self.order.swap(i, j);
            }
            // Don't show the same preset twice in a row across rounds.
            if self.order.len() > 1 && self.order.first() == self.last.as_ref() {
                let n = self.order.len();
                self.order.swap(0, n - 1);
            }
        }
        self.pos = 0;
    }

    /// The next preset to show, or None when every preset is bad.
    pub fn next_preset(&mut self) -> Option<usize> {
        if self.bad.len() >= self.len {
            return None;
        }
        loop {
            if self.pos >= self.order.len() {
                self.refill();
            }
            let i = self.order[self.pos];
            self.pos += 1;
            if !self.bad.contains(&i) {
                self.last = Some(i);
                return Some(i);
            }
        }
    }

    /// The next preset `fits` takes, before any other of this round; just the
    /// next one if no usable preset fits.
    pub fn next_where(&mut self, fits: impl Fn(usize) -> bool) -> Option<usize> {
        let good = |r: &Self, i: usize| fits(i) && !r.bad.contains(&i);
        if !(0..self.len).any(|i| good(self, i)) {
            return self.next_preset();
        }
        let find = |r: &Self| {
            let mut at = (r.pos..r.order.len()).filter(|&k| good(r, r.order[k]));
            let first = at.next()?;
            // Not the one showing, if there is another.
            if Some(r.order[first]) == r.last {
                return at.next().or(Some(first));
            }
            Some(first)
        };
        let at = match find(self) {
            Some(k) => k,
            None => {
                // The rest of this round stays for later.
                let rest = self.order.split_off(self.pos);
                self.refill();
                self.order.retain(|i| !rest.contains(i));
                self.order.splice(0..0, rest);
                find(self)?
            }
        };
        let i = self.order.remove(at);
        self.order.insert(self.pos, i);
        self.pos += 1;
        self.last = Some(i);
        Some(i)
    }

    /// Never pick preset `i` again (it failed to load).
    pub fn mark_bad(&mut self, i: usize) {
        if i < self.len {
            self.bad.insert(i);
        }
    }

    /// Presets still usable.
    pub fn usable(&self) -> usize {
        self.len - self.bad.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, bytes: usize) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![b'x'; bytes]).unwrap();
    }

    #[test]
    fn scans_milk_files_recursively_and_curates() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("cfg").join(DIR_NAME);
        let b = tmp.path().join("exe").join(DIR_NAME);
        write(&a.join("Dancer/big.milk"), 9000);
        write(&a.join("Dancer/small.MILK"), 100);
        write(&a.join("Geo/mid.milk"), 500);
        write(&a.join("Geo/notes.txt"), 10);
        write(&b.join("tiny.milk"), 50);
        let dirs = vec![a.clone(), b.clone(), tmp.path().join("missing")];

        let all = scan(&dirs, VisualizerPresets::All);
        let rels: Vec<_> = all.iter().map(|p| p.rel.as_str()).collect();
        assert_eq!(
            rels,
            vec![
                "Dancer/big.milk",
                "Dancer/small.MILK",
                "Geo/mid.milk",
                "tiny.milk"
            ]
        );

        // No curated.txt: the lighter half.
        let light = scan(&dirs, VisualizerPresets::Curated);
        let rels: Vec<_> = light.iter().map(|p| p.rel.as_str()).collect();
        assert_eq!(rels, vec!["Dancer/small.MILK", "tiny.milk"]);

        // curated.txt: file names, paths, folders, comments.
        std::fs::write(
            a.join(CURATED_FILE),
            "# my favourites\nbig\nGeo/\n\n  TINY.milk  \n",
        )
        .unwrap();
        let cur = scan(&dirs, VisualizerPresets::Curated);
        let rels: Vec<_> = cur.iter().map(|p| p.rel.as_str()).collect();
        assert_eq!(rels, vec!["Dancer/big.milk", "Geo/mid.milk", "tiny.milk"]);

        // A curated list naming nothing installed falls back to the lighter half.
        std::fs::write(a.join(CURATED_FILE), "gone.milk\n").unwrap();
        assert_eq!(scan(&dirs, VisualizerPresets::Curated).len(), 2);
    }

    #[test]
    fn texture_folders_are_only_those_with_images() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join(DIR_NAME);
        for f in [
            "pack/Dancer/one.milk",
            "pack/Geo/two.milk",
            "pack/images/deep/a.PNG",
            "textures/b.jpg",
            "textures/more/c.jpg",
        ] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        let missing = tmp.path().join("missing");
        assert_eq!(
            texture_dirs(&[root.clone(), missing]),
            vec![root.join("pack/images/deep"), root.join("textures")]
        );
    }

    #[test]
    fn rotation_in_order_and_shuffled() {
        let mut r = Rotation::new(3, false, 1);
        let got: Vec<_> = (0..7).map(|_| r.next_preset().unwrap()).collect();
        assert_eq!(got, vec![0, 1, 2, 0, 1, 2, 0]);

        let mut r = Rotation::new(5, true, 42);
        let mut prev = None;
        for _ in 0..4 {
            let mut round: Vec<_> = (0..5).map(|_| r.next_preset().unwrap()).collect();
            assert_ne!(Some(round[0]), prev, "no repeat across rounds");
            prev = round.last().copied();
            round.sort();
            assert_eq!(round, vec![0, 1, 2, 3, 4], "each preset once per round");
        }
    }

    #[test]
    fn lessons_list_and_line_up() {
        let names = Picks::parse("# mine\nFirst\n[calm]\nA\\Two.milk\n\n[BIG]\nthree\n");
        assert_eq!(
            names,
            vec![
                ("first".to_string(), Energy::Steady),
                ("a/two.milk".to_string(), Energy::Calm),
                ("three".to_string(), Energy::Big),
            ]
        );
        let preset = |rel: &str| Preset {
            path: PathBuf::from(rel),
            rel: rel.into(),
            size: 1,
        };
        let all = [
            preset("A/Two.milk"),
            preset("B/other.milk"),
            preset("Three.milk"),
        ];
        let picks = Picks {
            names,
            shuffle: false,
        };
        let (list, energy) = line_up(&all, &[], VisualizerPresets::All, Some(&picks));
        assert_eq!(list, vec![all[0].clone(), all[2].clone()]);
        assert_eq!(energy, vec![Energy::Calm, Energy::Big]);
        // None installed, or none asked for: the usual ones.
        for (all, picks) in [(&all[1..2], Some(&picks)), (&all[..], None)] {
            let (list, energy) = line_up(all, &[], VisualizerPresets::All, picks);
            assert_eq!((list.len(), energy.len()), (all.len(), 0));
        }
    }

    #[test]
    fn a_song_finds_its_preset_by_name() {
        let preset = |rel: &str| Preset {
            path: PathBuf::from(rel),
            rel: rel.into(),
            size: 1,
        };
        let own = [preset("Mine/Rain.milk"), preset("Mine/Train.milk")];
        let ours = [preset("Train tunnel.milk"), preset("Train.milk")];
        let find = |name: &str, own: &[Preset]| named(name, own, &ours).map(|p| p.rel.clone());
        assert_eq!(find("train", &own).as_deref(), Some("Mine/Train.milk"));
        assert_eq!(find("Train", &[]).as_deref(), Some("Train.milk"));
        assert_eq!(
            find("Train tunnel.milk", &own).as_deref(),
            Some("Train tunnel.milk")
        );
        assert_eq!(find("Mine\\Rain", &own).as_deref(), Some("Mine/Rain.milk"));
        assert_eq!(find("gone", &own), None);
        // The ones Useful Engine asks for come with the game.
        let shipped = shipped();
        for name in ["Train", "Train tunnel"] {
            assert!(named(name, &[], &shipped).is_some(), "{name}");
        }
    }

    #[test]
    fn rotation_by_kind_uses_all_of_a_kind_before_repeating() {
        for shuffle in [false, true] {
            let mut r = Rotation::new(9, shuffle, 5);
            let odd = |i: usize| i % 2 == 1;
            let mut got: Vec<_> = (0..4).map(|_| r.next_where(odd).unwrap()).collect();
            got.sort();
            assert_eq!(got, vec![1, 3, 5, 7]);
            // The next one is odd again, and the even ones are still to come.
            assert!(odd(r.next_where(odd).unwrap()));
            let mut even: Vec<_> = (0..5).map(|_| r.next_where(|i| !odd(i)).unwrap()).collect();
            even.sort();
            assert_eq!(even, vec![0, 2, 4, 6, 8]);
        }
        let mut r = Rotation::new(2, false, 5);
        r.mark_bad(1);
        assert_eq!(r.next_where(|i| i == 1), Some(0), "nothing fits: any");
        r.mark_bad(0);
        assert_eq!(r.next_where(|_| true), None);
    }

    #[test]
    fn rotation_skips_bad_presets() {
        let mut r = Rotation::new(3, true, 7);
        r.mark_bad(1);
        assert_eq!(r.usable(), 2);
        for _ in 0..10 {
            assert_ne!(r.next_preset(), Some(1));
        }
        r.mark_bad(0);
        r.mark_bad(2);
        assert_eq!(r.next_preset(), None);
        assert_eq!(Rotation::new(0, true, 1).next_preset(), None);
    }
}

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
            rel == *n
                || file == n.as_str()
                || (!n.ends_with(".milk") && file == format!("{n}.milk"))
        }
    })
}

/// Finds the presets to rotate through, sorted by path below their folder.
pub fn scan(dirs: &[PathBuf], mode: VisualizerPresets) -> Vec<Preset> {
    let mut all = Vec::new();
    for d in dirs {
        walk(d, d, 0, &mut all);
    }
    all.sort_by_key(|p| p.rel.to_lowercase());
    all.dedup_by(|a, b| a.path == b.path);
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

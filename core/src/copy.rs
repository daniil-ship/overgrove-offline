//! Worlds and chosen settings from one instance to another. Nothing in the target is overwritten without a copy.
use crate::{Progress, Store};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Default, Debug)]
pub struct CopyWhat {
    pub worlds: Vec<String>,
    pub keys: bool,
    pub video: bool,
    pub sound: bool,
    pub servers: bool,
}

#[derive(Default, Debug)]
pub struct Copied {
    /// Old folder name and the name it got.
    pub worlds: Vec<(String, String)>,
    pub settings: usize,
    pub servers: bool,
    /// Why something that was asked for was left out.
    pub notes: Vec<&'static str>,
}

const STAGE: &str = ".overgrove-copy";
const VIDEO: &[&str] = &["ao", "attackIndicator", "biomeBlendRadius", "bobView", "chunkSectionFadeInTime", "cloudRange", "enableVsync", "entityDistanceScaling", "entityShadows", "fancyGraphics", "fov", "fovEffectScale", "fullscreen", "gamma", "graphicsMode", "graphicsPreset", "guiScale", "improvedTransparency", "maxAnisotropyBit", "maxFps", "menuBackgroundBlurriness", "mipmapLevels", "particles", "prioritizeChunkUpdates", "renderClouds", "renderDistance", "screenEffectScale", "simulationDistance", "textureFiltering", "vignette", "weatherRadius"];

fn chosen(key: &str, what: &CopyWhat) -> bool {
    what.keys && key.starts_with("key_") || what.sound && key.starts_with("soundCategory_") || what.video && VIDEO.contains(&key)
}

/// Before 1.13 a key was a number, since then a name. One kind means nothing to a game that wants the other.
fn numbered(value: &str) -> bool {
    value.trim().parse::<i32>().is_ok()
}

/// The target's options with the chosen lines of the source. None when nothing would change.
pub fn merge_options(from: &str, to: Option<&str>, what: &CopyWhat, notes: &mut Vec<&'static str>) -> Option<(String, usize)> {
    let old_keys = |s: &str| s.lines().filter(|l| l.starts_with("key_")).find_map(|l| l.split_once(':')).map(|(_, v)| numbered(v));
    let mut what = what.clone();
    if what.keys && matches!((old_keys(from), to.and_then(old_keys)), (Some(a), Some(b)) if a != b) {
        what.keys = false;
        notes.push("Key bindings were left out: these two versions of Minecraft write them differently.");
    }
    let mut wanted: Vec<(&str, &str)> = from.lines().filter_map(|l| l.split_once(':')).filter(|(k, _)| chosen(k, &what)).collect();
    if wanted.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut n = 0;
    match to {
        // Without a version line Minecraft takes the file for a very old one and converts it.
        None => out.extend(from.lines().find(|l| l.starts_with("version:")).map(|l| format!("{l}\n"))),
        Some(to) => {
            for line in to.split_inclusive('\n') {
                let text = line.trim_end_matches(['\r', '\n']);
                let at = text.split_once(':').and_then(|(k, _)| wanted.iter().position(|w| w.0 == k));
                match at.map(|i| wanted.remove(i)) {
                    Some((k, v)) => {
                        n += usize::from(text.split_once(':').is_some_and(|(_, old)| old != v));
                        out += &format!("{k}:{v}{}", &line[text.len()..]);
                    }
                    None => out += line,
                }
            }
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    for (k, v) in wanted {
        n += 1;
        out += &format!("{k}:{v}\n");
    }
    (n > 0).then_some((out, n))
}

/// A name that is not taken: "World", then "World (2)".
fn free(dir: &Path, name: &str) -> String {
    (1..).map(|n| if n == 1 { name.to_string() } else { format!("{name} ({n})") }).find(|n| !dir.join(n).exists()).unwrap_or_default()
}

/// Links are left alone: a world from elsewhere must not pull in other folders.
fn list(dir: &Path, rel: &Path, out: &mut Vec<(PathBuf, u64)>, dirs: &mut Vec<PathBuf>) -> std::io::Result<()> {
    dirs.push(rel.into());
    for e in fs::read_dir(dir.join(rel))? {
        let e = e?;
        let (kind, rel) = (e.file_type()?, rel.join(e.file_name()));
        if kind.is_dir() {
            list(dir, &rel, out, dirs)?;
        } else if kind.is_file() && e.file_name() != "session.lock" {
            out.push((rel, e.metadata()?.len()));
        }
    }
    Ok(())
}

fn failed(what: &str, e: std::io::Error) -> String {
    format!("Couldn't copy {what}: {e}. Check the disk has room and close other programs using these files.")
}

pub fn copy_between(store: &Store, from: &str, to: &str, what: &CopyWhat, progress: Progress) -> Result<Copied, String> {
    if from == to {
        return Err("Choose a different instance to copy to.".into());
    }
    let (from, to) = (store.game_dir(from), store.game_dir(to));
    let stage = to.join(STAGE);
    // Ours alone, and left only by a copy that was cut off.
    let _ = fs::remove_dir_all(&stage);
    let done = staged(&from, &to, &stage, what, progress);
    let _ = fs::remove_dir_all(&stage);
    done
}

/// Everything is made beside its place first, then moved in by renaming.
fn staged(from: &Path, to: &Path, stage: &Path, what: &CopyWhat, progress: Progress) -> Result<Copied, String> {
    let stopped = || "Cancelled".to_string();
    let mut done = Copied::default();
    let mut worlds = Vec::new();
    let mut total = 0;
    for name in &what.worlds {
        let plain = Path::new(name).file_name().is_some_and(|f| f == name.as_str());
        let dir = from.join("saves").join(name);
        if !plain || !dir.join("level.dat").is_file() {
            return Err(format!("The world {name} is no longer there. Open this again."));
        }
        let (mut files, mut dirs) = (Vec::new(), Vec::new());
        list(&dir, Path::new(""), &mut files, &mut dirs).map_err(|e| failed(name, e))?;
        total += files.iter().map(|f| f.1).sum::<u64>();
        worlds.push((name, dir, files, dirs));
    }
    fs::create_dir_all(stage).map_err(|e| failed("the files", e))?;
    let mut copied = 0;
    for (i, (name, dir, files, dirs)) in worlds.iter().enumerate() {
        let tmp = stage.join(i.to_string());
        for d in dirs {
            fs::create_dir_all(tmp.join(d)).map_err(|e| failed(name, e))?;
        }
        for (rel, size) in files {
            if !progress(&format!("Copying {name}"), copied as f32 / total.max(1) as f32) {
                return Err(stopped());
            }
            fs::copy(dir.join(rel), tmp.join(rel)).map_err(|e| failed(name, e))?;
            copied += size;
        }
    }

    let options = to.join("options.txt");
    let mut merged = None;
    if what.keys || what.video || what.sound {
        let read = |p: &Path| match fs::read_to_string(p) {
            Ok(s) => Ok(Some(s)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(failed("options.txt", e)),
        };
        match read(&from.join("options.txt"))? {
            Some(source) => merged = merge_options(&source, read(&options)?.as_deref(), what, &mut done.notes),
            None => done.notes.push("No settings were copied: start the first instance once so it saves them."),
        }
        if let Some((text, _)) = &merged {
            fs::write(stage.join("options.txt"), text).map_err(|e| failed("options.txt", e))?;
        }
    }
    let mut servers = false;
    if what.servers {
        if !from.join("servers.dat").is_file() {
            done.notes.push("There is no server list to copy.");
        } else if to.join("servers.dat").exists() {
            // shortcut: no merge of the two lists, add an NBT writer if players ask for it
            done.notes.push("The server list was left alone: the other instance already has its own.");
        } else {
            fs::copy(from.join("servers.dat"), stage.join("servers.dat")).map_err(|e| failed("the server list", e))?;
            servers = true;
        }
    }
    if !progress("Finishing", 1.0) {
        return Err(stopped());
    }

    let saves = to.join("saves");
    for (i, (name, ..)) in worlds.iter().enumerate() {
        fs::create_dir_all(&saves).map_err(|e| failed(name, e))?;
        let new = free(&saves, name);
        fs::rename(stage.join(i.to_string()), saves.join(&new)).map_err(|e| failed(name, e))?;
        done.worlds.push((name.to_string(), new));
    }
    if let Some((_, n)) = merged {
        if options.exists() {
            fs::copy(&options, to.join(free(to, "options.txt.before-copy"))).map_err(|e| failed("options.txt", e))?;
        }
        fs::rename(stage.join("options.txt"), &options).map_err(|e| failed("options.txt", e))?;
        done.settings = n;
    }
    if servers && !to.join("servers.dat").exists() {
        fs::rename(stage.join("servers.dat"), to.join("servers.dat")).map_err(|e| failed("the server list", e))?;
        done.servers = true;
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> CopyWhat {
        CopyWhat { worlds: vec![], keys: true, video: true, sound: true, servers: true }
    }

    #[test]
    fn only_chosen_lines_change() {
        let from = "version:4000\nkey_key.jump:key.keyboard.j\nrenderDistance:20\nsoundCategory_master:0.5\nlang:fr_fr\n";
        let to = "version:3000\r\nlang:en_us\r\nrenderDistance:8\r\nkey_key.jump:key.keyboard.space\r\n";
        let what = CopyWhat { keys: true, video: true, ..Default::default() };
        let (new, n) = merge_options(from, Some(to), &what, &mut vec![]).unwrap();
        assert_eq!(new, "version:3000\r\nlang:en_us\r\nrenderDistance:20\r\nkey_key.jump:key.keyboard.j\r\n");
        assert_eq!(n, 2);
        let (fresh, _) = merge_options(from, None, &what, &mut vec![]).unwrap();
        assert!(fresh.starts_with("version:4000\n") && !fresh.contains("lang") && !fresh.contains("sound"));
        let mut notes = vec![];
        assert!(merge_options(from, Some("key_key.jump:57\n"), &CopyWhat { keys: true, ..Default::default() }, &mut notes).is_none());
        assert_eq!(notes.len(), 1);
    }

    #[test]
    fn copies_beside_what_is_there_and_cancel_leaves_nothing() {
        let root = std::env::temp_dir().join(format!("overgrove-copy-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let store = Store { root: root.clone(), instances: Vec::new(), settings: Default::default() };
        let (a, b) = (store.game_dir("a"), store.game_dir("b"));
        for d in [a.join("saves/World/region"), b.join("saves/World")] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(a.join("saves/World/level.dat"), "new").unwrap();
        fs::write(a.join("saves/World/region/r.mca"), "chunks").unwrap();
        fs::write(b.join("saves/World/level.dat"), "old").unwrap();
        fs::write(a.join("options.txt"), "version:2\nrenderDistance:20\n").unwrap();
        fs::write(b.join("options.txt"), "version:1\nrenderDistance:8\n").unwrap();
        fs::write(a.join("servers.dat"), "list").unwrap();
        let what = CopyWhat { worlds: vec!["World".into()], ..all() };
        assert!(copy_between(&store, "a", "b", &what, &|_, p| p < 0.1).is_err());
        assert!(!b.join(STAGE).exists() && !b.join("saves/World (2)").exists() && !b.join("servers.dat").exists());
        let done = copy_between(&store, "a", "b", &what, &|_, _| true).unwrap();
        assert_eq!(done.worlds, [("World".to_string(), "World (2)".to_string())]);
        assert_eq!(fs::read_to_string(b.join("saves/World/level.dat")).unwrap(), "old");
        assert_eq!(fs::read_to_string(b.join("saves/World (2)/region/r.mca")).unwrap(), "chunks");
        assert_eq!(fs::read_to_string(b.join("options.txt")).unwrap(), "version:1\nrenderDistance:20\n");
        assert_eq!(fs::read_to_string(b.join("options.txt.before-copy")).unwrap(), "version:1\nrenderDistance:8\n");
        assert!(done.servers && !b.join(STAGE).exists());
        assert!(copy_between(&store, "a", "b", &CopyWhat { worlds: vec!["..".into()], ..Default::default() }, &|_, _| true).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}

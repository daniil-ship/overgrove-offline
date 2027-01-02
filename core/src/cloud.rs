//! Copies of world backups in a folder the player chose, such as one their cloud program keeps in step.
//! Only files are copied: nothing here uses the network.
use crate::Settings;
use std::{fs, io, path::{Path, PathBuf}, sync::Mutex};

/// Overgrove's own folder inside the chosen one.
pub const OWN: &str = "Overgrove backups";
/// What this PC has copied, in Overgrove's own folder. Only these are ever tidied away.
const MADE: &str = "cloud-made.json";

#[derive(Debug, PartialEq)]
pub enum Problem {
    Missing,
    Failed(String),
}

static ONE: Mutex<()> = Mutex::new(());
static LAST: Mutex<Option<Problem>> = Mutex::new(None);

/// Why the last background copy did not arrive, once.
pub fn take_problem() -> Option<Problem> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn settings(root: &Path) -> Option<Settings> {
    serde_json::from_slice(&fs::read(root.join("settings.json")).ok()?).ok()
}

/// A backup was made: copies it across in the background, when a folder is chosen.
pub fn made(root: &Path, zip: &Path) {
    let (root, zip) = (root.to_path_buf(), zip.to_path_buf());
    std::thread::spawn(move || {
        let Some(s) = settings(&root).filter(|s| !s.cloud_folder.is_empty()) else { return };
        if let Err(p) = copy(&root, Path::new(&s.cloud_folder), s.cloud_keep, &zip) {
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
        }
    });
}

/// The newest backup of every world that is not there yet. How many went across.
pub fn copy_newest(root: &Path, dest: &Path, keep: u32) -> Result<u32, Problem> {
    if !dest.is_dir() {
        return Err(Problem::Missing);
    }
    let dirs = |p: &Path| fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect::<Vec<_>>();
    let mut n = 0;
    for world in dirs(&root.join("backups")).iter().flat_map(|o| dirs(o)) {
        let newest = fs::read_dir(&world).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "zip")).max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok());
        if let Some(zip) = newest {
            n += copy(root, dest, keep, &zip)? as u32;
        }
    }
    Ok(n)
}

/// Copies one backup, `.../<instance>/<world>/<name>.zip`, and tidies that world. False when it was there already.
pub fn copy(root: &Path, dest: &Path, keep: u32, zip: &Path) -> Result<bool, Problem> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let fail = |e: io::Error| Problem::Failed(e.to_string());
    // The chosen folder is never made here: when it is gone, the player should hear of it.
    if !dest.is_dir() {
        return Err(Problem::Missing);
    }
    let world = zip.parent().ok_or(Problem::Missing)?;
    let (Some(file), Some(name), Some(owner)) = (zip.file_name(), world.file_name(), world.parent().and_then(Path::file_name)) else { return Err(Problem::Missing) };
    let dir = dest.join(OWN).join(owner).join(name);
    let size = zip.metadata().map_err(fail)?.len();
    let mut to = dir.join(file);
    let stem = zip.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    for n in 2.. {
        match to.metadata() {
            Ok(m) if m.len() == size => return Ok(false),
            Ok(_) => to = dir.join(format!("{stem} {n}.zip")),
            Err(_) => break,
        }
    }
    fs::create_dir_all(&dir).map_err(fail)?;
    let mut made: Vec<(PathBuf, u64)> = fs::read(root.join(MADE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    put(zip, &to).map_err(fail)?;
    made.push((to.clone(), size));
    // The small map beside it, if there is one.
    let (map, map_to) = (zip.with_extension("png"), to.with_extension("png"));
    if map.is_file() && !map_to.exists() && put(&map, &map_to).is_ok() {
        made.push((map_to.clone(), map_to.metadata().map_or(0, |m| m.len())));
    }
    tidy(&dir, keep, &mut made);
    // A list that can't be saved only means that less is tidied away later.
    let part = root.join(MADE).with_extension("part");
    if let Ok(b) = serde_json::to_vec(&made) {
        let _ = fs::write(&part, b).and_then(|()| fs::rename(&part, root.join(MADE)));
    }
    Ok(true)
}

/// Written under another name first, so that a half copy is never taken for a backup.
fn put(from: &Path, to: &Path) -> io::Result<()> {
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let done = (|| {
        let mut a = fs::File::open(from)?;
        let mut b = fs::File::create(&part)?;
        io::copy(&mut a, &mut b)?;
        b.set_modified(a.metadata()?.modified()?)?;
        b.sync_all()?;
        drop(b);
        fs::rename(&part, to)
    })();
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

/// Removes the oldest copies of one world beyond `keep`, only of files that are in the list and still as long as they were.
fn tidy(dir: &Path, keep: u32, made: &mut Vec<(PathBuf, u64)>) {
    let ours = |p: &Path, made: &[(PathBuf, u64)]| p.metadata().is_ok_and(|m| made.iter().any(|f| f.0 == p && f.1 == m.len()));
    let mut zips: Vec<_> = made.iter().map(|f| f.0.clone()).filter(|p| p.parent() == Some(dir) && p.extension().is_some_and(|x| x == "zip") && ours(p, made)).collect();
    zips.sort_by_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    zips.dedup();
    for old in zips.into_iter().skip(keep.max(1) as usize) {
        if fs::remove_file(&old).is_ok() {
            let map = old.with_extension("png");
            if ours(&map, made) {
                let _ = fs::remove_file(&map);
            }
        }
    }
    made.retain(|f| f.0.parent() != Some(dir) || f.0.exists());
}

/// Every whole backup in the chosen folder: whose it was, its world, and the file.
pub fn list(dest: &Path) -> Vec<(String, String, PathBuf)> {
    let inside = |p: &Path| fs::read_dir(p).into_iter().flatten().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect::<Vec<_>>();
    let mut out = vec![];
    for (owner, o) in inside(&dest.join(OWN)) {
        for (world, w) in inside(&o) {
            out.extend(inside(&w).into_iter().filter(|f| f.1.extension().is_some_and(|x| x == "zip")).map(|f| (owner.clone(), world.clone(), f.1)));
        }
    }
    out
}

/// Cloud folders that are surely where they say: OneDrive tells Windows, Dropbox writes it down.
pub fn suggestions() -> Vec<(&'static str, PathBuf)> {
    let var = |n: &str| std::env::var_os(n).map(PathBuf::from);
    let dropbox = ["LOCALAPPDATA", "APPDATA"].iter().filter_map(|v| fs::read(var(v)?.join("Dropbox/info.json")).ok()).find_map(|b| {
        let v: serde_json::Value = serde_json::from_slice(&b).ok()?;
        ["personal", "business"].iter().find_map(|k| v[*k]["path"].as_str().map(PathBuf::from))
    });
    [("OneDrive", var("OneDrive")), ("Dropbox", dropbox)].into_iter().filter_map(|(n, p)| Some((n, p.filter(|p| p.is_dir())?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_copies_are_tidied_and_half_copies_are_not_listed() {
        let d = std::env::temp_dir().join(format!("overgrove-cloud-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (root, dest, world) = (d.join("root"), d.join("drive"), d.join("root/backups/home/World"));
        fs::create_dir_all(&world).unwrap();
        let backup = |n: u64| {
            let zip = world.join(format!("auto-{n}.zip"));
            fs::write(&zip, vec![0; n as usize]).unwrap();
            fs::File::options().write(true).open(&zip).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(n)).unwrap();
            zip
        };
        assert_eq!(copy(&root, &dest, 2, &backup(1)), Err(Problem::Missing));
        assert!(!dest.exists());
        let there = dest.join(OWN).join("home/World");
        fs::create_dir_all(&there).unwrap();
        // Not ours, though they look like it. The third has a name we use, with something else in it.
        for f in ["auto-0.zip", "notes.txt", "auto-3.zip"] {
            fs::write(there.join(f), "the player's").unwrap();
        }
        for n in 1..=4 {
            assert_eq!(copy(&root, &dest, 2, &backup(n)), Ok(true));
        }
        assert_eq!(copy(&root, &dest, 2, &backup(4)), Ok(false));
        let has = |f: &str| there.join(f).exists();
        assert!(has("auto-0.zip") && has("notes.txt") && has("auto-3.zip") && has("auto-3 2.zip") && has("auto-4.zip"));
        assert!(!has("auto-1.zip") && !has("auto-2.zip"));
        // A copy cut off halfway.
        fs::write(there.join("auto-9.zip.part"), "half").unwrap();
        assert!(list(&dest).iter().all(|f| f.2.extension().unwrap() == "zip"));
        assert_eq!(list(&dest).len(), 4);
        assert!(put(&d.join("gone.zip"), &there.join("auto-8.zip")).is_err());
        assert!(!has("auto-8.zip") && !has("auto-8.zip.part"));
        fs::remove_dir_all(d).unwrap();
    }
}

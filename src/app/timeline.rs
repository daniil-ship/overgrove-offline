//! A world's backups as a timeline, and going back to one without losing the present world.
use crate::lang::tf;
use super::manage::{back_up, megabytes, when, Backup};
use super::*;
use std::{fs, io, io::Read, sync::Mutex, time::SystemTime};

/// Stores a small map of the world beside its backup. A backup without one is still a backup.
pub fn picture(world: &Path, zip: &Path) {
    let Some(i) = crate::saves::small_map(world) else { return };
    let part = zip.with_extension("png.part");
    if fs::write(&part, crate::tex::encode(&i)).is_ok() && fs::rename(&part, zip.with_extension("png")).is_err() {
        let _ = fs::remove_file(part);
    }
}

/// A backup name that is not taken yet: one must never write over another.
pub(super) fn free_name(dir: &Path, stem: &str) -> PathBuf {
    let mut at = dir.join(format!("{stem}.zip"));
    let mut n = 2;
    while at.exists() {
        at = dir.join(format!("{stem} {n}.zip"));
        n += 1;
    }
    at
}

pub(super) fn stamp() -> String {
    let [y, m, d, h, n] = win::local(SystemTime::now());
    format!("{y}-{m:02}-{d:02} {h:02}.{n:02}")
}

/// Held while a world folder is being swapped, so that nothing repairs a swap that is still under way.
static SWAP: Mutex<()> = Mutex::new(());
const OLD: &str = ".overgrove-old-";
const NEW: &str = ".overgrove-new-";

/// Puts right what a restore left when Overgrove stopped halfway through the swap. Deletes nothing.
pub(super) fn recover(saves: &Path) {
    let _held = SWAP.lock().unwrap_or_else(|e| e.into_inner());
    for e in fs::read_dir(saves).into_iter().flatten().flatten() {
        let Some(name) = e.file_name().to_string_lossy().strip_prefix(OLD).map(String::from) else { continue };
        let mut to = saves.join(&name);
        for n in 1..100 {
            if !to.exists() {
                let _ = fs::rename(e.path(), &to);
                break;
            }
            to = saves.join(format!("{name} (before restore {n})"));
        }
    }
}

fn unpack(zip: &mut zip::ZipArchive<io::BufReader<fs::File>>, to: &Path, tick: jobs::Tick) -> Result<(), String> {
    let e = |e: &dyn std::fmt::Display| tf!("The backup could not be restored: {0}. Your world is as it was.", e);
    fs::create_dir_all(to).map_err(|x| e(&x))?;
    let all = zip.len();
    // shortcut: a world larger than this is refused, raise it if a real one ever is
    let mut room: u64 = 64 << 30;
    for n in 0..all {
        if !tick(&tf!("File {0} of {1}", n + 1, all), n as f32 / all as f32) {
            return Err(crate::net::CANCELLED.to_string());
        }
        let f = zip.by_index(n).map_err(|x| e(&x))?;
        let Some(rel) = f.enclosed_name() else { continue };
        let at = to.join(rel);
        if f.is_dir() {
            fs::create_dir_all(at).map_err(|x| e(&x))?;
            continue;
        }
        fs::create_dir_all(at.parent().unwrap_or(to)).map_err(|x| e(&x))?;
        let size = f.size();
        room = room.checked_sub(size).ok_or_else(|| e(&"it is too large to be a world"))?;
        let mut out = fs::File::create(at).map_err(|x| e(&x))?;
        if io::copy(&mut f.take(size + 1), &mut out).map_err(|x| e(&x))? != size {
            return Err(e(&"a file in it is damaged"));
        }
    }
    if !to.join("level.dat").is_file() {
        return Err(e(&"there is no world in it"));
    }
    Ok(())
}

/// The world as the backup has it, in place of the present one, which is backed up into `keep` first.
/// The backup is unpacked beside the world and swapped in by renaming: a full disk or a dead process leaves a whole world.
pub(super) fn restore(zip: &Path, saves: &Path, world: &str, keep: &Path, tick: jobs::Tick) -> Result<(), String> {
    let e = |e: &dyn std::fmt::Display| tf!("The backup could not be restored: {0}. Your world is as it was.", e);
    if Path::new(world).file_name().is_none_or(|n| n != world) {
        return Err(e(&"its world has no usable name"));
    }
    let file = fs::File::open(zip).map_err(|x| e(&x))?;
    let mut z = zip::ZipArchive::new(io::BufReader::new(file)).map_err(|x| e(&x))?;
    // Before the present world is backed up for nothing.
    if z.index_for_name("level.dat").is_none() {
        return Err(e(&"there is no world in it"));
    }
    fs::create_dir_all(saves).map_err(|x| e(&x))?;
    recover(saves);
    let (at, new, old) = (saves.join(world), saves.join(format!("{NEW}{world}")), saves.join(format!("{OLD}{world}")));
    if at.exists() {
        let to = free_name(keep, &format!("{} before restore", stamp()));
        back_up(&at, &to, tick)?;
        picture(&at, &to);
    }
    // Only ever a half unpacked copy of a backup that is still there.
    let _ = fs::remove_dir_all(&new);
    let done = unpack(&mut z, &new, tick).and_then(|()| {
        let _held = SWAP.lock().unwrap_or_else(|e| e.into_inner());
        let had = at.exists();
        if had {
            fs::rename(&at, &old).map_err(|_| e(&"Minecraft is using this world. Close it and try again"))?;
        }
        if let Err(x) = fs::rename(&new, &at) {
            if had {
                let _ = fs::rename(&old, &at);
            }
            return Err(e(&x));
        }
        // Its contents are in the backup made above.
        let _ = fs::remove_dir_all(&old);
        Ok(())
    });
    if done.is_err() {
        let _ = fs::remove_dir_all(&new);
    }
    done
}

const HEAD: f32 = 34.0;
const ROW: f32 = 66.0;

/// The backups of each world together, the world backed up last first. They arrive newest first.
fn grouped(backups: &[Backup]) -> Vec<((&str, Option<&str>), Vec<&Backup>)> {
    let mut out: Vec<((&str, Option<&str>), Vec<&Backup>)> = vec![];
    for b in backups {
        let of = (b.world.as_str(), b.from.as_deref());
        match out.iter_mut().find(|g| g.0 == of) {
            Some(g) => g.1.push(b),
            None => out.push((of, vec![b])),
        }
    }
    out
}

pub(super) fn height(backups: &[Backup]) -> f32 {
    grouped(backups).iter().map(|g| HEAD + g.1.len() as f32 * ROW).sum()
}

impl App {
    pub(super) fn timeline(&mut self, u: &mut Ui, v: Rect, mut y: f32, i: &Instance, backups: &[Backup]) {
        let t = u.theme;
        let key = format!("restore {}", i.id);
        let running = self.running(&i.id);
        let idle = !running && !self.busy(&key);
        for ((world, from), list) in grouped(backups) {
            let (title, saves, keep) = self.world_places(i, world);
            let head = match from {
                Some(of) => tf!("In your cloud folder: {0}, from {1}", title, of),
                None => tf!("Backups of {0}", title),
            };
            u.text(&head, v.x + 12.0, y + 10.0, v.w - 24.0, 15.0, true, t.ink);
            y += HEAD;
            for (n, b) in list.iter().enumerate() {
                let row = r(v.x, y, v.w - 10.0, ROW);
                y += ROW;
                if row.y + ROW < v.y || row.y > v.y + v.h {
                    continue;
                }
                // The line of time, newest at the top.
                let (top, end) = (if n == 0 { 33.0 } else { 0.0 }, if n + 1 == list.len() { 33.0 } else { ROW });
                u.fill(r(row.x + 17.0, row.y + top, 2.0, end - top), 0.0, t.hover);
                u.fill(r(row.x + 13.0, row.y + 28.0, 10.0, 10.0), 5.0, t.leaf);
                let thumb = r(row.x + 36.0, row.y + 7.0, 52.0, 52.0);
                if b.pictured {
                    self.picture(u, &b.file.with_extension("png").to_string_lossy(), 256, thumb, 8.0);
                } else {
                    u.fill(thumb, 8.0, t.sunk);
                    u.icon("image", thumb.x + 15.0, thumb.y + 15.0, 22.0, t.soft);
                }
                let bw = u.button_width("Restore", false, false);
                let stem = b.file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let how = if stem.starts_with("auto-") { ", automatic" } else if stem.contains("before restore") { ", before a restore" } else if stem.contains("before repair") { ", before a repair" } else { "" };
                u.text(&when(b.made), row.x + 102.0, row.y + 13.0, row.w - bw - 164.0, 16.0, true, t.ink);
                u.text(&format!("{}{how}", megabytes(b.size)), row.x + 102.0, row.y + 37.0, row.w - bw - 164.0, 13.0, false, t.soft);
                let file = b.file.display();
                if from.is_none() && u.button(&format!("bin {file}"), r(row.x + row.w - 50.0, row.y + 12.0, 42.0, 42.0), Kind::Ghost, Some("trash"), "", "Move backup to the Recycle Bin", true) {
                    match win::recycle(&b.file) {
                        Ok(()) if b.pictured => drop(win::recycle(&b.file.with_extension("png"))),
                        Ok(()) => {}
                        Err(e) => self.say(e),
                    }
                    self.read_worlds();
                }
                let tip = if running { "Close the game first" } else { "" };
                if u.button(&format!("restore {file}"), r(row.x + row.w - 58.0 - bw, row.y + 12.0, bw, 42.0), Kind::Quiet, None, "Restore", tip, idle) {
                    let (zip, saves, name, keep) = (b.file.clone(), saves.clone(), b.world.clone(), keep.clone());
                    let game = (i.loader == Loader::Bedrock).then(|| i.version == "Preview").map(overgrove_core::bedrock::Bedrock::open);
                    let said = title.clone();
                    self.job(&key, &tf!("Restoring {0}", title), move |tick| game.map_or(Ok(()), |g| g.free()).and_then(|()| restore(&zip, &saves, &name, &keep, tick)), move |a, ()| {
                        a.read_worlds();
                        a.forget_trophies();
                        a.say(tf!("{0} is restored. The world as it was is in its backups.", said));
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restoring_keeps_the_present_world_and_fails_without_touching_it() {
        let d = std::env::temp_dir().join(format!("overgrove-timeline-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (saves, keep) = (d.join("saves"), d.join("backups"));
        let world = saves.join("Home");
        fs::create_dir_all(world.join("region")).unwrap();
        fs::write(world.join("level.dat"), "then").unwrap();
        let zip = free_name(&keep, "a");
        back_up(&world, &zip, &|_, _| true).unwrap();
        assert_ne!(free_name(&keep, "a"), zip);
        fs::write(world.join("level.dat"), "now").unwrap();
        fs::write(world.join("region/new"), "later").unwrap();
        let count = || fs::read_dir(&keep).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "zip")).count();
        // Stopped while unpacking: the world is as it was, and nothing half done is left.
        // The old zip holds one file and the present world two: this stops the unpacking, not the backup.
        let stop = |words: &str, _: f32| words != "File 1 of 1";
        assert!(restore(&zip, &saves, "Home", &keep, &stop).is_err());
        assert_eq!(fs::read_to_string(world.join("level.dat")).unwrap(), "now");
        assert_eq!(fs::read_dir(&saves).unwrap().count(), 1);
        fs::write(d.join("junk.zip"), "not a zip").unwrap();
        assert!(restore(&d.join("junk.zip"), &saves, "Home", &keep, &|_, _| true).is_err());
        assert!(restore(&zip, &saves, "..", &keep, &|_, _| true).is_err());
        let before = count();
        restore(&zip, &saves, "Home", &keep, &|_, _| true).unwrap();
        assert_eq!(fs::read_to_string(world.join("level.dat")).unwrap(), "then");
        assert!(!world.join("region/new").exists() && count() == before + 1);
        assert_eq!(fs::read_dir(&saves).unwrap().count(), 1);
        // A copy from the cloud folder goes the same way.
        let drive = d.join("drive");
        fs::create_dir_all(&drive).unwrap();
        fs::create_dir_all(d.join("root/home/Home")).unwrap();
        let mine = d.join("root/home/Home/a.zip");
        fs::copy(&zip, &mine).unwrap();
        overgrove_core::cloud::copy(&d.join("root"), &drive, 5, &mine).unwrap();
        let there = super::super::cloud::found(&drive.to_string_lossy(), false).remove(0);
        fs::write(world.join("level.dat"), "newer").unwrap();
        let before = count();
        restore(&there.file, &saves, &there.world, &keep, &|_, _| true).unwrap();
        assert!(fs::read_to_string(world.join("level.dat")).unwrap() == "then" && count() == before + 1);
        // Died between the two renames: the world comes back under its own name.
        fs::rename(&world, saves.join(".overgrove-old-Home")).unwrap();
        recover(&saves);
        assert!(world.join("level.dat").is_file());
        fs::remove_dir_all(d).unwrap();
    }
}

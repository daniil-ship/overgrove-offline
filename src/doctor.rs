//! The world doctor: finds the damaged places of a Java world, and takes only those back from its backups.
use crate::lang::tf;
use crate::saves::{lz4, Cursor};
use crate::schematic::{inflate_raw, maybe_gunzip};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};

type Tick<'a> = &'a (dyn Fn(&str, f32) -> bool + Sync);
const SECTOR: u64 = 4096;
/// No chunk Minecraft writes is larger. Larger ones are not judged.
const MOST: u64 = 64 << 20;
const BUSY: &str = "Minecraft is using this world. Leave the world and try again";

/// Something damaged: a file of the world, and for a region file which chunk (0 to 31), or all of it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spot {
    pub file: PathBuf,
    pub chunk: Option<[usize; 2]>,
}
#[derive(Default, Debug)]
pub struct Found {
    pub checked: usize,
    pub bad: Vec<Spot>,
}
impl Spot {
    /// Where it is, for people.
    pub fn place(&self) -> String {
        let path = self.file.to_string_lossy().replace('\\', "/");
        let Some([rx, rz]) = region(&self.file) else {
            return if path.starts_with("level") { "The world's own settings".into() } else { "A player's place and things".into() };
        };
        let dim = if path.contains("the_nether/") || path.starts_with("DIM-1/") { "Nether" } else if path.contains("the_end/") || path.starts_with("DIM1/") { "End" } else if path.starts_with("dimensions/minecraft/overworld/") || path.matches('/').count() == 1 { "Overworld" } else { "Another dimension" };
        let dim = crate::lang::t(dim);
        match self.chunk {
            Some([x, z]) => tf!("{0}, around X {1}, Z {2}", dim, (rx * 32 + x as i32) * 16 + 8, (rz * 32 + z as i32) * 16 + 8),
            None => tf!("{0}, from X {1}, Z {2} to X {3}, Z {4}", dim, rx * 512, rz * 512, rx * 512 + 511, rz * 512 + 511),
        }
    }
}

/// The numbers in `r.1.-2.mca`.
fn region(file: &Path) -> Option<[i32; 2]> {
    let name = file.file_name()?.to_str()?.strip_prefix("r.")?.strip_suffix(".mca")?;
    let (x, z) = name.split_once('.')?;
    Some([x.parse().ok()?, z.parse().ok()?])
}
fn kind(file: &Path) -> &str {
    file.parent().and_then(Path::file_name).and_then(|n| n.to_str()).unwrap_or("")
}

/// The files that are judged, as paths inside the world: regions of every dimension, level.dat and the players.
fn files(world: &Path) -> io::Result<Vec<PathBuf>> {
    fn walk(root: &Path, at: &Path, deep: u8, out: &mut Vec<PathBuf>) -> io::Result<()> {
        for e in fs::read_dir(at)? {
            let e = e?;
            let (path, what) = (e.path(), e.file_type()?);
            if what.is_dir() && deep < 6 {
                walk(root, &path, deep + 1, out)?;
            } else if what.is_file() {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
                let player = rel.parent().is_some_and(|p| p == Path::new("playerdata") || p == Path::new("players/data")) && rel.extension().is_some_and(|x| x == "dat");
                if player || rel == Path::new("level.dat") || region(&rel).is_some() && ["region", "entities", "poi"].contains(&kind(&rel)) {
                    out.push(rel);
                }
            }
        }
        Ok(())
    }
    let mut out = vec![];
    walk(world, world, 0, &mut out)?;
    out.sort();
    Ok(out)
}

/* ---------- judging ---------- */

/// One chunk as it lies in the file, still packed.
struct Raw {
    how: u8,
    data: Vec<u8>,
}
enum Piece {
    Absent,
    Bad,
    Raw(Raw),
}

/// Only the end of a file is damage. Anything else, such as a file in use, says nothing about the world.
fn whole(r: io::Result<()>) -> io::Result<bool> {
    match r {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e),
    }
}

/// `near` holds the `.mcc` files of chunks that are too large for the region file.
fn piece(f: &mut File, head: &[u8], near: &Path, [rx, rz]: [i32; 2], [x, z]: [usize; 2]) -> io::Result<Piece> {
    let k = (z * 32 + x) * 4;
    let e = u32::from_be_bytes(head[k..k + 4].try_into().unwrap());
    let (at, room) = ((e >> 8) as u64 * SECTOR, (e & 255) as u64 * SECTOR);
    if e == 0 {
        return Ok(Piece::Absent);
    }
    let mut h = [0; 5];
    if at < 2 * SECTOR || room == 0 {
        return Ok(Piece::Bad);
    }
    f.seek(SeekFrom::Start(at))?;
    if !whole(f.read_exact(&mut h))? {
        return Ok(Piece::Bad);
    }
    let (len, how) = (u32::from_be_bytes(h[..4].try_into().unwrap()) as u64, h[4] & 127);
    if h[4] & 128 != 0 {
        return match File::open(near.join(format!("c.{}.{}.mcc", rx * 32 + x as i32, rz * 32 + z as i32))) {
            Ok(big) => {
                let mut data = vec![];
                big.take(MOST + 1).read_to_end(&mut data)?;
                Ok(Piece::Raw(Raw { how, data }))
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Piece::Bad),
            Err(e) => Err(e),
        };
    }
    // A chunk of exactly 256 sectors wraps around in the header on some servers: its length is then what counts.
    if len < 1 || len + 4 > room.max(SECTOR) {
        return Ok(Piece::Bad);
    }
    let mut data = vec![0; len as usize - 1];
    Ok(if whole(f.read_exact(&mut data))? { Piece::Raw(Raw { how, data }) } else { Piece::Bad })
}

fn adler(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for part in data.chunks(5552) {
        for v in part {
            a += *v as u32;
            b += a;
        }
        (a, b) = (a % 65521, b % 65521);
    }
    b << 16 | a
}

/// Unpacks and reads to the end, as Minecraft would. Packing that is not known is never called damage.
fn good(raw: &Raw, what: &str, [cx, cz]: [i32; 2]) -> bool {
    if raw.data.len() as u64 > MOST {
        return true;
    }
    let nbt = match raw.how {
        1 => maybe_gunzip(&raw.data).ok(),
        2 => raw.data.len().checked_sub(4).filter(|n| *n >= 2).and_then(|n| {
            let out = inflate_raw(&raw.data[2..n]).ok()?;
            (adler(&out).to_be_bytes() == raw.data[n..]).then_some(out)
        }),
        3 => Some(raw.data.clone()),
        4 => lz4(&raw.data),
        5..=127 => return true,
        _ => None,
    };
    nbt.and_then(|n| place_in(&n)).is_some_and(|at| at.is_none_or(|at| what == "poi" || at == [cx, cz]))
}

/// None when the data is damaged, else the chunk it says it is, where it says so.
fn place_in(nbt: &[u8]) -> Option<Option<[i32; 2]>> {
    fn int(c: &mut Cursor) -> Option<i32> {
        Some(i32::from_be_bytes(c.take(4)?.try_into().ok()?))
    }
    fn compound(c: &mut Cursor, deep: u8, x: &mut Option<i32>, z: &mut Option<i32>) -> Option<()> {
        while let Some((t, name)) = c.entry()? {
            match (t, name) {
                (3, "xPos") => *x = Some(int(c)?),
                (3, "zPos") => *z = Some(int(c)?),
                (10, "Level") if deep == 0 => compound(c, 1, x, z)?,
                (11, "Position") if deep == 0 => {
                    let n = c.len()?;
                    if n == 2 {
                        (*x, *z) = (Some(int(c)?), Some(int(c)?));
                    } else {
                        c.take(n.checked_mul(4)?)?;
                    }
                }
                _ => c.skip(t, 1)?,
            }
        }
        Some(())
    }
    let mut c = Cursor(nbt);
    if c.entry()??.0 != 10 {
        return None;
    }
    let (mut x, mut z) = (None, None);
    compound(&mut c, 0, &mut x, &mut z)?;
    Some(x.zip(z).map(|(x, z)| [x, z]))
}

fn dat_ok(path: &Path) -> io::Result<bool> {
    let b = fs::read(path)?;
    Ok(maybe_gunzip(&b).ok().and_then(|n| place_in(&n)).is_some())
}

struct Region {
    file: File,
    head: Vec<u8>,
    near: PathBuf,
    at: [i32; 2],
}
impl Region {
    /// None when the whole file is damaged: too short for its own table, or a table that was wiped.
    fn open(path: &Path, near: &Path) -> io::Result<Option<Region>> {
        let mut file = File::open(path)?;
        let (mut head, size) = (vec![0; 2 * SECTOR as usize], file.metadata()?.len());
        if !whole(file.read_exact(&mut head))? || size > 2 * SECTOR && head[..SECTOR as usize].iter().all(|b| *b == 0) {
            return Ok(None);
        }
        Ok(Some(Region { file, head, near: near.into(), at: region(path).unwrap_or_default() }))
    }
    /// The chunk if it is there and whole; `Bad` if it is damaged.
    fn judge(&mut self, what: &str, [x, z]: [usize; 2]) -> io::Result<Piece> {
        let at = [self.at[0] * 32 + x as i32, self.at[1] * 32 + z as i32];
        Ok(match piece(&mut self.file, &self.head, &self.near, self.at, [x, z])? {
            Piece::Raw(r) if !good(&r, what, at) => Piece::Bad,
            p => p,
        })
    }
}

/// Reads the whole world and changes nothing. `backups` newest first.
pub fn check(world: &Path, backups: &[PathBuf], tick: Tick) -> Result<Found, String> {
    let e = |e: io::Error| match e.raw_os_error() {
        // In use, or a part of it is locked.
        Some(32 | 33) => format!("{BUSY}."),
        _ => tf!("The world could not be read: {0}", e),
    };
    let list = files(world).map_err(e)?;
    // Unpacking is the work, so some of the processors share it.
    let (next, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
    let work = || {
        let mut out = Found::default();
        while !stop.load(Relaxed) {
            let n = next.fetch_add(1, Relaxed);
            let Some(rel) = list.get(n) else { break };
            let ok = tick(&tf!("File {0} of {1}", n + 1, list.len()), n as f32 / list.len() as f32);
            if let Err(x) = if ok { look(world, rel, backups, &mut out).map_err(e) } else { Err(crate::net::CANCELLED.into()) } {
                stop.store(true, Relaxed);
                return Err(x);
            }
        }
        Ok(out)
    };
    let many = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4));
    let parts: Vec<_> = std::thread::scope(|s| {
        let all: Vec<_> = (0..many).map(|_| s.spawn(work)).collect();
        all.into_iter().map(|t| t.join().unwrap_or_else(|_| Err("The world could not be read.".into()))).collect()
    });
    let mut out = Found::default();
    for p in parts {
        let p = p?;
        out.checked += p.checked;
        out.bad.extend(p.bad);
    }
    out.bad.sort();
    Ok(out)
}

/// One file of the world.
fn look(world: &Path, rel: &Path, backups: &[PathBuf], out: &mut Found) -> io::Result<()> {
    let path = world.join(rel);
    if region(rel).is_none() {
        out.checked += 1;
        if !dat_ok(&path)? {
            out.bad.push(Spot { file: rel.into(), chunk: None });
        }
        return Ok(());
    }
    // Minecraft makes empty ones itself. It is damage only if there was something in it.
    if fs::metadata(&path)?.len() == 0 {
        if had(backups.first(), rel) {
            out.bad.push(Spot { file: rel.into(), chunk: None });
        }
        return Ok(());
    }
    let Some(mut r) = Region::open(&path, path.parent().unwrap_or(world))? else {
        out.bad.push(Spot { file: rel.into(), chunk: None });
        return Ok(());
    };
    for k in 0..1024 {
        let chunk = [k % 32, k / 32];
        match r.judge(kind(rel), chunk)? {
            Piece::Absent => continue,
            Piece::Bad => out.bad.push(Spot { file: rel.into(), chunk: Some(chunk) }),
            Piece::Raw(_) => {}
        }
        out.checked += 1;
    }
    Ok(())
}

/* ---------- repair ---------- */

type Zip = zip::ZipArchive<io::BufReader<File>>;
fn open_zip(at: &Path) -> Option<Zip> {
    zip::ZipArchive::new(io::BufReader::new(File::open(at).ok()?)).ok()
}
fn inside(rel: &Path) -> String {
    rel.to_string_lossy().replace('\\', "/")
}
fn had(zip: Option<&PathBuf>, rel: &Path) -> bool {
    zip.and_then(|z| open_zip(z)).is_some_and(|mut z| z.by_name(&inside(rel)).is_ok_and(|f| f.size() > 2 * SECTOR))
}
/// One file of a backup, unpacked at `to`. False if it isn't in there or is damaged itself.
fn unpack(zip: &mut Zip, name: &str, to: &Path) -> Result<bool, String> {
    let Ok(mut f) = zip.by_name(name) else { return Ok(false) };
    let mut out = File::create(to).map_err(|e| tf!("The backup could not be unpacked: {0}", e))?;
    let mut buf = vec![0; 1 << 16];
    loop {
        match f.read(&mut buf) {
            Ok(0) => return Ok(true),
            Ok(n) => out.write_all(&buf[..n]).map_err(|e| tf!("The backup could not be unpacked: {0}", e))?,
            Err(_) => return Ok(false),
        }
    }
}

enum Cure {
    /// All of the file, lying here.
    File(PathBuf),
    Chunks(Vec<([usize; 2], Raw)>),
}

/// Puts back what the backups still have, the newest first. Returns what none of them has.
/// The caller has backed the whole world up before. Each file is changed on a copy that then takes its place.
pub fn repair(world: &Path, bad: &[Spot], backups: &[PathBuf], work: &Path, tick: Tick) -> Result<Vec<Spot>, String> {
    let io_err = |e: io::Error| tf!("The repair stopped: {0}. The world as it was is in its backups.", e);
    let mut left: BTreeMap<&Path, Vec<Option<[usize; 2]>>> = BTreeMap::new();
    for s in bad {
        left.entry(&s.file).or_default().push(s.chunk);
    }
    fs::create_dir_all(work).map_err(io_err)?;
    // Minecraft keeps the one before of these itself, and it is newer than any backup.
    for (rel, _) in left.clone() {
        let old = world.join(format!("{}_old", inside(rel)));
        if region(rel).is_none() && old.is_file() && dat_ok(&old).map_err(io_err)? {
            put(&world.join(rel), |to| fs::copy(&old, to).map(drop)).map_err(io_err)?;
            left.remove(rel);
        }
    }
    for (n, at) in backups.iter().enumerate() {
        if left.is_empty() {
            break;
        }
        if !tick(&tf!("Backup {0} of {1}", n + 1, backups.len()), n as f32 / backups.len() as f32) {
            return Err(crate::net::CANCELLED.into());
        }
        let Some(mut zip) = open_zip(at) else { continue };
        for (rel, spots) in left.clone() {
            let mine = work.join(rel.file_name().unwrap_or_default());
            if !unpack(&mut zip, &inside(rel), &mine)? {
                continue;
            }
            let cure = match region(rel) {
                None => dat_ok(&mine).map_err(io_err)?.then(|| Cure::File(mine.clone())),
                Some([rx, rz]) => match Region::open(&mine, work).map_err(io_err)? {
                    None => None,
                    Some(_) if spots == [None] => Some(Cure::File(mine.clone())),
                    Some(mut r) => {
                        let mut got = vec![];
                        for chunk in spots.iter().flatten() {
                            let side = format!("c.{}.{}.mcc", rx * 32 + chunk[0] as i32, rz * 32 + chunk[1] as i32);
                            let apart = unpack(&mut zip, &inside(&rel.with_file_name(&side)), &work.join(&side))?;
                            if let Piece::Raw(raw) = r.judge(kind(rel), *chunk).map_err(io_err)? {
                                got.push((*chunk, raw));
                            }
                            if apart {
                                let _ = fs::remove_file(work.join(&side));
                            }
                        }
                        Some(Cure::Chunks(got))
                    }
                },
            };
            match cure {
                None => {}
                Some(Cure::File(from)) => {
                    put(&world.join(rel), |to| fs::copy(&from, to).map(drop)).map_err(io_err)?;
                    left.remove(rel);
                }
                Some(Cure::Chunks(got)) => {
                    if got.is_empty() {
                        continue;
                    }
                    mend(&world.join(rel), &got).map_err(io_err)?;
                    let still = left.get_mut(rel).unwrap();
                    still.retain(|s| !got.iter().any(|(c, _)| *s == Some(*c)));
                    if still.is_empty() {
                        left.remove(rel);
                    }
                }
            }
        }
    }
    Ok(left.into_iter().flat_map(|(f, s)| s.into_iter().map(|chunk| Spot { file: f.into(), chunk })).collect())
}

/// Writes beside the file, and takes its place only once all of it is on the disk.
fn put(at: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    let part = PathBuf::from(format!("{}.overgrove-part", at.display()));
    let done = write(&part).and_then(|()| File::options().write(true).open(&part)?.sync_all()).and_then(|()| fs::rename(&part, at));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

/// The region with these chunks added at its end. Everything else in it stays byte for byte.
fn mend(at: &Path, chunks: &[([usize; 2], Raw)]) -> io::Result<()> {
    let [rx, rz] = region(at).unwrap_or_default();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
    put(at, |to| {
        fs::copy(at, to)?;
        let mut f = File::options().read(true).write(true).open(to)?;
        for ([x, z], raw) in chunks {
            let (mut body, mut how) = (&raw.data[..], raw.how);
            if body.len() as u64 + 5 > 255 * SECTOR {
                put(&at.with_file_name(format!("c.{}.{}.mcc", rx * 32 + *x as i32, rz * 32 + *z as i32)), |to| fs::write(to, body))?;
                (body, how) = (&[], how | 128);
            }
            let start = f.seek(SeekFrom::End(0))?.next_multiple_of(SECTOR);
            let room = (body.len() as u64 + 5).div_ceil(SECTOR);
            f.set_len(start + room * SECTOR)?;
            f.seek(SeekFrom::Start(start))?;
            f.write_all(&(body.len() as u32 + 1).to_be_bytes())?;
            f.write_all(&[how])?;
            f.write_all(body)?;
            let k = (z * 32 + x) as u64 * 4;
            f.seek(SeekFrom::Start(k))?;
            f.write_all(&(((start / SECTOR) as u32) << 8 | room as u32).to_be_bytes())?;
            f.seek(SeekFrom::Start(SECTOR + k))?;
            f.write_all(&now.to_be_bytes())?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nbt(x: i32, z: i32, fill: u8) -> Vec<u8> {
        let mut c = vec![10, 0, 0];
        for (name, v) in [("xPos", x), ("zPos", z)] {
            c.extend([3, 0, 4]);
            c.extend(name.bytes());
            c.extend(v.to_be_bytes());
        }
        c.extend([7, 0, 1, b'd', 0, 0, 0x13, 0x88]);
        c.extend([fill; 5000]);
        c.push(0);
        c
    }
    /// Chunks packed without compression, at 0,0 and 1,0 and 2,0.
    fn make(at: &Path, fill: u8) {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, vec![0; 8192]).unwrap();
        let all: Vec<_> = (0..3).map(|x| ([x, 0], Raw { how: 3, data: nbt(x as i32, 0, fill) })).collect();
        mend(at, &all).unwrap();
    }
    fn pack(world: &Path, to: &Path) {
        let mut z = zip::ZipWriter::new(File::create(to).unwrap());
        for f in files(world).unwrap() {
            z.start_file(inside(&f), zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(&fs::read(world.join(f)).unwrap()).unwrap();
        }
        z.finish().unwrap();
    }
    fn hurt(at: &Path, pos: u64, with: &[u8]) {
        let mut f = File::options().write(true).open(at).unwrap();
        f.seek(SeekFrom::Start(pos)).unwrap();
        f.write_all(with).unwrap();
    }

    #[test]
    fn only_damaged_places_come_back_from_backups() {
        let d = std::env::temp_dir().join(format!("overgrove-doctor-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (w, zips) = (d.join("w"), [d.join("new.zip"), d.join("old.zip")]);
        let (a, b) = (w.join("region/r.0.0.mca"), w.join("DIM-1/region/r.0.0.mca"));
        fs::create_dir_all(w.join("playerdata")).unwrap();
        for f in ["level.dat", "playerdata/p.dat"] {
            fs::write(w.join(f), nbt(0, 0, 1)).unwrap();
        }
        make(&a, 1);
        make(&b, 1);
        pack(&w, &zips[1]);
        // The newer backup already has chunk 1 damaged, so that one comes from the older.
        make(&a, 2);
        hurt(&a, 8192 + 2 * 4096 + 5, &[99; 9]);
        pack(&w, &zips[0]);
        make(&a, 3);
        let quiet: Tick = &|_, _| true;
        assert!(check(&w, &zips, quiet).unwrap().bad.is_empty());
        let untouched = fs::read(&a).unwrap()[8192 + 4 * 4096..8192 + 6 * 4096].to_vec();
        hurt(&a, 8192 + 5, &[99; 9]);
        hurt(&a, 4, &[0, 0, 2, 2]); // chunk 1 points at chunk 0
        fs::write(&b, []).unwrap();
        fs::write(w.join("level.dat"), [10, 0]).unwrap();
        fs::write(w.join("level.dat_old"), nbt(0, 0, 4)).unwrap();
        fs::write(w.join("playerdata/p.dat"), "").unwrap();
        let found = check(&w, &zips, quiet).unwrap();
        assert_eq!(found.bad.len(), 5, "{:?}", found.bad);
        assert!(found.bad.iter().any(|s| s.place() == "Overworld, around X 24, Z 8"));
        // Without backups only what Minecraft kept itself comes back.
        let left = repair(&w, &found.bad, &zips, &d.join("work"), quiet).unwrap();
        assert!(left.is_empty(), "{left:?}");
        assert!(check(&w, &zips, quiet).unwrap().bad.is_empty());
        let mut r = Region::open(&a, &w.join("region")).unwrap().unwrap();
        for (x, fill) in [(0, 2), (1, 1), (2, 3)] {
            let Piece::Raw(raw) = r.judge("region", [x, 0]).unwrap() else { panic!() };
            assert!(raw.data == nbt(x as i32, 0, fill), "chunk {x}");
        }
        assert_eq!(fs::read(&a).unwrap()[8192 + 4 * 4096..8192 + 6 * 4096], untouched);
        assert_eq!(fs::read(w.join("level.dat")).unwrap(), nbt(0, 0, 4));
        // Nothing has it: it is named, and the file is not touched.
        hurt(&a, 0, &[0, 0, 1, 1]);
        let (before, found) = (fs::read(&a).unwrap(), check(&w, &[], quiet).unwrap());
        assert_eq!(repair(&w, &found.bad, &[], &d.join("work"), quiet).unwrap(), found.bad);
        assert!(found.bad.len() == 1 && before == fs::read(&a).unwrap());
        fs::remove_dir_all(d).unwrap();
    }

    /// Set OVERGROVE_WORLDS to a folder of worlds. It reads them and changes nothing.
    #[test]
    #[ignore]
    fn real_worlds_are_whole() {
        for w in fs::read_dir(std::env::var("OVERGROVE_WORLDS").unwrap()).unwrap().flatten().filter(|w| w.path().join("level.dat").is_file()) {
            let t = std::time::Instant::now();
            let f = check(&w.path(), &[], &|_, _| true);
            println!("{:?} {:.1?} {:?}", w.file_name(), t.elapsed(), f.map(|f| (f.checked, f.bad.len(), f.bad.into_iter().take(3).collect::<Vec<_>>())));
        }
    }
}

//! Looks at mod jars for malware: the PC's antivirus (AMSI), and marks specific to Fractureiser.
//! Notes about what a mod can do never make it dangerous, since good mods do those things too.
//! Marks: https://github.com/fractureiser-investigation/fractureiser/blob/main/docs/tech.md
use crate::modrinth::{Kind, Place};
use overgrove_core::Loader;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Cursor, Read, Seek},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant, UNIX_EPOCH},
};
use windows::{
    Win32::System::{
        Antimalware::{AMSI_RESULT, AmsiInitialize, AmsiScanBuffer, AmsiUninitialize, HAMSICONTEXT},
        Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL},
    },
    core::{HSTRING, w},
};

/// Raise it when the marks change, so every jar is looked at again.
const RULES: u32 = 1;
const VIRUS: &str = "Your antivirus says it is malware";
const FRACTURE: &str = "It carries a known mark of Fractureiser malware";
const LARGE: &str = "Too large to check fully";
const BROKEN: &str = "Couldn't read inside this file";

/// Command servers and stage classes of Fractureiser. The servers are also looked for in strings built byte by byte.
const HOSTS: [&[u8]; 5] = [b"85.217.144.130", b"107.189.3.101", b"95.214.27.172", b"files-8ie.pages.dev", b"skyrage.de"];
const MARKS: [&[u8]; 5] = [b"dev/neko/nekoclient", b"dev/neko/nekoinjector", b"_d1385bd3c36f464882460aa4f0484c53", b"_f7dba6a3a72049a78a308a774a847180", b"_1685f49242dd46ef9c553d8af1a4e0bb"];
/// The stages and the infected files that were published.
const BAD: [&str; 12] = [
    "dc43c4685c3f47808ac207d1667cc1eb915b2d82",
    "52d08736543a240b0cbbbf2da03691ae525bb119",
    "6ec85c8112c25abe4a71998eb32480d266408863",
    "c2d0c87a1fe99e3c44a52c48d8bcf65a67b3e9a5",
    "e299bf5a025f5c3fff45d017c3c2f467fa599915",
    "33677ca0e4c565b1f34baa74a79c09a3b690bf41",
    "2db855a7f40c015f8c9ca7cbab69e1f1aafa210b",
    "284a4449e58868036b2bafdfb5a210fd0480ef4a",
    "0c6576bdc6d1b92d581c18f3a150905ad97fa080",
    "c55c3e9d6a4355f36b0710ab189d5131a290df26",
    "32536577d5bb074abd493ad98dc12ccc86f30172",
    "a4b6385d1140c111549d95eab25cb51922eefba2",
];
const NOTES: [(&[u8], &str); 5] = [
    (b"java/lang/ProcessBuilder", "Can start other programs"),
    (b"\x01\x00\x04exec", "Can start other programs"),
    (b"java/net/URLClassLoader", "Can load code from the internet"),
    (b"launcher_accounts", "Mentions the launcher's account files"),
    (b"Login Data", "Mentions browser password files"),
];

#[derive(Clone, Copy)]
struct Limits {
    unpacked: u64,
    entries: usize,
    entry: u64,
}
const LIMITS: Limits = Limits { unpacked: 200 << 20, entries: 20_000, entry: 64 << 20 };
/// Jars inside jars, this deep.
const DEEP: u32 = 3;
/// The antivirus takes a second or more for each MB of a jar, since it unpacks it itself.
/// So it is asked about files up to this size that Modrinth doesn't know, and before a game only for so long.
const ASK: u64 = 8 << 20;
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub struct Found {
    /// Why it is dangerous, or nothing.
    pub danger: String,
    pub notes: Vec<String>,
}
impl Found {
    fn note(&mut self, n: &str) {
        if !self.notes.iter().any(|x| x == n) {
            self.notes.push(n.into());
        }
    }
}

/// The antivirus of this PC. Without one, or when it fails, there is no opinion.
struct Av(HAMSICONTEXT);
impl Av {
    fn open() -> Option<Av> {
        unsafe { AmsiInitialize(w!("Overgrove")) }.ok().map(Av)
    }
    fn says(&self, bytes: &[u8], name: &str) -> bool {
        let Ok(len) = u32::try_from(bytes.len()) else { return false };
        malware(unsafe { AmsiScanBuffer(self.0, bytes.as_ptr().cast(), len, &HSTRING::from(name), None) })
    }
}
impl Drop for Av {
    fn drop(&mut self) {
        unsafe { AmsiUninitialize(self.0) }
    }
}
/// AmsiResultIsMalware, which is a macro in Windows' own headers.
fn malware(r: windows::core::Result<AMSI_RESULT>) -> bool {
    r.is_ok_and(|r| r.0 >= 32768)
}

fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}
fn has(all: &[u8], part: &[u8]) -> bool {
    all.windows(part.len()).any(|w| w[0] == part[0] && w == part)
}
/// A small number pushed by JVM bytecode, and how many bytes that took.
fn push(b: &[u8]) -> Option<(i32, usize)> {
    match *b {
        [op @ 2..=8, ..] => Some((op as i32 - 3, 1)),
        [0x10, v, ..] => Some((v as i8 as i32, 2)),
        [0x11, h, l, ..] => Some((i16::from_be_bytes([h, l]) as i32, 3)),
        _ => None,
    }
}
/// Fractureiser hides its strings as `new byte[]{..}`: dup, index, value, bastore. True when one of them names its server.
fn hidden_host(class: &[u8]) -> bool {
    let (mut at, mut word) = (0, vec![]);
    let names = |w: &[u8]| w.len() > 9 && HOSTS.iter().any(|h| has(w, h));
    while at < class.len() {
        let one = (class[at] == 0x59)
            .then(|| {
                let (i, a) = push(&class[at + 1..])?;
                let (v, b) = push(&class[at + 1 + a..])?;
                (class.get(at + 1 + a + b) == Some(&0x54)).then_some((i, v, a + b + 2))
            })
            .flatten();
        match one {
            Some((i, v, took)) => {
                if i as usize != word.len() {
                    if names(&word) {
                        return true;
                    }
                    word.clear();
                }
                if i as usize == word.len() {
                    word.push(v as u8);
                }
                at += took;
            }
            None => at += 1,
        }
    }
    names(&word)
}
/// Which of the patterns are in `all`, as bits, in one pass: there is a lot to get through.
fn search(all: &[u8], parts: &[&[u8]]) -> u32 {
    let mut first = [0u32; 256];
    for (n, p) in parts.iter().enumerate() {
        first[p[0] as usize] |= 1 << n;
    }
    let mut found = 0;
    for (at, b) in all.iter().enumerate() {
        let mut may = first[*b as usize] & !found;
        while may != 0 {
            let n = may.trailing_zeros() as usize;
            if all[at..].starts_with(parts[n]) {
                found |= 1 << n;
            }
            may &= may - 1;
        }
    }
    found
}
fn class(bytes: &[u8], out: &mut Found) {
    let marks = HOSTS.len() + MARKS.len();
    let all: [&[u8]; 15] = std::array::from_fn(|n| if n < HOSTS.len() { HOSTS[n] } else if n < marks { MARKS[n - HOSTS.len()] } else { NOTES[n - marks].0 });
    let found = search(bytes, &all);
    if found & ((1 << marks) - 1) != 0 || hidden_host(bytes) {
        out.danger = FRACTURE.into();
    }
    for (n, (_, words)) in NOTES.iter().enumerate() {
        if found & (1 << (marks + n)) != 0 {
            out.note(words);
        }
    }
}

struct Walk {
    left: Limits,
    /// Nested jars held in memory at this moment.
    held: u64,
    max: Limits,
    out: Found,
}
impl Walk {
    fn jar<R: Read + Seek>(&mut self, from: R, deep: u32) {
        let Ok(mut zip) = zip::ZipArchive::new(from) else { return self.out.note(BROKEN) };
        for n in 0..zip.len() {
            if self.left.entries == 0 {
                return self.out.note(LARGE);
            }
            self.left.entries -= 1;
            let mut bytes = vec![];
            let jar;
            {
                let Ok(f) = zip.by_index(n) else {
                    self.out.note(BROKEN);
                    continue;
                };
                let name = f.name().map(|n| n.to_ascii_lowercase()).unwrap_or_default();
                jar = name.ends_with(".jar");
                if !jar && !name.ends_with(".class") {
                    continue;
                }
                let most = self.max.entry.min(self.left.unpacked);
                // The size a zip states can be a lie, so what comes out is counted.
                let read = f.take(most + 1).read_to_end(&mut bytes);
                self.left.unpacked = self.left.unpacked.saturating_sub(bytes.len() as u64);
                if bytes.len() as u64 > most {
                    self.out.note(LARGE);
                    continue;
                }
                if read.is_err() {
                    self.out.note(BROKEN);
                    continue;
                }
            }
            if !jar {
                class(&bytes, &mut self.out);
                continue;
            }
            let size = bytes.len() as u64;
            if BAD.contains(&hex(&Sha1::digest(&bytes)).as_str()) {
                self.out.danger = FRACTURE.into();
            }
            if deep >= DEEP || self.held + size > self.max.entry {
                self.out.note(LARGE);
                continue;
            }
            self.held += size;
            self.jar(Cursor::new(bytes), deep + 1);
            self.held -= size;
        }
    }
}
fn look(file: &Path, sha1: &str, max: Limits, av: &dyn Fn(&[u8], &str) -> bool) -> Found {
    let mut walk = Walk { left: max, held: 0, max, out: Found::default() };
    // shortcut: larger files are left to Windows' own watch on files; ask about their classes if that misses things.
    if fs::metadata(file).is_ok_and(|m| m.len() <= ASK) && fs::read(file).is_ok_and(|b| av(&b, &file.file_name().unwrap_or_default().to_string_lossy())) {
        walk.out.danger = VIRUS.into();
    }
    match fs::File::open(file) {
        Ok(f) => walk.jar(std::io::BufReader::new(f), 0),
        Err(_) => walk.out.note(BROKEN),
    }
    if BAD.contains(&sha1) {
        walk.out.danger = FRACTURE.into();
    }
    walk.out
}

/// What is remembered in cache/scan.json.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Cache {
    rules: u32,
    /// Path to size, time of change and SHA-1.
    files: BTreeMap<String, (u64, u64, String)>,
    /// By SHA-1.
    found: BTreeMap<String, Found>,
    /// Dangerous files the player switched on anyway.
    allowed: BTreeSet<String>,
    /// Looked at before a game without the antivirus, which is asked in a later check.
    unasked: BTreeSet<String>,
}
static ONE: Mutex<()> = Mutex::new(());
fn stamp(file: &Path) -> Option<(u64, u64)> {
    let m = fs::metadata(file).ok()?;
    Some((m.len(), m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos() as u64))
}
impl Cache {
    fn load(at: &Path) -> Cache {
        fs::read(at).ok().and_then(|b| serde_json::from_slice::<Cache>(&b).ok()).filter(|c| c.rules == RULES).unwrap_or(Cache { rules: RULES, ..Default::default() })
    }
    fn save(&self, at: &Path) {
        let t = at.with_extension("tmp");
        let _ = fs::create_dir_all(at.parent().unwrap_or(at));
        if fs::write(&t, serde_json::to_vec(self).unwrap_or_default()).is_ok() {
            let _ = fs::rename(&t, at);
        }
    }
    // shortcut: a file with the same size and time counts as unchanged, so nothing is hashed twice; hash every time if that is ever abused.
    fn seen(&self, file: &Path) -> Option<&str> {
        let (size, time, sha1) = self.files.get(file.to_string_lossy().as_ref())?;
        (stamp(file) == Some((*size, *time)) && self.found.contains_key(sha1)).then_some(sha1.as_str())
    }
    /// True when the file had to be read. `named` is the SHA-1 Modrinth knows it by, if it does.
    fn check(&mut self, file: &Path, named: Option<&str>, max: Limits, av: &dyn Fn(&[u8], &str) -> bool) -> bool {
        if self.seen(file).is_some() {
            return false;
        }
        let (Some((size, time)), Some(sha1)) = (stamp(file), crate::net::sha1_of(file)) else { return false };
        if !self.found.contains_key(&sha1) {
            let ask = |b: &[u8], name: &str| named != Some(sha1.as_str()) && av(b, name);
            self.found.insert(sha1.clone(), look(file, &sha1, max, &ask));
        }
        self.files.insert(file.to_string_lossy().into_owned(), (size, time, sha1));
        true
    }
}

/// A mod of an instance, as it was looked at.
#[derive(Clone, Debug)]
pub struct Mark {
    pub sha1: String,
    pub found: Found,
}
#[derive(Default)]
pub struct Report {
    /// By the item's file.
    pub marks: BTreeMap<String, Mark>,
    /// Dangerous ones that were just switched off: title and reason.
    pub off: Vec<(String, String)>,
    /// Dangerous ones that couldn't be switched off.
    pub stuck: Vec<String>,
}

/// A game is starting or running, so background checks give way.
static PLAYING: AtomicBool = AtomicBool::new(false);
pub fn give_way(playing: bool) {
    PLAYING.store(playing, Relaxed);
}
pub fn lower_priority() {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}
fn cache_at(place: &Place) -> std::path::PathBuf {
    place.root().join("cache").join("scan.json")
}
/// Lets a dangerous file stay on, because the player asked twice.
pub fn allow(place: &Place, sha1: &str) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut c = Cache::load(&cache_at(place));
    c.allowed.insert(sha1.into());
    c.save(&cache_at(place));
}
/// Looks at the mods that are new or changed, and switches off those that are dangerous.
/// `before_play` doesn't give way, and `reading` is told when a file has to be read.
pub fn instance(place: &Place, before_play: bool, reading: &dyn Fn()) -> Report {
    let mut out = Report::default();
    // Horizon's mods are not jars.
    if place.lock.loader == Loader::Horizon {
        return out;
    }
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let at = cache_at(place);
    let mut c = Cache::load(&at);
    let av = std::cell::OnceCell::new();
    let (spent, skipped) = (Cell::new(Duration::ZERO), Cell::new(false));
    let av = |b: &[u8], name: &str| {
        if before_play && spent.get() >= PATIENCE {
            skipped.set(true);
            return false;
        }
        let start = Instant::now();
        let bad = av.get_or_init(Av::open).as_ref().is_some_and(|a| a.says(b, name));
        spent.set(spent.get() + start.elapsed());
        bad
    };
    let mut read = 0;
    for i in place.items().into_iter().filter(|i| i.kind == Kind::Mod) {
        if !before_play && PLAYING.load(Relaxed) {
            break;
        }
        let file = place.path(&i);
        if !before_play && c.seen(&file).is_some_and(|h| c.unasked.contains(h)) {
            let h = c.seen(&file).unwrap_or_default().to_string();
            c.unasked.remove(&h);
            c.found.remove(&h);
        }
        // our own built-in mod: nothing to look for
        if crate::net::sha1_of(&file).is_some_and(|h| h == *crate::client::SHA1) {
            out.marks.insert(i.file, Mark { sha1: crate::client::SHA1.clone(), found: Found::default() });
            continue;
        }
        if c.seen(&file).is_none() {
            reading();
        }
        if c.check(&file, Some(i.sha1.as_str()).filter(|_| !i.project.is_empty()), LIMITS, &av) {
            read += 1;
            if read % 20 == 0 {
                c.save(&at);
            }
        }
        let Some(sha1) = c.seen(&file).map(String::from) else { continue };
        let found = c.found[&sha1].clone();
        if !found.danger.is_empty() && !i.off && !c.allowed.contains(&sha1) {
            match place.toggle(&i) {
                Ok(()) => out.off.push((i.title.clone(), found.danger.clone())),
                Err(_) => out.stuck.push(i.title.clone()),
            }
        }
        if skipped.replace(false) && found.danger.is_empty() {
            c.unasked.insert(sha1.clone());
        }
        out.marks.insert(i.file, Mark { sha1, found });
    }
    if read > 0 {
        c.save(&at);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn jar(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        for (name, body) in entries {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(body).unwrap();
        }
        z.finish().unwrap().into_inner()
    }
    fn folder(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("overgrove-scan-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn seen(name: &str, bytes: &[u8], max: Limits) -> Found {
        let f = folder(name).join("a.jar");
        fs::write(&f, bytes).unwrap();
        look(&f, "", max, &|_, _| false)
    }

    #[test]
    fn clean_generic_and_marked() {
        assert_eq!(seen("clean", &jar(&[("a/B.class", b"hello")]), LIMITS), Found::default());
        let generic = seen("generic", &jar(&[("a/B.class", b"java/lang/ProcessBuilder \x01\x00\x04exec java/net/URLClassLoader")]), LIMITS);
        assert_eq!((generic.danger.as_str(), generic.notes.len()), ("", 2));
        let bad = jar(&[("a/B.class", b"x 85.217.144.130 x")]);
        assert_eq!(seen("marked", &bad, LIMITS).danger, FRACTURE);
        let two = jar(&[("META-INF/jars/in.jar", &jar(&[("META-INF/jarjar/deeper.jar", &bad)]))]);
        assert_eq!(seen("nested", &two, LIMITS).danger, FRACTURE);
    }
    #[test]
    fn a_host_built_byte_by_byte() {
        let mut code = vec![0xbc, 8];
        for (i, b) in b"85.217.144.130".iter().enumerate() {
            code.extend([0x59, 0x10, i as u8, 0x10, *b, 0x54]);
        }
        assert!(hidden_host(&code));
        code[6] = b'9';
        assert!(!hidden_host(&code[..20]));
    }
    #[test]
    fn limits_and_broken() {
        let many = jar(&[("a.class", b"12345678"), ("b.class", b"12345678")]);
        for max in [Limits { entries: 1, ..LIMITS }, Limits { entry: 4, ..LIMITS }, Limits { unpacked: 10, ..LIMITS }] {
            assert_eq!(seen("limits", &many, max).notes, [LARGE]);
        }
        let mut deep = jar(&[("a.class", b"x")]);
        for _ in 0..=DEEP {
            deep = jar(&[("in.jar", &deep)]);
        }
        assert_eq!(seen("deep", &deep, LIMITS).notes, [LARGE]);
        assert_eq!(seen("broken", b"not a zip", LIMITS).notes, [BROKEN]);
    }
    #[test]
    fn remembered_by_hash_and_rules() {
        let d = folder("cache");
        let (a, b, at) = (d.join("a.jar"), d.join("b.jar"), d.join("scan.json"));
        fs::write(&a, jar(&[("a.class", b"x")])).unwrap();
        fs::copy(&a, &b).unwrap();
        let looked = std::cell::Cell::new(0);
        let av = |_: &[u8], _: &str| {
            looked.set(looked.get() + 1);
            false
        };
        let mut c = Cache::load(&at);
        assert!(c.check(&a, None, LIMITS, &av) && c.check(&b, None, LIMITS, &av) && !c.check(&a, None, LIMITS, &av));
        assert_eq!(looked.get(), 1);
        c.save(&at);
        assert!(Cache::load(&at).seen(&a).is_some());
        c.rules += 1;
        c.save(&at);
        assert!(Cache::load(&at).seen(&a).is_none());
    }
    #[test]
    fn switched_off_until_allowed() {
        let d = folder("off");
        let place = Place { game: d.join("game"), list: d.join("instances/x/content.json"), lock: crate::modrinth::Lock { mc: "1.21".into(), loader: Loader::Fabric } };
        fs::create_dir_all(d.join("game/mods")).unwrap();
        let on = d.join("game/mods/a.jar");
        fs::write(&on, jar(&[("a.class", b"dev/neko/nekoclient")])).unwrap();
        let r = instance(&place, true, &|| {});
        assert!(r.off.len() == 1 && !on.exists() && d.join("game/mods/a.jar.disabled").exists());
        allow(&place, &r.marks["mods/a.jar"].sha1);
        fs::rename(d.join("game/mods/a.jar.disabled"), &on).unwrap();
        assert!(instance(&place, true, &|| {}).off.is_empty() && on.exists());
    }
    #[test]
    fn the_antivirus_without_an_answer_has_no_opinion() {
        assert!(!malware(Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))));
        assert!(!Av::open().is_some_and(|a| a.says(b"just some words", "words.txt")));
    }
    /// OVERGROVE_SCAN_DIR=<folder holding a copy of a mods folder, named mods> cargo test real_folder -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_folder() {
        let Ok(dir) = std::env::var("OVERGROVE_SCAN_DIR") else { return };
        let d = folder("real");
        let place = Place { game: dir.into(), list: d.join("instances/x/content.json"), lock: crate::modrinth::Lock { mc: "1.21".into(), loader: Loader::Fabric } };
        for _ in 0..2 {
            let start = Instant::now();
            let r = instance(&place, true, &|| {});
            println!("real: {} jars, {} switched off, {} with notes, {:.1} s", r.marks.len(), r.off.len(), r.marks.values().filter(|m| !m.found.notes.is_empty()).count(), start.elapsed().as_secs_f32());
        }
    }
}

//! A world that friends host in turns, kept in a folder all of them have: OneDrive, Google Drive, Dropbox or a network drive.
//! Overgrove only reads and writes files there. Each turn is a new file and nobody writes another's, so a slow cloud
//! program can't mix two worlds up: two turns from the same world are both kept, and the players choose.
use crate::lang::tf;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering::Relaxed},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub type Tick<'a> = &'a (dyn Fn(&str, f32) -> bool + Sync);
/// How long a host may be silent before others may take the world.
const SILENT: u64 = 30 * 60;
/// A host says it is still there this often.
pub const BEAT: Duration = Duration::from_secs(5 * 60);
/// For the cloud program to bring along that someone else pressed at the same moment.
pub const SETTLE: u32 = 15;
/// Turns that stay in the folder.
const KEEP: usize = 5;
const PREFIX: &str = "Overgrove world - ";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub id: String,
    pub n: u32,
    /// The turns this one came from: one, or several when the players chose between them.
    pub parents: Vec<String>,
    pub pc: String,
    pub who: String,
    pub when: u64,
    pub name: String,
    pub mc: String,
    pub loader: String,
    pub file: String,
    pub sha256: String,
    pub size: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Host {
    pub pc: String,
    pub who: String,
    pub on: bool,
    pub since: u64,
    pub beat: u64,
    /// The last turn this PC put here.
    pub turn: String,
}
/// This PC's side of a shared world.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mine {
    pub folder: PathBuf,
    pub instance: String,
    pub save: String,
    /// The turn the save here came from or became.
    pub have: String,
    /// It is this PC's turn.
    pub out: bool,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Book {
    pub pc: String,
    pub worlds: Vec<Mine>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// The folder isn't there, or has no world in it.
    Gone,
    /// Part of the newest turn is still on its way.
    Arriving,
    Mine,
    Taken { who: String, since: u64, silent: bool },
    Split(Vec<Turn>),
    Free(Turn),
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
/// Only has to be different from every other one.
fn fresh() -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    let seed = format!("{:?} {} {} {:?}", SystemTime::now(), std::process::id(), N.fetch_add(1, Relaxed), std::env::var_os("COMPUTERNAME"));
    Sha1::digest(seed.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

impl Book {
    fn at(root: &Path) -> PathBuf {
        root.join("shared.json")
    }
    pub fn load(root: &Path) -> Book {
        let mut b: Book = fs::read(Self::at(root)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if b.pc.is_empty() {
            b.pc = fresh();
        }
        b
    }
    pub fn save(&self, root: &Path) -> Result<(), String> {
        put(&Self::at(root), &serde_json::to_vec_pretty(self).unwrap_or_default())
    }
    pub fn of(&self, instance: &str, save: &str) -> Option<&Mine> {
        self.worlds.iter().find(|w| w.instance == instance && w.save == save)
    }
}

/* ---------- the folder ---------- */

fn put(to: &Path, bytes: &[u8]) -> Result<(), String> {
    let part = PathBuf::from(format!("{}.part", to.display()));
    fs::write(&part, bytes).and_then(|()| fs::rename(&part, to)).map_err(|e| tf!("Couldn't write {0}: {1}", to.display(), e))
}
fn put_json(to: &Path, v: &impl Serialize) -> Result<(), String> {
    put(to, &serde_json::to_vec_pretty(v).unwrap_or_default())
}

fn plain(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
/// What friends wrote is checked before it is used: their names are shown, and their file names opened.
fn tidy_words(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(60).collect();
    if s.trim().is_empty() { "A player".into() } else { s.trim().into() }
}
fn all<T: DeserializeOwned>(folder: &Path, start: &str) -> Vec<(String, T)> {
    let small = |p: &Path| p.metadata().is_ok_and(|m| m.len() < 16 << 10);
    fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| {
        let name = e.file_name().into_string().ok()?;
        (name.starts_with(start) && name.ends_with(".json") && small(&e.path())).then_some(())?;
        Some((name, serde_json::from_slice(&fs::read(e.path()).ok()?).ok()?))
    }).collect()
}
fn file_of(n: u32, id: &str) -> String {
    format!("turn-{n:04}-{id}")
}
pub fn turns(folder: &Path) -> Vec<Turn> {
    let mut t: Vec<Turn> = all::<Turn>(folder, "turn-").into_iter().filter_map(|(name, mut t)| {
        let whole = plain(&t.id) && t.parents.len() < 20 && t.parents.iter().all(|p| plain(p)) && name == format!("{}.json", file_of(t.n, &t.id));
        let zip = t.file.strip_prefix("turn-").and_then(|f| f.strip_suffix(".zip")).is_some_and(|f| f.len() < 40 && f.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'));
        (t.who, t.name) = (tidy_words(&t.who), tidy_words(&t.name));
        (whole && zip && t.mc.len() < 40 && t.n < 1_000_000).then_some(t)
    }).collect();
    t.sort_by(|a, b| b.n.cmp(&a.n).then(a.id.cmp(&b.id)));
    t
}
fn hosts(folder: &Path) -> Vec<Host> {
    // A cloud program names a clashing copy differently; such a copy is nobody's word.
    all::<Host>(folder, "host-").into_iter().filter(|(name, h)| plain(&h.pc) && *name == format!("host-{}.json", h.pc)).map(|(_, mut h)| {
        h.who = tidy_words(&h.who);
        h
    }).collect()
}
/// The turns nobody went on from. More than one means two played at the same time.
fn heads(turns: &[Turn]) -> Vec<Turn> {
    let old: HashSet<&str> = turns.iter().flat_map(|t| t.parents.iter().map(String::as_str)).collect();
    turns.iter().filter(|t| !old.contains(t.id.as_str())).cloned().collect()
}

pub fn state(folder: &Path, pc: &str, out: bool) -> State {
    let (turns, hosts, now) = (turns(folder), hosts(folder), now());
    let silent = |h: &Host| h.beat.abs_diff(now) > SILENT;
    if turns.is_empty() {
        return State::Gone;
    }
    let others = || hosts.iter().filter(|h| h.pc != pc && h.on);
    let taken = |h: &Host| State::Taken { who: h.who.clone(), since: h.since, silent: silent(h) };
    // Held by this PC: that someone else pressed later doesn't change it.
    if out {
        return State::Mine;
    }
    if let Some(h) = others().filter(|h| !silent(h)).min_by_key(|h| (h.since, h.pc.clone())) {
        return taken(h);
    }
    let mut ends = heads(&turns);
    if ends.len() > 1 {
        return State::Split(ends);
    }
    // Someone gave back a turn that isn't here yet.
    let newest = turns[0].n;
    let missing = |h: &Host| !h.turn.is_empty() && !h.on && !turns.iter().any(|t| t.id == h.turn) && !turns.iter().any(|t| t.pc == h.pc && t.n >= newest) && h.beat > turns[0].when && !silent(h);
    if hosts.iter().any(|h| h.pc != pc && missing(h)) || !ends.iter().all(|t| folder.join(&t.file).metadata().is_ok_and(|m| m.len() == t.size)) {
        return State::Arriving;
    }
    // Someone went on since without them.
    if let Some(h) = others().find(|h| h.beat >= ends[0].when) {
        return taken(h);
    }
    ends.pop().map_or(State::Gone, State::Free)
}

/* ---------- taking turns ---------- */

/// Who plays here, as others see it.
pub struct Me<'a> {
    pub pc: &'a str,
    pub who: &'a str,
}
fn host_file(folder: &Path, pc: &str) -> PathBuf {
    folder.join(format!("host-{pc}.json"))
}
fn said(folder: &Path, me: &Me) -> Host {
    hosts(folder).into_iter().find(|h| h.pc == me.pc).unwrap_or(Host { pc: me.pc.into(), who: me.who.into(), on: false, since: 0, beat: 0, turn: String::new() })
}
fn say(folder: &Path, me: &Me, on: bool, turn: Option<String>) -> Result<Host, String> {
    let old = said(folder, me);
    let t = now();
    let h = Host { who: me.who.into(), on, since: if on && old.on { old.since } else { t }, beat: t, turn: turn.unwrap_or(old.turn), pc: old.pc };
    put_json(&host_file(folder, me.pc), &h).map(|()| h)
}
pub fn beat(folder: &Path, me: &Me) -> Result<(), String> {
    say(folder, me, true, None).map(drop)
}

/// Makes this PC the host and returns the turn to play from. `over` takes it from a host who has gone silent.
pub fn take(folder: &Path, me: &Me, over: bool, settle: u32, tick: Tick) -> Result<Turn, String> {
    let free = || match state(folder, me.pc, false) {
        State::Free(t) => Ok(t),
        State::Taken { silent: true, .. } if over => heads(&turns(folder)).pop().ok_or_else(String::new),
        State::Taken { who, .. } => Err(tf!("{0} is hosting this world now.", who)),
        State::Arriving => Err("The newest turn is still on its way. Let your cloud program finish, then try again.".into()),
        State::Split(_) => Err("Two players had this world at the same time. Choose which one goes on.".into()),
        _ => Err("The shared folder isn't there. Check that your cloud program is running.".into()),
    };
    free()?;
    let mine = say(folder, me, true, None)?;
    let done = (|| {
        for s in 0..settle {
            if !tick("Telling your friends that it is your turn", s as f32 / settle as f32 * 0.3) {
                return Err(crate::net::CANCELLED.to_string());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        // Whoever pressed first keeps it.
        if let Some(h) = hosts(folder).into_iter().find(|h| h.pc != me.pc && h.on && h.beat.abs_diff(now()) <= SILENT && (h.since, &h.pc) < (mine.since, &mine.pc)) {
            return Err(tf!("{0} was a moment faster and is hosting this world now.", h.who));
        }
        // Another's later press must not count against this one, so only the turns are looked at again.
        let mut ends = heads(&turns(folder));
        let t = ends.pop().filter(|_| ends.is_empty()).ok_or("Two players had this world at the same time. Choose which one goes on.")?;
        tick("Checking the newest turn", 0.35);
        if overgrove_core::sha256_of(&folder.join(&t.file)).as_deref() != Some(t.sha256.as_str()) {
            return Err("The newest turn is still on its way. Let your cloud program finish, then try again.".into());
        }
        Ok(t)
    })();
    if done.is_err() {
        let _ = say(folder, me, false, None);
    }
    done
}
pub fn let_go(folder: &Path, me: &Me) -> Result<(), String> {
    say(folder, me, false, None).map(drop)
}

/// What a turn says about its world.
pub struct About<'a> {
    pub name: &'a str,
    pub mc: &'a str,
    pub loader: &'a str,
}
/// Puts `zip` in the folder as the next turn, and lets the world go. Nothing that is there changes.
pub fn give(folder: &Path, me: &Me, have: &str, about: &About, zip: &Path, tick: Tick) -> Result<Turn, String> {
    if !folder.is_dir() {
        return Err("The shared folder isn't there. Check that your cloud program is running.".into());
    }
    let unreadable = || String::from("The packed world could not be read.");
    let (id, n) = (fresh(), turns(folder).first().map_or(1, |t| t.n + 1));
    let t = Turn {
        file: format!("{}.zip", file_of(n, &id)), parents: if have.is_empty() { vec![] } else { vec![have.into()] }, pc: me.pc.into(), who: tidy_words(me.who), when: now(),
        name: about.name.into(), mc: about.mc.into(), loader: about.loader.into(), sha256: overgrove_core::sha256_of(zip).ok_or_else(unreadable)?, size: zip.metadata().map_err(|_| unreadable())?.len(), id, n,
    };
    tick("Putting the world in the shared folder", 0.8);
    let (to, part) = (folder.join(&t.file), folder.join(format!("{}.part", t.file)));
    let copied = fs::copy(zip, &part).and_then(|_| fs::File::options().write(true).open(&part)?.sync_all()).and_then(|()| fs::rename(&part, &to));
    if let Err(e) = copied {
        let _ = fs::remove_file(&part);
        return Err(tf!("Couldn't write {0}: {1}", to.display(), e));
    }
    put_json(&folder.join(format!("{}.json", file_of(t.n, &t.id))), &t)?;
    say(folder, me, false, Some(t.id.clone()))?;
    sweep(folder, me.pc);
    Ok(t)
}
/// Goes on from `chosen`. The others stay in the folder as older turns.
pub fn choose(folder: &Path, me: &Me, chosen: &Turn) -> Result<Turn, String> {
    let all = turns(folder);
    let t = Turn { id: fresh(), n: all.first().map_or(1, |t| t.n + 1), parents: heads(&all).into_iter().map(|t| t.id).collect(), pc: me.pc.into(), ..chosen.clone() };
    put_json(&folder.join(format!("{}.json", file_of(t.n, &t.id))), &t).map(|()| t)
}
/// Removes this PC's own turns beyond the newest ones. Others' files are theirs to remove.
fn sweep(folder: &Path, pc: &str) {
    let all = turns(folder);
    let ends: HashSet<String> = heads(&all).into_iter().map(|t| t.id).collect();
    let (keep, old): (Vec<_>, Vec<_>) = all.into_iter().enumerate().partition(|(k, t)| *k < KEEP || ends.contains(&t.id) || t.pc != pc);
    let used: HashSet<&str> = keep.iter().map(|(_, t)| t.file.as_str()).collect();
    for (_, t) in &old {
        if fs::remove_file(folder.join(format!("{}.json", file_of(t.n, &t.id)))).is_ok() && !used.contains(t.file.as_str()) {
            let _ = fs::remove_file(folder.join(&t.file));
        }
    }
}

/// A new folder for this world inside the one the player chose.
pub fn make(inside: &Path, name: &str) -> Result<PathBuf, String> {
    let name: String = name.chars().filter(|c| c.is_alphanumeric() || " -_'".contains(*c)).take(50).collect();
    let name = if name.trim().is_empty() { "World" } else { name.trim() };
    let to = (1..).map(|n| inside.join(if n == 1 { format!("{PREFIX}{name}") } else { format!("{PREFIX}{name} ({n})") })).find(|p| !p.exists()).unwrap_or_default();
    fs::create_dir_all(&to).map_err(|e| tf!("Couldn't write {0}: {1}", to.display(), e))?;
    Ok(to)
}
/// The shared world in this folder, or the only one right inside it.
pub fn find(at: &Path) -> Option<PathBuf> {
    if !turns(at).is_empty() {
        return Some(at.into());
    }
    let mut inside = fs::read_dir(at).ok()?.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(PREFIX)) && !turns(p).is_empty());
    inside.next().filter(|_| inside.next().is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUIET: Tick = &|_, _| true;
    const ABOUT: About = About { name: "Home", mc: "26.4.1", loader: "Fabric" };

    #[test]
    fn one_host_at_a_time_and_no_turn_is_lost() {
        let d = std::env::temp_dir().join(format!("overgrove-shared-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let (pa, pb) = (fresh(), fresh());
        let (a, b) = (Me { pc: &pa, who: "Alex" }, Me { pc: &pb, who: "Sam\u{202e}" });
        let zip = |s: &str| {
            fs::write(d.join("w.zip"), s).unwrap();
            d.join("w.zip")
        };
        let f = make(&d, "Ho/me").unwrap();
        assert_eq!(state(&f, &pa, false), State::Gone);
        let one = give(&f, &a, "", &ABOUT, &zip("one"), QUIET).unwrap();
        assert_eq!((state(&f, &pb, false), find(&d)), (State::Free(one.clone()), Some(f.clone())));
        // Sam plays; Alex can't.
        assert_eq!(take(&f, &b, false, 0, QUIET).unwrap(), one);
        assert!(matches!(state(&f, &pa, false), State::Taken { who, silent: false, .. } if who == "Sam"));
        assert!(take(&f, &a, false, 0, QUIET).is_err() && take(&f, &a, true, 0, QUIET).is_err());
        let two = give(&f, &b, &one.id, &ABOUT, &zip("two"), QUIET).unwrap();
        assert_eq!(state(&f, &pa, false), State::Free(two.clone()));
        // Not all of it is here yet, or it is damaged.
        fs::write(f.join(&two.file), "tw").unwrap();
        assert_eq!(state(&f, &pa, false), State::Arriving);
        fs::write(f.join(&two.file), "twx").unwrap();
        assert!(take(&f, &a, false, 0, QUIET).is_err());
        assert!(!said(&f, &a).on, "a failed try doesn't keep others out");
        fs::write(f.join(&two.file), "two").unwrap();
        // Both press before they hear of each other: the first keeps it.
        put_json(&host_file(&f, &pa), &Host { pc: pa.clone(), who: "Alex".into(), on: false, since: 0, beat: 0, turn: String::new() }).unwrap();
        let early = Host { pc: pb.clone(), who: "Sam".into(), on: true, since: now() - 5, beat: now(), turn: two.id.clone() };
        let press: Tick = &|_, _| {
            put_json(&host_file(&f, &pb), &early).unwrap();
            true
        };
        assert!(take(&f, &a, false, 1, press).unwrap_err().contains("faster"));
        // Sam's PC died: after a while Alex may go on, if they say so.
        let two = Turn { when: 5, ..two };
        put_json(&f.join(format!("{}.json", file_of(2, &two.id))), &two).unwrap();
        put_json(&host_file(&f, &pb), &Host { beat: now() - SILENT - 9, ..early.clone() }).unwrap();
        assert!(matches!(state(&f, &pa, false), State::Taken { silent: true, .. }));
        assert!(take(&f, &a, false, 0, QUIET).is_err());
        assert_eq!(take(&f, &a, true, 0, QUIET).unwrap(), two);
        let three = give(&f, &a, &two.id, &ABOUT, &zip("three"), QUIET).unwrap();
        assert_eq!(state(&f, &fresh(), false), State::Free(three.clone()), "someone went on without the silent one");
        // And then Sam gives theirs back after all: both are there, and one is chosen.
        let other = give(&f, &b, &two.id, &ABOUT, &zip("other"), QUIET).unwrap();
        let State::Split(both) = state(&f, &pa, false) else { panic!() };
        assert!(both.len() == 2 && both.contains(&three) && both.contains(&other));
        let four = choose(&f, &a, &other).unwrap();
        assert_eq!(state(&f, &pb, false), State::Free(four.clone()));
        assert_eq!(fs::read_to_string(f.join(&take(&f, &b, false, 0, QUIET).unwrap().file)).unwrap(), "other");
        // Old turns go, but only one's own.
        let mut have = four.id;
        for n in 0..7 {
            have = give(&f, &b, &have, &ABOUT, &zip(&n.to_string()), QUIET).unwrap().id;
        }
        let left = turns(&f);
        assert!(left.len() == KEEP + left[KEEP..].len() && left[KEEP..].iter().all(|t| t.pc == pa) && left[0].id == have);
        assert!(left.iter().all(|t| f.join(&t.file).is_file()));
        // What others write can't point outside the folder.
        let sly = Turn { file: "turn-..\\..\\x.zip".into(), n: 99, ..one };
        put_json(&f.join(format!("{}.json", file_of(99, &sly.id))), &sly).unwrap();
        assert!(turns(&f).iter().all(|t| t.n < 99));
        fs::remove_dir_all(d).unwrap();
    }
}

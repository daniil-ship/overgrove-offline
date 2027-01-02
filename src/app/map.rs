//! A world seen from above, and taking a square of it as the instance's island.
//! Everything here lives only while the map is open.
use crate::lang::tf;
use super::*;
use crate::saves::{self, Dim, Level, PX, SIDE};
use crate::world::IslandFile;
use std::{collections::{HashMap, HashSet}, fs, path::Path, sync::{Arc, Condvar, Mutex}};

type At = (Dim, i32, i32);
// shortcut: the cache under cache/maps is never pruned (tens of KB per explored area), add a size limit if it grows large.
/// Raised when tiles are drawn differently, so old ones are drawn again.
const LOOK: &str = "v2";
const ZOOM: [f32; 2] = [0.75, 12.0];

/// Where the island was taken from, so it can be taken again.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct From {
    world: String,
    dim: usize,
    x: i32,
    z: i32,
    /// Of the island as it was written, to notice the player's own changes.
    made: u64,
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}
fn note(root: &Path, id: &str, name: &str) -> PathBuf {
    island::island_path(root, id).with_file_name(name)
}
fn read_from(root: &Path, id: &str) -> Option<From> {
    serde_json::from_slice(&fs::read(note(root, id, "island.from.json")).ok()?).ok()
}
fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let part = path.with_extension("part");
    fs::create_dir_all(path.parent().unwrap_or(path)).and_then(|_| fs::write(&part, bytes)).and_then(|_| fs::rename(&part, path)).map_err(|e| tf!("Could not save the island: {0}. Check that the disk has room.", e))
}
/// Changes made by hand to an island from a world are set aside before anything replaces it.
fn keep_changes(root: &Path, id: &str, from: &From) -> Result<bool, String> {
    let Ok(now) = fs::read(island::island_path(root, id)) else { return Ok(false) };
    if fnv(&now) == from.made {
        return Ok(false);
    }
    // Changes from an earlier time stay too.
    let to = (1..).map(|n| note(root, id, &if n == 1 { "island.edited.json".to_string() } else { format!("island.edited-{n}.json") })).find(|p| !p.exists());
    write_whole(&to.unwrap_or_default(), &now)?;
    Ok(true)
}
/// Saves a world's square as the island. The island the player had is kept the first time. True if hand changes were set aside.
fn put_island(root: &Path, id: &str, file: &IslandFile, mut from: From) -> Result<bool, String> {
    let had = read_from(root, id);
    let changed = match &had {
        Some(f) => keep_changes(root, id, f)?,
        None => {
            // An island that can't be read is never replaced.
            let old = match fs::read(island::island_path(root, id)) {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
                Err(e) => return Err(tf!("Your island could not be read, so it stays: {0}", e)),
            };
            write_whole(&note(root, id, "island.before.json"), &old)?;
            false
        }
    };
    island::save_island(root, id, file)?;
    from.made = fnv(&fs::read(island::island_path(root, id)).map_err(|e| e.to_string())?);
    write_whole(&note(root, id, "island.from.json"), &serde_json::to_vec(&from).map_err(|e| e.to_string())?)?;
    Ok(changed)
}
/// Back to the island the player had before the first one from a world.
fn take_back(root: &Path, id: &str) -> Result<bool, String> {
    let from = read_from(root, id).ok_or("This island did not come from a world.")?;
    let before = note(root, id, "island.before.json");
    let old = fs::read(&before).map_err(|_| "Your old island could not be found, so this one stays.")?;
    let changed = keep_changes(root, id, &from)?;
    let now = island::island_path(root, id);
    if old.is_empty() {
        fs::remove_file(&now).map_err(|e| tf!("Could not bring your island back: {0}", e))?;
    } else {
        write_whole(&now, &old)?;
    }
    let _ = fs::remove_file(note(root, id, "island.from.json"));
    Ok(changed)
}

/// A tile from the cache, or drawn and cached. The cache is the launcher's own; the world is only read.
fn cached_tile(region: &Path, cache: &Path, (dim, tx, tz): At, colours: &mut saves::Colours) -> Option<tex::Image> {
    let stamp = saves::stamp(region, tx, tz)?;
    let file = cache.join(format!("{}-{tx}.{tz}", dim as u8));
    if let Ok(b) = fs::read(&file) {
        if b.get(..16) == Some(&stamp) {
            return tex::decode(&b[16..]).filter(|i| i.w == PX as u32 && i.h == PX as u32);
        }
    }
    let image = saves::tile(region, dim, tx, tz, colours);
    let mut out = stamp.to_vec();
    if let Some(i) = &image {
        out.extend(tex::encode(i));
    }
    // A cache that can't be written only means drawing again next time.
    let _ = write_whole(&file, &out);
    image
}

#[derive(Default)]
struct Queue {
    /// The nearest is last.
    want: Vec<At>,
    busy: HashSet<At>,
    done: Vec<(At, Option<tex::Image>)>,
    closed: bool,
}
type Work = Arc<(Mutex<Queue>, Condvar)>;

pub struct Map {
    of: String,
    folder: String,
    level: Option<Level>,
    dim: Dim,
    centre: [f32; 2],
    zoom: f32,
    /// Where the drag began and what the centre was then.
    drag: Option<([f32; 2], [f32; 2])>,
    placing: bool,
    from: Option<From>,
    tiles: HashMap<At, Option<tex::Image>>,
    work: Work,
    opened: Instant,
    first: bool,
    closing: bool,
    /// A button a test script wants pressed.
    press: Option<String>,
}
impl Drop for Map {
    fn drop(&mut self) {
        let mut q = self.work.0.lock().unwrap_or_else(|e| e.into_inner());
        q.closed = true;
        q.want.clear();
        q.done.clear();
        self.work.1.notify_all();
    }
}

fn key(of: &str, (dim, tx, tz): At) -> String {
    format!("map {of} {} {tx} {tz}", dim as u8)
}

fn draw_tiles(work: Work, world: PathBuf, cache: PathBuf) {
    let mut colours = saves::Colours::new();
    let regions = Dim::ALL.map(|d| d.regions(&world));
    loop {
        let at = {
            let mut q = work.0.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if q.closed {
                    return;
                }
                if let Some(at) = q.want.pop() {
                    q.busy.insert(at);
                    break at;
                }
                q = work.1.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let image = cached_tile(&regions[at.0 as usize], &cache, at, &mut colours);
        let mut q = work.0.lock().unwrap_or_else(|e| e.into_inner());
        q.busy.remove(&at);
        if !q.closed {
            q.done.push((at, image));
        }
    }
}

impl App {
    /// Opens the map of one of the chosen instance's worlds.
    pub fn open_map(&mut self, folder: &str) {
        let Some(i) = self.current().cloned() else { return };
        let world = self.store.game_dir(&i.id).join("saves").join(folder);
        if !world.is_dir() {
            self.say("That world is not there any more.");
            return;
        }
        saves::set_textures(&self.tex_dir);
        let cache = self.store.root.join("cache/maps").join(LOOK).join(format!("{:016x}", fnv(world.to_string_lossy().as_bytes())));
        let work: Work = Default::default();
        for _ in 0..2 {
            let (work, world, cache) = (work.clone(), world.clone(), cache.clone());
            std::thread::spawn(move || draw_tiles(work, world, cache));
        }
        let (from, read) = (read_from(&self.store.root, &i.id), world.clone());
        self.map = Some(Box::new(Map { of: i.id, folder: folder.into(), level: None, dim: Dim::Overworld, centre: [0.0; 2], zoom: 2.0, drag: None, placing: false, from, tiles: HashMap::new(), work, opened: Instant::now(), first: false, closing: false, press: None }));
        self.later(move || saves::level(&read), |a, level| {
            let Some(m) = &mut a.map else { return };
            if let Some((dim, p)) = level.player.or(level.spawn) {
                (m.dim, m.centre) = (dim, [p[0] as f32, p[2] as f32]);
            }
            m.level = Some(level);
        });
    }

    pub(super) fn map_press(&mut self, words: &str) {
        if let Some(m) = &mut self.map {
            m.press = Some(words.into());
        }
    }

    fn make_island(&mut self, of: String, from: From) {
        let Some(i) = self.store.instances.iter().find(|i| i.id == of) else { return };
        let biome = if i.biome.is_empty() { "forest".to_string() } else { i.biome.clone() };
        let world = self.store.game_dir(&of).join("saves").join(&from.world);
        let tex = self.tex_dir.clone();
        self.say("Making your island");
        let dim = Dim::ALL[from.dim % 3];
        let (x, z) = (from.x, from.z);
        self.later(move || saves::island(&world, dim, x, z, &biome, &tex), move |a, made| {
            match made.and_then(|file| put_island(&a.store.root, &of, &file, from)) {
                Ok(changed) => a.island_changed(&of, if changed { "Your island is ready. Your own changes to the last one are kept in the instance's folder." } else { "Your island is ready." }),
                Err(e) => a.say(e),
            }
        });
    }
    fn island_changed(&mut self, of: &str, words: &str) {
        // Read again from the disk before the next picture.
        self.custom_islands.remove(of);
        self.scene.set_spawn(None);
        if let Some(m) = &mut self.map {
            m.closing = true;
        }
        if self.store.settings.selected == of {
            self.go(Page::Home);
        }
        self.say(words);
    }
    /// "Refresh from world": the same square as it is now.
    pub(super) fn island_refresh(&mut self, of: &str) {
        match read_from(&self.store.root, of) {
            Some(from) => self.make_island(of.to_string(), from),
            None => self.say("This island did not come from a world."),
        }
    }
    /// "Back to my old island".
    pub(super) fn island_back(&mut self, of: &str) {
        match take_back(&self.store.root, of) {
            Ok(changed) => self.island_changed(of, if changed { "Your old island is back. Your changes to the other one are kept in the instance's folder." } else { "Your old island is back." }),
            Err(e) => self.say(e),
        }
    }

    pub(super) fn map_ui(&mut self, u: &mut Ui) {
        let Some(mut m) = self.map.take() else { return };
        if m.closing || m.of != self.store.settings.selected {
            m.tiles.keys().for_each(|&at| u.forget_image(&key(&m.of, at)));
            return;
        }
        let t = u.theme;
        let [w, h] = u.size;
        (u.alpha, u.live) = (1.0, true);
        u.fill(r(0.0, 0.0, w, h), 0.0, t.sunk[..3].iter().copied().chain([1.0]).collect::<Vec<_>>().try_into().unwrap());

        if u.keys.contains(&Key::Escape) {
            if m.placing { m.placing = false } else { m.closing = true }
        }
        let step = 80.0 / m.zoom;
        for k in u.keys.clone() {
            match k {
                Key::Left | Key::Char('a') => m.centre[0] -= step,
                Key::Right | Key::Char('d') => m.centre[0] += step,
                Key::Char('w') => m.centre[1] -= step,
                Key::Char('s') => m.centre[1] += step,
                Key::Char('+' | '=') => m.zoom *= 1.5,
                Key::Char('-') => m.zoom /= 1.5,
                _ => {}
            }
        }
        m.zoom = m.zoom.clamp(ZOOM[0], ZOOM[1]);
        let mid = [w / 2.0, h / 2.0];
        let block_at = |m: &Map, p: [f32; 2]| [m.centre[0] + (p[0] - mid[0]) / m.zoom, m.centre[1] + (p[1] - mid[1]) / m.zoom];
        let screen = |m: &Map, b: [f32; 2]| [mid[0] + (b[0] - m.centre[0]) * m.zoom, mid[1] + (b[1] - m.centre[1]) * m.zoom];

        // What is in view, nearest the middle first.
        let span = PX as f32;
        let (a, b) = (block_at(&m, [0.0, 0.0]), block_at(&m, [w, h]));
        let mut seen: Vec<At> = vec![];
        if m.level.is_some() {
            for tz in (a[1] / span).floor() as i32..=(b[1] / span).floor() as i32 {
                for tx in (a[0] / span).floor() as i32..=(b[0] / span).floor() as i32 {
                    seen.push((m.dim, tx, tz));
                }
            }
        }
        let far = |m: &Map, at: &At| {
            let d = [(at.1 as f32 + 0.5) * span - m.centre[0], (at.2 as f32 + 0.5) * span - m.centre[1]];
            if at.0 == m.dim { (d[0] * d[0] + d[1] * d[1]) as i64 } else { i64::MAX }
        };
        {
            let mut q = m.work.0.lock().unwrap_or_else(|e| e.into_inner());
            for (at, image) in std::mem::take(&mut q.done) {
                m.tiles.insert(at, image);
            }
            let mut want: Vec<At> = seen.iter().filter(|at| !m.tiles.contains_key(at) && !q.busy.contains(at)).copied().collect();
            want.sort_by_key(|at| std::cmp::Reverse(far(&m, at)));
            q.want = want;
            if !q.want.is_empty() {
                m.work.1.notify_all();
            }
        }
        // Only a little more than the screen is kept.
        let most = seen.len() * 3 / 2 + 16;
        if m.tiles.len() > most {
            let mut all: Vec<At> = m.tiles.keys().copied().collect();
            all.sort_by_key(|at| far(&m, at));
            for at in &all[most..] {
                m.tiles.remove(at);
                u.forget_image(&key(&m.of, *at));
            }
        }
        let mut waiting = 0;
        for &at in &seen {
            let Some(tile) = m.tiles.get(&at) else {
                waiting += 1;
                continue;
            };
            let Some(tile) = tile else { continue };
            let from = screen(&m, [at.1 as f32 * span, at.2 as f32 * span]);
            let to = screen(&m, [(at.1 + 1) as f32 * span, (at.2 + 1) as f32 * span]);
            let [x, y] = from.map(f32::floor);
            u.picture(&key(&m.of, at), || Some(tile.clone()), r(0.0, 0.0, span, span), [x, y], [to[0].floor() - x, 0.0], [0.0, to[1].floor() - y], 0.0);
        }
        if !m.first && waiting == 0 && !seen.is_empty() {
            m.first = true;
            if std::env::var_os("OVERGROVE_SCRIPT").is_some() {
                let _ = fs::write("map-time.txt", format!("{} tiles in {} ms", seen.len(), m.opened.elapsed().as_millis()));
            }
        }

        if let Some(level) = m.level.clone() {
            // Marks that share a spot stack their names.
            let mut taken: Vec<[f32; 2]> = vec![];
            for (place, words, colour) in [(level.spawn, "Spawn", hex(0xE8A33D)), (level.bed, "Bed", hex(0xC4382F)), (level.player, "Last place", hex(0x2F6FE4))] {
                let Some((dim, p)) = place else { continue };
                if dim != m.dim {
                    continue;
                }
                let [x, y] = screen(&m, [p[0] as f32 + 0.5, p[2] as f32 + 0.5]);
                let lift = taken.iter().filter(|q| (q[0] - x).abs() < 70.0 && (q[1] - y).abs() < 20.0).count() as f32;
                taken.push([x, y]);
                u.fill(r(x - 7.0, y - 7.0, 14.0, 14.0), 7.0, hex(0xffffff));
                u.fill(r(x - 5.0, y - 5.0, 10.0, 10.0), 5.0, colour);
                let tw = u.measure(words, 13.0, true) + 16.0;
                let tag = r(x - tw / 2.0, y - 34.0 - lift * 26.0, tw, 24.0);
                u.panel(tag, 8.0);
                u.text(words, tag.x + 8.0, tag.y + 4.0, tw, 13.0, true, t.ink);
            }
        }

        // The square that becomes the island stays in the middle; the map moves under it.
        let corner = [m.centre[0].floor() - (SIDE / 2) as f32, m.centre[1].floor() - (SIDE / 2) as f32];
        if m.placing {
            let [x, y] = screen(&m, corner);
            let side = SIDE as f32 * m.zoom;
            u.line(r(x - 1.0, y - 1.0, side + 2.0, side + 2.0), 4.0, hex(0x10121c));
            u.line(r(x + 1.0, y + 1.0, side - 2.0, side - 2.0), 3.0, hex(0xffffff));
            // The flat spot for the player and the portal: x -2..=3, z -4..=1 from the middle.
            let at = screen(&m, [m.centre[0].floor() - 2.0, m.centre[1].floor() - 4.0]);
            u.line(r(at[0], at[1], 6.0 * m.zoom, 6.0 * m.zoom), 3.0, hex(0xffffff));
        }

        let top = 72.0;
        let bar = r(16.0, top, u.measure(&m.folder, 17.0, true).min(260.0) + 74.0, 54.0);
        u.panel(bar, 16.0);
        if u.button("map close", r(bar.x + 6.0, bar.y + 6.0, 42.0, 42.0), Kind::Ghost, Some("back"), "", "Close the map", true) {
            m.closing = true;
        }
        let name = m.level.as_ref().map_or(m.folder.clone(), |l| l.name.clone());
        u.text(&name, bar.x + 58.0, bar.y + 16.0, bar.w - 70.0, 17.0, true, t.ink);

        let widths = Dim::ALL.map(|d| u.button_width(d.name(), false, false));
        let all: f32 = widths.iter().sum::<f32>() + 20.0;
        let tabs = r((w - all) / 2.0, top + if (w - all) / 2.0 < bar.x + bar.w + 8.0 { 62.0 } else { 0.0 }, all, 54.0);
        u.panel(tabs, 16.0);
        let mut x = tabs.x + 6.0;
        for (d, bw) in Dim::ALL.into_iter().zip(widths) {
            let kind = if d == m.dim { Kind::Primary } else { Kind::Ghost };
            if u.button(&format!("map {}", d.name()), r(x, tabs.y + 6.0, bw, 42.0), kind, None, d.name(), "", true) && d != m.dim {
                // A block in the Nether is eight in the Overworld.
                let k = match (m.dim, d) { (Dim::Nether, Dim::Overworld) => 8.0, (Dim::Overworld, Dim::Nether) => 0.125, _ => 1.0 };
                m.centre = if d == Dim::End { [0.0; 2] } else { [m.centre[0] * k, m.centre[1] * k] };
                m.dim = d;
                m.placing &= d != Dim::Nether;
                m.first = false;
            }
            x += bw + 4.0;
        }

        let zoom = r(w - 70.0, h - 140.0, 54.0, 100.0);
        u.panel(zoom, 16.0);
        if u.button("map zoom in", r(zoom.x + 6.0, zoom.y + 6.0, 42.0, 42.0), Kind::Ghost, Some("plus"), "", "Zoom in", m.zoom < ZOOM[1]) {
            m.zoom = (m.zoom * 1.5).min(ZOOM[1]);
        }
        if u.button("map zoom out", r(zoom.x + 6.0, zoom.y + 52.0, 42.0, 42.0), Kind::Ghost, Some("minus"), "", "Zoom out", m.zoom > ZOOM[0]) {
            m.zoom = (m.zoom / 1.5).max(ZOOM[0]);
        }

        // The row of actions, and a line above it that says what is going on.
        let mut row: Vec<(&str, Kind)> = vec![];
        let level = m.level.clone().unwrap_or_default();
        if m.placing {
            row.extend([("Cancel", Kind::Quiet), ("Make island", Kind::Primary)]);
        } else {
            for (words, place) in [("Go to spawn", level.spawn), ("Last place", level.player), ("Bed", level.bed)] {
                if place.is_some() {
                    row.push((words, Kind::Quiet));
                }
            }
            if m.from.is_some() {
                row.extend([("Back to my old island", Kind::Quiet), ("Refresh island", Kind::Quiet)]);
            }
            if m.dim != Dim::Nether {
                row.push(("Use as island", Kind::Primary));
            }
        }
        let widths: Vec<f32> = row.iter().map(|b| u.button_width(b.0, false, false)).collect();
        let all = widths.iter().sum::<f32>() + 8.0 + 4.0 * row.len() as f32;
        let acts = r(((w - all) / 2.0).max(8.0), h - 70.0, all, 54.0);
        if !row.is_empty() {
            u.panel(acts, 16.0);
        }
        let mut x = acts.x + 6.0;
        for ((words, kind), bw) in row.iter().zip(widths) {
            let go = u.button(&format!("map {words}"), r(x, acts.y + 6.0, bw, 42.0), *kind, None, words, "", true) || m.press.take_if(|p| p == words).is_some();
            x += bw + 4.0;
            if !go {
                continue;
            }
            let jump = |m: &mut Map, p: Option<saves::Place>| {
                if let Some((dim, p)) = p {
                    (m.dim, m.centre, m.first) = (dim, [p[0] as f32, p[2] as f32], false);
                }
            };
            match *words {
                "Cancel" => m.placing = false,
                "Go to spawn" => jump(&mut m, level.spawn),
                "Last place" => jump(&mut m, level.player),
                "Bed" => jump(&mut m, level.bed),
                "Use as island" => {
                    (m.placing, m.zoom) = (true, m.zoom.max(4.0));
                }
                "Make island" => {
                    let from = From { world: m.folder.clone(), dim: m.dim as usize, x: m.centre[0].floor() as i32, z: m.centre[1].floor() as i32, made: 0 };
                    self.make_island(m.of.clone(), from);
                }
                "Refresh island" => self.island_refresh(&m.of.clone()),
                _ => {
                    // The map is out of its place just now, so it is closed here.
                    m.closing = true;
                    self.island_back(&m.of.clone());
                }
            }
        }

        let p = if u.pointed(r(0.0, 0.0, w, h)) && u.mouse[0] >= 0.0 { u.mouse } else { mid };
        let at = block_at(&m, p);
        let words = if m.placing {
            "Drag the map under the square. The small square is flattened for you and the portal.".to_string()
        } else if m.level.is_none() {
            "Reading your world".into()
        } else if waiting > 0 {
            "Drawing the map".into()
        } else if seen.iter().all(|at| m.tiles.get(at).is_some_and(Option::is_none)) {
            "Nothing has been explored here yet.".into()
        } else {
            format!("X {}, Z {}", at[0].floor(), at[1].floor())
        };
        let tw = u.measure(&words, 14.0, false) + 24.0;
        let status = r((w - tw) / 2.0, h - 112.0, tw, 32.0);
        u.panel(status, 10.0);
        u.text(&words, status.x + 12.0, status.y + 7.0, tw, 14.0, false, t.ink);

        // Last, so that a press on a control doesn't also move the map.
        if let Some(p) = u.press {
            if !u.over {
                m.drag = Some((p, m.centre));
            }
        }
        if let Some((p, c)) = m.drag {
            if u.down {
                m.centre = [c[0] - (u.mouse[0] - p[0]) / m.zoom, c[1] - (u.mouse[1] - p[1]) / m.zoom];
                u.hand = true;
            } else {
                m.drag = None;
            }
        }
        if u.wheel != 0.0 {
            // The block under the pointer stays under it.
            let under = block_at(&m, u.mouse);
            m.zoom = (m.zoom * 1.25f32.powf(u.wheel)).clamp(ZOOM[0], ZOOM[1]);
            let now = block_at(&m, u.mouse);
            m.centre = [m.centre[0] + under[0] - now[0], m.centre[1] + under[1] - now[1]];
        }
        m.centre = m.centre.map(|v| v.clamp(-30_000_000.0, 30_000_000.0));
        // The threads are not seen by the window, so it keeps drawing while they work.
        u.moving |= waiting > 0;
        self.map = Some(m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_island_always_comes_back() {
        let root = std::env::temp_dir().join(format!("overgrove-map-{}", std::process::id()));
        let file = |biome: &str| IslandFile { version: 1, biome: biome.into(), replace: true, spawn: None, edits: vec![] };
        let from = || From { world: "w".into(), dim: 0, x: 0, z: 0, made: 0 };
        island::save_island(&root, "a", &file("mine")).unwrap();
        let mine = fs::read(island::island_path(&root, "a")).unwrap();
        assert!(!put_island(&root, "a", &file("world"), from()).unwrap());
        assert!(!put_island(&root, "a", &file("newer"), from()).unwrap());
        island::save_island(&root, "a", &file("changed")).unwrap();
        assert!(take_back(&root, "a").unwrap());
        assert_eq!(fs::read(island::island_path(&root, "a")).unwrap(), mine);
        assert!(fs::read_to_string(note(&root, "a", "island.edited.json")).unwrap().contains("changed"));
        // With no island before, going back leaves none.
        put_island(&root, "b", &file("world"), from()).unwrap();
        take_back(&root, "b").unwrap();
        assert!(!island::island_path(&root, "b").exists());
        assert!(take_back(&root, "b").is_err());
        fs::remove_dir_all(root).unwrap();
    }
}

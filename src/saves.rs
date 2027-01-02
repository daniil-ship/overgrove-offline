//! Java worlds, only ever read: where things are, a view from above, and a square cut out to become an island.
//! Files are opened with std's default sharing (read, write and delete), so a running game is never blocked.
use crate::schematic::{inflate_raw, maybe_gunzip, normalize_block, parse_nbt, Nbt};
use crate::tex::Image;
use crate::world::{IslandEdit, IslandFile};
use std::{collections::HashMap, fs::File, io::{Read, Seek, SeekFrom}, path::{Path, PathBuf}, sync::OnceLock};

const MOST_FILE: u64 = 16 << 20;
/// Chunks before 1.18 store their blocks differently.
const FIRST_VERSION: i32 = 2825;

static TEXTURES: OnceLock<PathBuf> = OnceLock::new();
/// Where the block textures are, for colours. Without it a small built-in table is used.
pub fn set_textures(dir: &Path) {
    let _ = TEXTURES.set(dir.to_path_buf());
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Dim {
    Overworld,
    Nether,
    End,
}
impl Dim {
    pub const ALL: [Dim; 3] = [Dim::Overworld, Dim::Nether, Dim::End];
    pub fn name(self) -> &'static str {
        ["Overworld", "Nether", "End"][self as usize]
    }
    fn id(self) -> &'static str {
        ["overworld", "the_nether", "the_end"][self as usize]
    }
    fn of(id: &str) -> Option<Dim> {
        Dim::ALL.into_iter().find(|d| id.trim_start_matches("minecraft:") == d.id())
    }
    /// Game versions 26.x keep every dimension under `dimensions/`; older worlds don't.
    pub fn regions(self, world: &Path) -> PathBuf {
        let new = world.join("dimensions/minecraft").join(self.id()).join("region");
        if new.is_dir() {
            return new;
        }
        world.join(["region", "DIM-1/region", "DIM1/region"][self as usize])
    }
}

/* ---------- level.dat ---------- */

pub type Place = (Dim, [i32; 3]);
#[derive(Default, Debug, Clone)]
pub struct Level {
    pub name: String,
    pub spawn: Option<Place>,
    pub player: Option<Place>,
    pub bed: Option<Place>,
}

fn read_capped(path: &Path) -> Option<Vec<u8>> {
    let mut out = vec![];
    File::open(path).ok()?.take(MOST_FILE + 1).read_to_end(&mut out).ok()?;
    (out.len() as u64 <= MOST_FILE).then_some(out)
}
fn nbt_file(path: &Path) -> Option<HashMap<String, Nbt>> {
    parse_nbt(&maybe_gunzip(&read_capped(path)?).ok()?).ok()
}
/// The Minecraft version that last saved this world.
pub fn made_in(world: &Path) -> Option<String> {
    let root = nbt_file(&world.join("level.dat"))?;
    let version = root.get("Data").and_then(Nbt::as_compound)?.get("Version").and_then(Nbt::as_compound)?;
    version.get("Name").and_then(Nbt::as_str).map(str::to_string)
}
fn ints(n: Option<&Nbt>) -> Option<[i32; 3]> {
    match n? {
        Nbt::IntArray(a) if a.len() == 3 => Some([a[0], a[1], a[2]]),
        _ => None,
    }
}
fn xyz(m: &HashMap<String, Nbt>, keys: [&str; 3]) -> Option<[i32; 3]> {
    let v = keys.map(|k| m.get(k).and_then(Nbt::as_i32));
    Some([v[0]?, v[1]?, v[2]?])
}
fn dim_of(m: &HashMap<String, Nbt>, key: &str) -> Dim {
    match m.get(key) {
        // Before 1.16 the dimension was a number.
        Some(Nbt::String(s)) => Dim::of(s).unwrap_or(Dim::Overworld),
        Some(n) => match n.as_i32() { Some(-1) => Dim::Nether, Some(1) => Dim::End, _ => Dim::Overworld },
        None => Dim::Overworld,
    }
}

pub fn level(world: &Path) -> Level {
    let mut out = Level { name: world.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()), ..Default::default() };
    let Some(root) = nbt_file(&world.join("level.dat")).or_else(|| nbt_file(&world.join("level.dat_old"))) else { return out };
    let Some(data) = root.get("Data").and_then(Nbt::as_compound) else { return out };
    if let Some(n) = data.get("LevelName").and_then(Nbt::as_str).filter(|n| !n.is_empty()) {
        out.name = n.chars().take(80).collect();
    }
    out.spawn = match data.get("spawn").and_then(Nbt::as_compound) {
        Some(s) => ints(s.get("pos")).map(|p| (dim_of(s, "dimension"), p)),
        None => xyz(data, ["SpawnX", "SpawnY", "SpawnZ"]).map(|p| (Dim::Overworld, p)),
    };
    // 26.x moved the player out of level.dat.
    let own = data.get("singleplayer_uuid").and_then(|n| match n {
        Nbt::IntArray(a) if a.len() == 4 => {
            let h: String = a.iter().map(|&v| format!("{:08x}", v as u32)).collect();
            nbt_file(&world.join(format!("players/data/{}-{}-{}-{}-{}.dat", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])))
        }
        _ => None,
    });
    let Some(p) = data.get("Player").and_then(Nbt::as_compound).or(own.as_ref()) else { return out };
    if let Some([Nbt::Double(x), Nbt::Double(y), Nbt::Double(z)]) = p.get("Pos").and_then(Nbt::as_list) {
        out.player = Some((dim_of(p, "Dimension"), [x.floor() as i32, y.floor() as i32, z.floor() as i32]));
    }
    out.bed = match p.get("respawn").and_then(Nbt::as_compound) {
        Some(s) => ints(s.get("pos")).map(|at| (dim_of(s, "dimension"), at)),
        None => xyz(p, ["SpawnX", "SpawnY", "SpawnZ"]).map(|at| (dim_of(p, "SpawnDimension"), at)),
    };
    out
}

/* ---------- region files ---------- */

pub struct Region {
    file: File,
    head: Box<[u8; 4096]>,
    dir: PathBuf,
    at: [i32; 2],
}
impl Region {
    pub fn path(dir: &Path, rx: i32, rz: i32) -> PathBuf {
        dir.join(format!("r.{rx}.{rz}.mca"))
    }
    pub fn open(dir: &Path, rx: i32, rz: i32) -> Option<Region> {
        let mut file = File::open(Self::path(dir, rx, rz)).ok()?;
        let mut head = Box::new([0; 4096]);
        file.read_exact(&mut head[..]).ok()?;
        Some(Region { file, head, dir: dir.into(), at: [rx, rz] })
    }
    /// The NBT of one chunk, x and z from 0 to 31. None if it is absent, damaged or half written.
    pub fn chunk(&mut self, x: usize, z: usize) -> Option<Vec<u8>> {
        let k = (z * 32 + x) * 4;
        let e = u32::from_be_bytes(self.head[k..k + 4].try_into().unwrap());
        let (at, sectors) = ((e >> 8) as u64 * 4096, (e & 255) as u64 * 4096);
        if at < 8192 {
            return None;
        }
        self.file.seek(SeekFrom::Start(at)).ok()?;
        let mut h = [0; 5];
        self.file.read_exact(&mut h).ok()?;
        let len = u32::from_be_bytes(h[..4].try_into().unwrap()) as u64;
        let data = if h[4] & 128 != 0 {
            // Too big for the region file: it lies beside it.
            read_capped(&self.dir.join(format!("c.{}.{}.mcc", self.at[0] * 32 + x as i32, self.at[1] * 32 + z as i32)))?
        } else {
            if len < 1 || len + 4 > sectors {
                return None;
            }
            let mut d = vec![0; len as usize - 1];
            self.file.read_exact(&mut d).ok()?;
            d
        };
        match h[4] & 127 {
            1 => maybe_gunzip(&data).ok(),
            2 => inflate_raw(data.get(2..data.len().checked_sub(4)?)?).ok(),
            3 => Some(data),
            4 => lz4(&data),
            _ => None,
        }
    }
}

/// Java's LZ4BlockOutputStream: blocks with a 21 byte header, each plain LZ4 or stored.
pub(crate) fn lz4(mut d: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![];
    while d.len() >= 21 && &d[..8] == b"LZ4Block" {
        let n = |k: usize| u32::from_le_bytes(d[k..k + 4].try_into().unwrap()) as usize;
        let (method, packed, size) = (d[8] & 0xf0, n(9), n(13));
        if size == 0 {
            return Some(out);
        }
        let block = d.get(21..21usize.checked_add(packed)?)?;
        if out.len() + size > 32 << 20 {
            return None;
        }
        let end = out.len() + size;
        match method {
            0x10 => out.extend_from_slice(block),
            0x20 => lz4_block(block, &mut out, end)?,
            _ => return None,
        }
        if out.len() != end {
            return None;
        }
        d = &d[21 + packed..];
    }
    None
}
fn lz4_block(s: &[u8], out: &mut Vec<u8>, end: usize) -> Option<()> {
    let start = out.len();
    let mut i = 0;
    let long = |i: &mut usize, mut n: usize| {
        while n >= 15 {
            let b = *s.get(*i)?;
            *i += 1;
            n += b as usize;
            if b != 255 {
                break;
            }
        }
        Some(n)
    };
    while i < s.len() {
        let token = s[i] as usize;
        i += 1;
        let n = long(&mut i, token >> 4)?;
        out.extend_from_slice(s.get(i..i.checked_add(n)?)?);
        i += n;
        if out.len() > end {
            return None;
        }
        if i == s.len() {
            break;
        }
        let back = u16::from_le_bytes(s.get(i..i + 2)?.try_into().unwrap()) as usize;
        i += 2;
        let n = long(&mut i, token & 15)? + 4;
        if back == 0 || back > out.len() - start || out.len() + n > end {
            return None;
        }
        for _ in 0..n {
            out.push(out[out.len() - back]);
        }
    }
    Some(())
}

/* ---------- a server's world, back in the saves ---------- */

/// Gives the copy its own name in the game's list. Alone, Minecraft reads the player from level.dat, where a server leaves
/// them as they were before hosting: if the server knows this player, that old one goes and the newer file counts.
pub fn from_server(world: &Path, name: &str, me: &str) -> Option<()> {
    hand_over(world, name, me, false)
}
/// With `stranger`, the player in level.dat is someone else, who must never be taken for this one: it always goes.
pub fn hand_over(world: &Path, name: &str, me: &str, stranger: bool) -> Option<()> {
    let id: String = me.chars().filter(char::is_ascii_hexdigit).collect::<String>().to_lowercase();
    let known = id.len() == 32 && {
        let file = format!("{}-{}-{}-{}-{}.dat", &id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..]);
        world.join("playerdata").join(&file).is_file() || world.join("players/data").join(&file).is_file()
    };
    let path = world.join("level.dat");
    let mut raw = maybe_gunzip(&read_capped(&path)?).ok()?;
    let mut edits = vec![];
    let mut c = Cursor(&raw);
    let at = |c: &Cursor| raw.len() - c.0.len();
    c.entry()??;
    while let Some((tag, key)) = c.entry()? {
        if (tag, key) != (10, "Data") {
            c.skip(tag, 0)?;
            continue;
        }
        loop {
            let start = at(&c);
            let Some((tag, key)) = c.entry()? else { break };
            let value = at(&c);
            c.skip(tag, 0)?;
            match (tag, key) {
                (10, "Player") if known || stranger => edits.push((start..at(&c), vec![])),
                // Newer games say here whose file it is instead.
                (11, "singleplayer_uuid") if stranger && id.len() == 32 => {
                    let mine: Vec<u8> = (0..16).filter_map(|n| u8::from_str_radix(&id[n * 2..n * 2 + 2], 16).ok()).collect();
                    edits.push((value..at(&c), [&4i32.to_be_bytes()[..], &mine].concat()));
                }
                (8, "LevelName") => edits.push((value..at(&c), [&(name.len() as u16).to_be_bytes(), name.as_bytes()].concat())),
                _ => {}
            }
        }
    }
    for (range, with) in edits.into_iter().rev() {
        raw.splice(range, with);
    }
    parse_nbt(&raw).ok()?;
    std::fs::write(path, gzip(&raw)).ok()
}
/// Not made smaller: the game does that when it next saves.
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    let mut left = data.chunks(65535).peekable();
    while let Some(part) = left.next() {
        out.push(left.peek().is_none() as u8);
        out.extend((part.len() as u16).to_le_bytes());
        out.extend((!(part.len() as u16)).to_le_bytes());
        out.extend(part);
    }
    let crc = !data.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())));
    out.extend(crc.to_le_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out
}

/* ---------- one chunk, only what is needed ---------- */

pub(crate) struct Cursor<'a>(pub(crate) &'a [u8]);
impl<'a> Cursor<'a> {
    pub(crate) fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    pub(crate) fn len(&mut self) -> Option<usize> {
        usize::try_from(i32::from_be_bytes(self.take(4)?.try_into().ok()?)).ok()
    }
    fn str(&mut self) -> Option<&'a str> {
        let n = u16::from_be_bytes(self.take(2)?.try_into().ok()?);
        Some(std::str::from_utf8(self.take(n as usize)?).unwrap_or("?"))
    }
    /// The next named tag of a compound; kind 0 ends it.
    pub(crate) fn entry(&mut self) -> Option<Option<(u8, &'a str)>> {
        Some(match self.u8()? {
            0 => None,
            t => Some((t, self.str()?)),
        })
    }
    pub(crate) fn skip(&mut self, tag: u8, depth: u16) -> Option<()> {
        // Minecraft's own limit.
        if depth > 512 {
            return None;
        }
        match tag {
            1..=6 => drop(self.take([1, 2, 4, 8, 4, 8][tag as usize - 1])?),
            7 | 11 | 12 => {
                let n = self.len()?;
                self.take(n.checked_mul(match tag { 7 => 1, 11 => 4, _ => 8 })?)?;
            }
            8 => drop(self.str()?),
            9 => {
                let (t, n) = (self.u8()?, self.len()?);
                if t == 0 && n > 0 {
                    return None;
                }
                for _ in 0..n {
                    self.skip(t, depth + 1)?;
                }
            }
            10 => {
                while let Some((t, _)) = self.entry()? {
                    self.skip(t, depth + 1)?;
                }
            }
            _ => return None,
        }
        Some(())
    }
}

#[derive(Default)]
pub struct Section<'a> {
    y: i8,
    palette: Vec<&'a str>,
    data: &'a [u8],
}
impl Section<'_> {
    /// Index into the palette of block `i` (y * 256 + z * 16 + x). Entries never cross a long.
    fn at(&self, i: usize) -> usize {
        if self.palette.len() < 2 {
            return 0;
        }
        let bits = (usize::BITS - (self.palette.len() - 1).leading_zeros()).max(4) as usize;
        let per = 64 / bits;
        let k = i / per * 8;
        let long = self.data.get(k..k + 8).map_or(0, |b| u64::from_be_bytes(b.try_into().unwrap()));
        let n = (long >> (i % per * bits)) as usize & ((1 << bits) - 1);
        if n < self.palette.len() { n } else { 0 }
    }
}

fn whole(status: &str) -> bool {
    matches!(bare(status), "features" | "initialize_light" | "light" | "spawn" | "full")
}

/// The sections of a chunk, highest first. None for old or unreadable chunks.
pub fn sections(nbt: &[u8]) -> Option<Vec<Section<'_>>> {
    let mut c = Cursor(nbt);
    if c.u8()? != 10 {
        return None;
    }
    c.str()?;
    let mut out = vec![];
    while let Some((t, name)) = c.entry()? {
        if name == "DataVersion" && t == 3 {
            if i32::from_be_bytes(c.take(4)?.try_into().ok()?) < FIRST_VERSION {
                return None;
            }
        } else if matches!(name, "Status" | "status") && t == 8 {
            // Chunks still being made hold bare stone. From "features" on, every block is in place and only light and animals are missing.
            if !whole(c.str()?) {
                return None;
            }
        } else if name == "sections" && t == 9 {
            let (item, n) = (c.u8()?, c.len()?);
            if item != 10 {
                if n == 0 { continue } else { return None }
            }
            if n > 256 {
                return None;
            }
            for _ in 0..n {
                let mut s = Section::default();
                while let Some((t, name)) = c.entry()? {
                    match name {
                        "Y" if t == 1 => s.y = c.u8()? as i8,
                        "block_states" if t == 10 => {
                            while let Some((t, name)) = c.entry()? {
                                match (name, t) {
                                    ("data", 12) => {
                                        let n = c.len()?;
                                        s.data = c.take(n.checked_mul(8)?)?;
                                    }
                                    ("palette", 9) => {
                                        let (item, n) = (c.u8()?, c.len()?);
                                        if n > 4096 {
                                            return None;
                                        }
                                        for _ in 0..n {
                                            let mut block = "air";
                                            if item == 8 {
                                                block = c.str()?;
                                            } else if item == 10 {
                                                // 26.x writes "id", or no name at all when the block has no properties.
                                                while let Some((t, name)) = c.entry()? {
                                                    if matches!(name, "Name" | "id" | "") && t == 8 { block = c.str()? } else { c.skip(t, 0)? }
                                                }
                                            } else {
                                                return None;
                                            }
                                            s.palette.push(block);
                                        }
                                    }
                                    _ => c.skip(t, 0)?,
                                }
                            }
                        }
                        _ => c.skip(t, 0)?,
                    }
                }
                if !s.palette.is_empty() {
                    out.push(s);
                }
            }
        } else {
            c.skip(t, 0)?;
        }
    }
    out.sort_by_key(|s| -(s.y as i32));
    Some(out)
}

fn bare(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/* ---------- colours ---------- */

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Air,
    Water,
    Solid,
}
/// What a view from above sees. Small plants are looked through, like air.
fn look(name: &str) -> Look {
    match bare(name) {
        "air" | "cave_air" | "void_air" | "barrier" | "light" | "structure_void" | "short_grass" | "grass" | "tall_grass" | "fern" | "large_fern" | "dead_bush" | "torch" | "wall_torch" | "vine" => Look::Air,
        "water" | "bubble_column" | "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" => Look::Water,
        _ => Look::Solid,
    }
}

fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

#[derive(Default)]
pub struct Colours {
    tex: Option<PathBuf>,
    seen: HashMap<String, [u8; 3]>,
}
impl Colours {
    pub fn new() -> Colours {
        Colours { tex: TEXTURES.get().cloned(), seen: HashMap::new() }
    }
    pub fn of(&mut self, name: &str) -> [u8; 3] {
        if let Some(c) = self.seen.get(name) {
            return *c;
        }
        let c = self.find(bare(name));
        self.seen.insert(name.into(), c);
        c
    }
    fn average(&self, file: &str) -> Option<[u8; 3]> {
        // The name comes from the world: it must stay a plain file name.
        if !file.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
            return None;
        }
        let i = crate::tex::load(self.tex.as_ref()?, &format!("block/{file}"))?;
        let (mut sum, mut n) = ([0u64; 3], 0);
        for p in i.px.chunks_exact(4).filter(|p| p[3] > 127) {
            (0..3).for_each(|k| sum[k] += p[k] as u64);
            n += 1;
        }
        (n > 0).then(|| sum.map(|v| (v / n) as u8))
    }
    fn find(&self, name: &str) -> [u8; 3] {
        // Grey textures the game tints, and blocks without a texture of their own.
        match name {
            "grass_block" => return [112, 168, 72],
            "water" => return [58, 104, 204],
            "lava" => return [214, 98, 22],
            "snow" | "snow_block" | "powder_snow" => return [240, 246, 248],
            "birch_leaves" => return [104, 132, 68],
            "spruce_leaves" => return [58, 96, 62],
            "cherry_leaves" => return [228, 168, 194],
            "lily_pad" => return [40, 112, 50],
            "bedrock" => return [78, 78, 82],
            "fire" => return [230, 130, 30],
            _ => {}
        }
        if name.ends_with("_leaves") {
            return [62, 118, 42];
        }
        let n = normalize_block(name).unwrap_or_else(|| name.into());
        [format!("{name}_top"), name.into(), format!("{n}_top"), n.clone()].iter().find_map(|f| self.average(f)).unwrap_or_else(|| common(&n))
    }
}
/// The commonest blocks without textures, and a muted colour of its own for anything else.
fn common(name: &str) -> [u8; 3] {
    match name {
        "stone" | "andesite" | "cobblestone" | "gravel" => [126, 126, 126],
        "dirt" | "coarse_dirt" | "dirt_path" | "farmland" => [134, 96, 67],
        "sand" | "sandstone" => [219, 207, 163],
        "deepslate" => [80, 80, 84],
        "netherrack" => [98, 38, 38],
        "end_stone" => [220, 222, 160],
        "ice" | "packed_ice" => [150, 184, 246],
        n if n.ends_with("_log") || n.ends_with("_planks") => [140, 110, 72],
        n => {
            let h = hash(n);
            [0, 8, 16].map(|s| 90 + ((h >> s) % 80) as u8)
        }
    }
}

/* ---------- the view from above ---------- */

#[derive(Clone, Copy, Default)]
struct Column<'a> {
    name: &'a str,
    y: i32,
    water: i32,
    done: bool,
}

/// The highest thing in each of a chunk's columns. The Nether has a roof, so there the search starts in the open air under it.
fn surface<'a>(sections: &[Section<'a>], dim: Dim) -> [Column<'a>; 256] {
    let nether = dim == Dim::Nether;
    let mut out = [Column::default(); 256];
    let mut open = [!nether; 256];
    let mut left = 256;
    for s in sections {
        let base = s.y as i32 * 16;
        if nether && base > 100 {
            continue;
        }
        let looks: Vec<Look> = s.palette.iter().map(|n| look(n)).collect();
        if looks.iter().all(|&l| l == Look::Air) {
            open = [true; 256];
            continue;
        }
        for (col, c) in out.iter_mut().enumerate() {
            if c.done {
                continue;
            }
            for y in (0..16).rev() {
                let i = s.at(y * 256 + col);
                match looks[i] {
                    Look::Air => open[col] = true,
                    _ if !open[col] => {}
                    Look::Water => {
                        if c.water == 0 {
                            (c.name, c.y) = ("water", base + y as i32);
                        }
                        c.water += 1;
                    }
                    Look::Solid => {
                        if c.water == 0 {
                            (c.name, c.y) = (s.palette[i], base + y as i32);
                        }
                        c.done = true;
                        left -= 1;
                        break;
                    }
                }
            }
        }
        if left == 0 {
            break;
        }
    }
    out
}

/// Chunks on each side of a map tile, and its pixels: one for each block.
pub const TILE: i32 = 8;
pub const PX: usize = (TILE * 16) as usize;

/// What a map tile was drawn from: the region file's time and size.
pub fn stamp(dir: &Path, tx: i32, tz: i32) -> Option<[u8; 16]> {
    let m = std::fs::metadata(Region::path(dir, tx.div_euclid(32 / TILE), tz.div_euclid(32 / TILE))).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64;
    let mut out = [0; 16];
    out[..8].copy_from_slice(&t.to_le_bytes());
    out[8..].copy_from_slice(&m.len().to_le_bytes());
    Some(out)
}

/// One tile, shaded by height the way Minecraft's maps are. None if nothing has been generated there.
pub fn tile(dir: &Path, dim: Dim, tx: i32, tz: i32, colours: &mut Colours) -> Option<Image> {
    let each = 32 / TILE;
    let mut region = Region::open(dir, tx.div_euclid(each), tz.div_euclid(each))?;
    let mut px = vec![0u8; PX * PX * 4];
    let mut height = vec![i32::MIN; PX * PX];
    let mut water = vec![0i32; PX * PX];
    let mut any = false;
    for cz in 0..TILE {
        for cx in 0..TILE {
            let Some(nbt) = region.chunk((tx.rem_euclid(each) * TILE + cx) as usize, (tz.rem_euclid(each) * TILE + cz) as usize) else { continue };
            let Some(sections) = sections(&nbt) else { continue };
            for (col, c) in surface(&sections, dim).iter().enumerate() {
                if c.name.is_empty() {
                    continue;
                }
                any = true;
                let k = (cz as usize * 16 + col / 16) * PX + cx as usize * 16 + col % 16;
                (height[k], water[k]) = (c.y, c.water);
                let rgb = colours.of(c.name);
                px[k * 4..k * 4 + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
        }
    }
    for k in 0..PX * PX {
        if px[k * 4 + 3] == 0 {
            continue;
        }
        let light = if water[k] > 0 {
            // Deeper water is darker, dithered like on the game's maps.
            let d = water[k] as f32 + if (k % PX + k / PX) % 2 == 0 { 1.0 } else { 0.0 };
            (1.12 - d * 0.035).max(0.68)
        } else {
            // Against the block to the north; the first row borrows the slope below it.
            let (a, b) = if k >= PX { (k, k - PX) } else { (k + PX, k) };
            if height[a] == i32::MIN || height[b] == i32::MIN || height[a] == height[b] { 1.0 } else if height[a] > height[b] { 1.16 } else { 0.82 }
        };
        for v in &mut px[k * 4..k * 4 + 3] {
            *v = (*v as f32 * light).min(255.0) as u8;
        }
    }
    any.then(|| Image { w: PX as u32, h: PX as u32, px })
}

/// 128 by 128 blocks around where the player was last, or the spawn, in the Overworld.
pub fn small_map(world: &Path) -> Option<Image> {
    let l = level(world);
    let at = [l.player, l.spawn].into_iter().flatten().find(|p| p.0 == Dim::Overworld).map_or([0, 0, 0], |p| p.1);
    let dir = Dim::Overworld.regions(world);
    let mut colours = Colours::new();
    let (x0, z0, size) = (at[0].saturating_sub(64), at[2].saturating_sub(64), PX as i32);
    let mut out = Image { w: 128, h: 128, px: vec![0; 128 * 128 * 4] };
    let mut any = false;
    for tz in z0.div_euclid(size)..=z0.saturating_add(127).div_euclid(size) {
        for tx in x0.div_euclid(size)..=x0.saturating_add(127).div_euclid(size) {
            let Some(t) = tile(&dir, Dim::Overworld, tx, tz, &mut colours) else { continue };
            any = true;
            for y in 0..128 {
                for x in 0..128 {
                    let (u, v) = (x0 + x - tx * size, z0 + y - tz * size);
                    if (0..size).contains(&u) && (0..size).contains(&v) {
                        let (to, from) = ((y * 128 + x) as usize * 4, (v * size + u) as usize * 4);
                        out.px[to..to + 4].copy_from_slice(&t.px[from..from + 4]);
                    }
                }
            }
        }
    }
    any.then_some(out)
}

/* ---------- a square of the world as an island ---------- */

/// Blocks on each side of the square: an island the size of the built-in ones, which the camera takes in.
pub const SIDE: i32 = 27;
const R: i32 = SIDE / 2;
const LOW: i32 = -18;
/// The highest block kept.
const HIGH: i32 = 11;
/// The quads the renderer's shared index buffer can draw are 60,000.
const MOST_FACES: usize = 50_000;

/// A plain block the island can show in place of any block of any game or mod. None leaves it out.
fn plain(name: &str, has: &dyn Fn(&str) -> bool) -> Option<String> {
    let full = bare(name);
    // A mod's blocks share words with the game's own.
    let base = full.rsplit(':').next().unwrap_or(full);
    let base = base.strip_prefix("waxed_").or_else(|| base.strip_prefix("infested_")).unwrap_or(base);
    let to = match base {
        "air" | "cave_air" | "void_air" | "barrier" | "light" | "structure_void" | "vine" | "ladder" | "lever" | "redstone_wire" | "tripwire" | "tripwire_hook" | "string" | "snow" | "item_frame" | "cobweb"
        // Thin things that would turn into whole blocks.
        | "leaf_litter" | "pink_petals" | "wildflowers" | "lily_pad" | "glow_lichen" | "sculk_vein" | "resin_clump" | "hanging_roots" | "pale_hanging_moss" | "spore_blossom" | "pointed_dripstone" | "small_dripleaf" | "big_dripleaf" | "big_dripleaf_stem" | "frogspawn" | "turtle_egg" | "sea_pickle" | "cave_vines" | "cave_vines_plant" | "weeping_vines" | "weeping_vines_plant" | "twisting_vines" | "twisting_vines_plant" | "scaffolding" => return None,
        "water" | "bubble_column" | "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant" => "water",
        "lava" => "lava_still",
        "grass_block" | "podzol" | "mycelium" | "sandstone" | "red_sandstone" | "deepslate" | "quartz_block" | "bookshelf" | "crafting_table" | "tnt" | "melon" | "pumpkin" | "hay_block" | "bone_block" | "basalt" | "polished_basalt" | "ancient_debris" | "barrel" | "jukebox" | "campfire" | "soul_campfire" | "chest" | "flower_pot" | "bamboo_block" | "lantern" | "soul_lantern" => base,
        "short_grass" | "grass" | "tall_grass" => "short_grass",
        "fern" | "large_fern" | "bush" | "firefly_bush" | "sweet_berry_bush" => "fern",
        "wheat" | "carrots" | "potatoes" | "beetroots" | "nether_sprouts" | "crimson_roots" | "warped_roots" => "short_grass",
        "wall_torch" => "torch",
        "soul_wall_torch" => "soul_torch",
        "sunflower" => "dandelion",
        "rose_bush" | "peony" | "lilac" => "poppy",
        "farmland" => "coarse_dirt",
        "dirt_path" => "coarse_dirt",
        "snow_block" | "powder_snow" => "snow",
        "cactus" => "green_concrete",
        "magma_block" => "magma",
        "trapped_chest" | "ender_chest" => "chest",
        "furnace" | "blast_furnace" | "smoker" => "cobblestone",
        _ => "",
    };
    if !to.is_empty() {
        return Some(to.into());
    }
    if ["_door", "_button", "_pressure_plate", "_sign", "rail", "_banner", "_head", "_skull", "_carpet", "_candle", "_rod", "_coral", "_coral_fan", "_wall_fan"].iter().any(|s| base.ends_with(s)) || base.starts_with("potted_") {
        return None;
    }
    if base.ends_with("_bed") {
        return Some(format!("{}_wool", base.trim_end_matches("_bed")));
    }
    let n = normalize_block(base)?;
    // Fences and buttons of one wood are named for its planks already.
    let n = n.strip_suffix("_pane").unwrap_or(&n);
    let n = n.strip_suffix("_wood").map_or_else(|| n.to_string(), |w| format!("{w}_log"));
    if n.ends_with("_leaves") || crate::world::cross(&n) {
        return Some(n);
    }
    if has(&n) {
        return Some(n);
    }
    let words: [(&str, &str); 14] = [("leaves", "oak_leaves"), ("plank", "oak_planks"), ("log", "oak_log"), ("stem", "oak_log"), ("ore", "stone"), ("cobble", "cobblestone"), ("brick", "bricks"), ("sand", "sand"), ("glass", "glass"), ("wool", "white_wool"), ("dirt", "dirt"), ("soil", "dirt"), ("mud", "dirt"), ("stone", "stone")];
    if let Some(w) = words.iter().find(|w| n.contains(w.0)) {
        return Some(w.1.into());
    }
    Some(["stone", "andesite", "terracotta", "oak_planks", "white_terracotta", "cobblestone"][(hash(&n) % 6) as usize].into())
}

/// Ground, not something growing or built of wood: it sets the level the island is cut at.
fn ground(block: &str) -> bool {
    !(block.ends_with("_leaves") || block.ends_with("_log") || block.ends_with("_stem") || block.ends_with("_mushroom_block") || plant(block))
}
/// Blocks that don't fill their cube, so they hide nothing behind them.
fn plant(b: &str) -> bool {
    crate::world::cross(b) || b.ends_with("lantern") && b != "sea_lantern" || matches!(b, "campfire" | "soul_campfire" | "chest" | "flower_pot")
}
fn full(b: &str) -> bool {
    !plant(b) && b != "water" && !b.ends_with("_leaves") && !crate::world::see_through(b)
}

/// Cuts the square around `x`, `z` out of the world and makes it float: tapered below, buried blocks left out,
/// and flat where the player stands and the portal is built.
pub fn island(world: &Path, dim: Dim, x: i32, z: i32, biome: &str, tex: &Path) -> Result<IslandFile, String> {
    let dir = dim.regions(world);
    let x0 = x.checked_sub(R).filter(|v| v.unsigned_abs() < 40_000_000).ok_or("That spot is too far out.")?;
    let z0 = z.checked_sub(R).filter(|v| v.unsigned_abs() < 40_000_000).ok_or("That spot is too far out.")?;
    let has = |n: &str| n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') && tex.join(format!("block/{n}.png")).is_file();
    // Every block of the square's columns, as the island will name it.
    let mut names = vec![String::new()];
    let mut ids: HashMap<String, u8> = HashMap::new();
    let mut columns: Vec<HashMap<i32, u8>> = vec![HashMap::new(); (SIDE * SIDE) as usize];
    for cz in z0.div_euclid(16)..=(z0 + SIDE - 1).div_euclid(16) {
        for cx in x0.div_euclid(16)..=(x0 + SIDE - 1).div_euclid(16) {
            let Some(nbt) = Region::open(&dir, cx.div_euclid(32), cz.div_euclid(32)).and_then(|mut r| r.chunk(cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize)) else { continue };
            let Some(sections) = sections(&nbt) else { continue };
            for s in &sections {
                let palette: Vec<u8> = s.palette.iter().map(|n| {
                    let Some(to) = plain(n, &has) else { return 0 };
                    if let Some(&id) = ids.get(&to) {
                        return id;
                    }
                    // The renderer tells at most 255 kinds apart; no real place comes near.
                    if names.len() > 200 {
                        return 1;
                    }
                    names.push(to.clone());
                    ids.insert(to, (names.len() - 1) as u8);
                    (names.len() - 1) as u8
                }).collect();
                if palette.iter().all(|&p| p == 0) {
                    continue;
                }
                for i in 0..4096 {
                    let id = palette[s.at(i)];
                    let (dx, dz) = (cx * 16 + (i % 16) as i32 - x0, cz * 16 + (i / 16 % 16) as i32 - z0);
                    if id != 0 && (0..SIDE).contains(&dx) && (0..SIDE).contains(&dz) {
                        columns[(dz * SIDE + dx) as usize].insert(s.y as i32 * 16 + (i / 256) as i32, id);
                    }
                }
            }
        }
    }
    let at = |dx: i32, dz: i32| &columns[((dz + R) * SIDE + dx + R) as usize];
    let top = |dx: i32, dz: i32| at(dx, dz).iter().filter(|(y, id)| ground(&names[**id as usize]) && (dim != Dim::Nether || **y < 90)).map(|(y, _)| *y).max();
    // The level of the ground under the player and the portal; failing that, of the whole square.
    let mut levels: Vec<i32> = (-4..=1).flat_map(|dz| (-2..=3).filter_map(move |dx| top(dx, dz))).collect();
    if levels.is_empty() {
        levels = (-R..=R).flat_map(|dz| (-R..=R).filter_map(move |dx| top(dx, dz))).collect();
    }
    if levels.is_empty() {
        return Err("There is nothing to take here. Move the square onto land that has been explored.".into());
    }
    levels.sort_unstable();
    let level = levels[levels.len() / 2];
    // The ground block lands on the island's y = -1.
    let mut cells: HashMap<[i32; 3], u8> = HashMap::new();
    for dz in -R..=R {
        for dx in -R..=R {
            let n = hash(&format!("{dx} {dz}"));
            // Rounded off, with a ragged edge.
            let round = (dx.abs() as f32 / 13.4).powf(2.6) + (dz.abs() as f32 / 13.4).powf(2.6);
            if round > 1.0 - (n % 5) as f32 * 0.035 {
                continue;
            }
            let depth = (2.0 + 13.0 * (1.0 - (dx * dx + dz * dz) as f32 / 200.0).max(0.0)) as i32 + (n >> 8) as i32 % 3;
            let bottom = -1 - depth.clamp(1, -1 - LOW);
            for (&wy, &id) in at(dx, dz) {
                let y = wy - level - 1;
                // Low in front of the player, so that hills never hide them from the camera.
                let most = if dz > 1 { 4 } else if dx.abs() < 7 && dz > -9 { 7 } else { HIGH };
                if (bottom..=most).contains(&y) {
                    cells.insert([dx, y, dz], id);
                }
            }
        }
    }
    let mut id_of = |n: &str, names: &mut Vec<String>| {
        *ids.entry(n.to_string()).or_insert_with(|| {
            names.push(n.into());
            (names.len() - 1) as u8
        })
    };
    let (grass, soil) = match biome {
        "desert" | "reef" => ("sand", "sandstone"),
        "snow" => ("snow", "dirt"),
        _ if dim == Dim::End => ("end_stone", "end_stone"),
        _ => ("grass_block", "dirt"),
    };
    let (grass, soil) = (id_of(grass, &mut names), id_of(soil, &mut names));
    // A flat spot: the portal stands on x -1..=2, z -4, and the player in the middle.
    for dz in -4..=1 {
        for dx in -2..=3 {
            for y in 0..=5 {
                cells.remove(&[dx, y, dz]);
            }
            let here = cells.get(&[dx, -1, dz]).map(|&i| names[i as usize].as_str());
            if !here.is_some_and(|b| full(b) && ground(b) && b != "lava_still") {
                cells.insert([dx, -1, dz], grass);
            }
            cells.entry([dx, -2, dz]).or_insert(soil);
        }
    }
    // Water cut off by the taper needs a bed, or it would hang in the air.
    let beds: Vec<[i32; 3]> = cells.iter().filter(|(p, id)| names[**id as usize] == "water" && !cells.contains_key(&[p[0], p[1] - 1, p[2]])).map(|(p, _)| *p).collect();
    for p in beds {
        cells.insert(p, soil);
    }
    let hides = |p: [i32; 3]| cells.get(&p).is_some_and(|&i| full(&names[i as usize]));
    let around = |[x, y, z]: [i32; 3]| [[x + 1, y, z], [x - 1, y, z], [x, y + 1, z], [x, y - 1, z], [x, y, z + 1], [x, y, z - 1]];
    let mut keep: Vec<([i32; 3], u8)> = cells.iter().filter(|(p, _)| !around(**p).into_iter().all(hides)).map(|(p, i)| (*p, *i)).collect();
    keep.sort_unstable_by_key(|(p, _)| (p[1], p[2], p[0]));
    // Faces the renderer will draw, the insides of the hollow included.
    let kept: std::collections::HashSet<[i32; 3]> = keep.iter().map(|k| k.0).collect();
    let mut faces = keep.iter().map(|k| around(k.0).into_iter().filter(|n| !(kept.contains(n) && hides(*n))).count()).sum::<usize>();
    // Forests can be more than the renderer draws at once: the highest leaves go first.
    let mut i = keep.len();
    while faces > MOST_FACES && i > 0 {
        i -= 1;
        if !full(&names[keep[i].1 as usize]) {
            faces = faces.saturating_sub(6);
            keep.remove(i);
        }
    }
    let edits = keep.into_iter().map(|([x, y, z], id)| IslandEdit { x, y, z, block: names[id as usize].clone() }).collect();
    Ok(IslandFile { version: 1, biome: biome.into(), replace: true, spawn: Some([0, -1, 0]), edits })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(out: &mut Vec<u8>, tag: u8, name: &str) {
        out.push(tag);
        out.extend((name.len() as u16).to_be_bytes());
        out.extend(name.as_bytes());
    }
    fn word(out: &mut Vec<u8>, s: &str) {
        out.extend((s.len() as u16).to_be_bytes());
        out.extend(s.as_bytes());
    }
    #[test]
    #[ignore = "draws real map tiles: OVERGROVE_MAP=world;tx;tz;out"]
    fn draws_a_real_place() {
        let v = std::env::var("OVERGROVE_MAP").unwrap();
        let v: Vec<&str> = v.split(';').collect();
        let dir = Dim::Overworld.regions(Path::new(v[0]));
        let (x, z): (i32, i32) = (v[1].parse().unwrap(), v[2].parse().unwrap());
        let mut c = Colours::new();
        for dz in -1..=1 {
            for dx in -1..=1 {
                let t = std::time::Instant::now();
                let i = tile(&dir, Dim::Overworld, x + dx, z + dz, &mut c);
                println!("{} {} {:?} filled {:?}", x + dx, z + dz, t.elapsed(), i.as_ref().map(|i| i.px.chunks(4).filter(|p| p[3] > 0).count() * 100 / (PX * PX)));
                if let Some(i) = i {
                    std::fs::write(format!("{}/{}_{}.png", v[3], dx + 1, dz + 1), crate::tex::encode(&i)).unwrap();
                }
            }
        }
    }

    #[test]
    fn a_servers_world_gets_its_name_and_the_newer_player() {
        assert_eq!(gzip(b"123456789")[24..28], 0xCBF4_3926u32.to_le_bytes());
        let d = std::env::temp_dir().join(format!("overgrove-back-{}", std::process::id()));
        std::fs::create_dir_all(d.join("playerdata")).unwrap();
        let mut b = vec![];
        named(&mut b, 10, "");
        named(&mut b, 10, "Data");
        named(&mut b, 8, "LevelName");
        word(&mut b, "world");
        named(&mut b, 10, "Player");
        named(&mut b, 1, "x");
        b.extend([7, 0]);
        named(&mut b, 1, "hardcore");
        b.extend([1, 0, 0]);
        std::fs::write(d.join("level.dat"), &b).unwrap();
        let me = "00112233445566778899AABBCCDDEEFF";
        let data = || nbt_file(&d.join("level.dat")).unwrap()["Data"].as_compound().unwrap().clone();
        from_server(&d, "Ours \u{e9}", me).unwrap();
        assert!(data()["LevelName"].as_str() == Some("Ours \u{e9}") && data().contains_key("Player"), "someone who never joined keeps their place");
        std::fs::write(d.join("playerdata/00112233-4455-6677-8899-aabbccddeeff.dat"), "").unwrap();
        from_server(&d, "Ours", me).unwrap();
        assert!(data()["LevelName"].as_str() == Some("Ours") && !data().contains_key("Player") && data().contains_key("hardcore"));
        // A new host who never played here doesn't become the last one.
        b.clear();
        b.extend([10, 0, 0, 10, 0, 4]);
        b.extend(b"Data");
        b.extend([10, 0, 6]);
        b.extend(b"Player");
        b.push(0);
        b.extend([11, 0, 17]);
        b.extend(b"singleplayer_uuid");
        b.extend([0, 0, 0, 4]);
        b.extend([7; 16]);
        b.extend([0, 0]);
        std::fs::write(d.join("level.dat"), &b).unwrap();
        hand_over(&d, "Ours", "ffffffff00000000000000000000000a", true).unwrap();
        assert!(!data().contains_key("Player") && matches!(&data()["singleplayer_uuid"], Nbt::IntArray(a) if *a == [-1, 0, 0, 10]));
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A chunk with stone up to y -49 (section -4, below zero) and one pillar of a mod's block.
    fn chunk(keys: [&str; 3]) -> Vec<u8> {
        let palette = ["minecraft:air", "minecraft:stone", "mod:odd_stone_thing"];
        let mut data = vec![0u64; 256];
        for i in 0..4096usize {
            let v = if i < 16 * 256 && i / 256 < 15 { 1 } else if i % 256 == 0 { 2 } else { 0 };
            data[i / 16] |= (v as u64) << (i % 16 * 4);
        }
        let mut c = vec![10, 0, 0];
        named(&mut c, 3, "DataVersion");
        c.extend(5023i32.to_be_bytes());
        named(&mut c, 9, "sections");
        c.push(10);
        c.extend(1i32.to_be_bytes());
        named(&mut c, 1, "Y");
        c.push(-4i8 as u8);
        named(&mut c, 10, "block_states");
        named(&mut c, 12, "data");
        c.extend(256i32.to_be_bytes());
        data.iter().for_each(|v| c.extend(v.to_be_bytes()));
        named(&mut c, 9, "palette");
        c.push(10);
        c.extend(3i32.to_be_bytes());
        for (p, key) in palette.iter().zip(keys) {
            named(&mut c, 8, key);
            word(&mut c, p);
            c.push(0);
        }
        c.extend([0, 0, 0]);
        c
    }
    /// One region holding the chunk at 0, 0, stored without compression.
    fn world(name: &str, body: &[u8], kind: u8) -> PathBuf {
        let w = std::env::temp_dir().join(format!("overgrove-saves-{name}-{}", std::process::id()));
        std::fs::create_dir_all(w.join("region")).unwrap();
        let mut f = vec![0u8; 8192];
        f[..4].copy_from_slice(&[0, 0, 2, 4]);
        f.extend((body.len() as u32 + 1).to_be_bytes());
        f.push(kind);
        f.extend(body);
        f.resize(8192 + 4 * 4096, 0);
        std::fs::write(w.join("region/r.0.0.mca"), f).unwrap();
        w
    }

    #[test]
    fn a_chunk_is_read_from_above_and_cut_into_an_island() {
        for (n, keys) in [["Name"; 3], ["", "", "id"]].into_iter().enumerate() {
            let w = world(&format!("good{n}"), &chunk(keys), 3);
            let mut r = Region::open(&Dim::Overworld.regions(&w), 0, 0).unwrap();
            let nbt = r.chunk(0, 0).unwrap();
            let s = sections(&nbt).unwrap();
            let top = surface(&s, Dim::Overworld);
            assert_eq!((top[1].name, top[1].y), ("minecraft:stone", -50));
            assert_eq!((top[0].name, top[0].y), ("mod:odd_stone_thing", -49));
            let t = tile(&Dim::Overworld.regions(&w), Dim::Overworld, 0, 0, &mut Colours::default()).unwrap();
            assert_eq!((t.px[3], t.px[(PX - 1) * 4 + 3]), (255, 0));
            let f = island(&w, Dim::Overworld, 8, 8, "forest", Path::new("nowhere")).unwrap();
            assert!(f.replace && f.spawn == Some([0, -1, 0]));
            assert!(f.edits.iter().all(|e| e.x.abs() <= R && e.z.abs() <= R && (LOW..=HIGH).contains(&e.y)));
            assert!(f.edits.iter().any(|e| [e.x, e.y, e.z] == [0, -1, 0]) && !f.edits.iter().any(|e| [e.x, e.y, e.z] == [0, 0, 0]));
            assert!(!f.edits.iter().any(|e| [e.x, e.y, e.z] == [-4, -2, -4]), "buried blocks are left out");
            assert!(f.edits.iter().all(|e| !e.block.contains(':')));
            std::fs::remove_dir_all(w).unwrap();
        }
    }

    #[test]
    fn chunks_with_all_their_blocks_are_shown() {
        assert!(["minecraft:full", "full", "minecraft:initialize_light", "features"].into_iter().all(whole));
        assert!(!["minecraft:terrain", "minecraft:noise_biomes", "structure_starts", "carvers"].into_iter().any(whole));
    }

    #[test]
    fn damaged_files_give_nothing_and_do_no_harm() {
        let good = chunk(["Name"; 3]);
        for (i, (body, kind)) in [(&good[..good.len() / 2], 3), (&good[..], 2), (&[0xff; 40][..], 1), (&b"LZ4Block\x20\xff\xff\xff\x7f\x01\0\0\0"[..], 4), (&good[..], 99)].into_iter().enumerate() {
            let w = world(&format!("bad{i}"), body, kind);
            let dir = Dim::Overworld.regions(&w);
            assert!(tile(&dir, Dim::Overworld, 0, 0, &mut Colours::default()).is_none(), "case {i}");
            assert!(island(&w, Dim::Overworld, 8, 8, "forest", Path::new("nowhere")).is_err());
            std::fs::write(Region::path(&dir, 0, 0), [1; 100]).unwrap();
            assert!(Region::open(&dir, 0, 0).is_none());
            std::fs::write(Region::path(&dir, 0, 0), vec![0xff; 8192]).unwrap();
            assert!(Region::open(&dir, 0, 0).unwrap().chunk(3, 3).is_none());
            std::fs::remove_dir_all(w).unwrap();
        }
    }

    #[test]
    fn lz4_blocks_are_read() {
        // "abcabcabcabc": three literals, then nine bytes from three back.
        let packed = [0x35, b'a', b'b', b'c', 3, 0];
        let mut d = b"LZ4Block".to_vec();
        d.push(0x20);
        d.extend(6u32.to_le_bytes());
        d.extend(12u32.to_le_bytes());
        d.extend([0; 4]);
        d.extend(packed);
        d.extend(b"LZ4Block\x10\0\0\0\0\0\0\0\0\0\0\0\0");
        assert_eq!(lz4(&d).unwrap(), b"abcabcabcabc");
    }

    #[test]
    fn places_come_from_both_kinds_of_level_dat() {
        let w = std::env::temp_dir().join(format!("overgrove-level-{}", std::process::id()));
        std::fs::create_dir_all(&w).unwrap();
        let int = |c: &mut Vec<u8>, n: &str, v: i32| {
            named(c, 3, n);
            c.extend(v.to_be_bytes());
        };
        let mut c = vec![10, 0, 0];
        named(&mut c, 10, "Data");
        named(&mut c, 8, "LevelName");
        word(&mut c, "Home");
        for (n, v) in [("SpawnX", 1), ("SpawnY", 2), ("SpawnZ", 3)] {
            int(&mut c, n, v);
        }
        named(&mut c, 10, "Player");
        for (n, v) in [("SpawnX", -4), ("SpawnY", 5), ("SpawnZ", 6), ("Dimension", -1)] {
            int(&mut c, n, v);
        }
        named(&mut c, 9, "Pos");
        c.push(6);
        c.extend(3i32.to_be_bytes());
        [-0.5f64, 70.0, 9.9].iter().for_each(|v| c.extend(v.to_be_bytes()));
        c.extend([0, 0, 0]);
        std::fs::write(w.join("level.dat"), c).unwrap();
        let l = level(&w);
        assert_eq!((l.name.as_str(), l.spawn, l.bed, l.player), ("Home", Some((Dim::Overworld, [1, 2, 3])), Some((Dim::Overworld, [-4, 5, 6])), Some((Dim::Nether, [-1, 70, 9]))));
        std::fs::remove_dir_all(w).unwrap();
    }

    #[test]
    fn unknown_blocks_become_plain_ones() {
        let has = |n: &str| matches!(n, "stone" | "oak_planks" | "glass");
        let p = |n| plain(n, &has);
        assert_eq!(p("minecraft:oak_stairs").as_deref(), Some("oak_planks"));
        assert_eq!(p("create:andesite_casing_stone").as_deref(), Some("stone"));
        assert_eq!(p("mod:fancy_log").as_deref(), Some("oak_log"));
        assert_eq!(p("minecraft:glass_pane").as_deref(), Some("glass"));
        assert_eq!(p("minecraft:oak_door"), None);
        assert_eq!(p("minecraft:leaf_litter"), None);
        assert!(p("mod:../../x").is_some_and(|n| !n.contains('/')));
    }
}

//! The public server list and the island gallery: two files in the repository, changed only by its owner.
//! Everything in them is still treated as untrusted: a bad entry is left out, never the whole list.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{app::PLACES, tex, world::{FACES, IslandFile, Tiles}};

/// Bytes: a list, an island, a preview picture.
pub const MOST_LIST: u64 = 1 << 20;
pub const MOST_ISLAND: u64 = 2 << 20;
pub const MOST_PREVIEW: u64 = 512 << 10;
const MOST_ENTRIES: usize = 500;

#[derive(Clone, Debug, PartialEq)]
pub struct Server {
    pub name: String,
    pub address: String,
    pub description: String,
    pub versions: String,
    pub language: String,
    pub tags: Vec<String>,
    pub website: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Island {
    pub name: String,
    pub maker: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
    pub preview: String,
}

/// One line of at most `most` letters, with nothing that hides or turns text around.
fn text(v: &Value, key: &str, most: usize) -> Option<String> {
    let s = v.get(key)?.as_str()?.trim();
    let odd = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    (!s.is_empty() && s.chars().count() <= most && !s.contains(odd)).then(|| s.to_string())
}

/// "host" or "host:port", nothing else.
fn address(s: &str) -> bool {
    let (host, port) = s.split_once(':').map_or((s, None), |(h, p)| (h, Some(p)));
    let label = |l: &str| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    host.len() <= 253 && host.contains('.') && host.split('.').all(label) && port.is_none_or(|p| p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|n| n > 0))
}

/// A file's own name, without any way to another folder.
fn file_name(s: &str, ending: &str) -> bool {
    s.strip_suffix(ending).is_some_and(|stem| !stem.is_empty() && s.len() <= 80 && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}

fn entries(data: &[u8], key: &str) -> Option<Vec<Value>> {
    if data.len() as u64 > MOST_LIST {
        return None;
    }
    let mut all: Value = serde_json::from_slice(data).ok()?;
    match all.get_mut(key)?.take() {
        Value::Array(mut a) => {
            a.truncate(MOST_ENTRIES);
            Some(a)
        }
        _ => None,
    }
}

pub fn servers(data: &[u8]) -> Option<Vec<Server>> {
    let one = |v: &Value| {
        let website = match v.get("website") {
            None | Some(Value::Null) => None,
            Some(w) if w.as_str() == Some("") => None,
            Some(_) => Some(text(v, "website", 200).filter(|w| w.starts_with("https://") && !w.contains(char::is_whitespace))?),
        };
        let tags = v.get("tags")?.as_array()?;
        let tags: Vec<String> = tags.iter().filter_map(|t| text(&serde_json::json!({ "t": t }), "t", 20)).take(6).collect();
        Some(Server {
            name: text(v, "name", 40)?,
            address: text(v, "address", 260).filter(|a| address(a))?,
            description: text(v, "description", 200)?,
            versions: text(v, "versions", 40)?,
            language: text(v, "language", 30)?,
            tags,
            website,
        })
    };
    Some(entries(data, "servers")?.iter().filter_map(one).collect())
}

pub fn islands(data: &[u8]) -> Option<Vec<Island>> {
    let one = |v: &Value| {
        Some(Island {
            name: text(v, "name", 40)?,
            maker: text(v, "maker", 32)?,
            file: text(v, "file", 80).filter(|f| file_name(f, ".json"))?,
            size: v.get("size")?.as_u64().filter(|n| (1..=MOST_ISLAND).contains(n))?,
            sha256: text(v, "sha256", 64).filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))?.to_ascii_lowercase(),
            preview: text(v, "preview", 80).filter(|f| file_name(f, ".png"))?,
        })
    };
    Some(entries(data, "islands")?.iter().filter_map(one).collect())
}

/// The downloaded island, only when it is exactly the file the list names and holds nothing strange.
pub fn island(data: &[u8], of: &Island) -> Result<IslandFile, String> {
    if data.len() as u64 != of.size || crate::update::sha256(data).as_deref() != Some(of.sha256.as_str()) {
        return Err("The download didn't match the list, so it wasn't used.".into());
    }
    let bad = || "That file isn't a valid Overgrove island.".to_string();
    let f: IslandFile = serde_json::from_slice(data).map_err(|_| bad())?;
    // A block's name picks a picture file, and an island holds at most 255 kinds.
    let block = |b: &str| b.len() <= 64 && b.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'@');
    let near = |p: [i32; 3]| p.iter().all(|v| v.unsigned_abs() <= 64);
    let kinds: std::collections::HashSet<&str> = f.edits.iter().map(|e| e.block.as_str()).collect();
    let fine = (f.biome.is_empty() || PLACES.iter().any(|p| p.0 == f.biome)) && f.edits.len() <= 40_000 && kinds.len() <= 150 && f.edits.iter().all(|e| block(&e.block) && near([e.x, e.y, e.z])) && f.spawn.is_none_or(near);
    if fine { Ok(f) } else { Err(bad()) }
}

pub fn url(file: &str) -> Option<String> {
    (!crate::config::REPOSITORY.is_empty()).then(|| format!("https://raw.githubusercontent.com/{}/main/lists/{file}", crate::config::REPOSITORY))
}

/// Where the copy for offline use is.
pub fn kept(root: &Path, file: &str) -> PathBuf {
    root.join("lists").join(file)
}

/// What was kept the last time, if it is still readable.
pub fn read(path: &Path, most: u64) -> Option<Vec<u8>> {
    std::fs::metadata(path).is_ok_and(|m| m.len() <= most).then(|| std::fs::read(path).ok()).flatten()
}

pub fn keep(path: &Path, data: &[u8]) {
    // A copy that can't be written only means downloading it again.
    let part = path.with_extension("part");
    let _ = path.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(&part, data).and_then(|()| std::fs::rename(&part, path));
}

/// A small picture of an island, seen from one corner. Each face is its block's average colour: no game picture goes into the file.
pub fn preview(file: &IslandFile, textures: &Path) -> tex::Image {
    const W: usize = 480;
    const H: usize = 300;
    let mut tiles = Tiles::default();
    let mesh = crate::world::island_with_edits(&file.biome, &file.edits, file.replace, &mut tiles);
    // Average colour, and nothing for a picture that is mostly holes: torches and grass tufts.
    let colours: Vec<Option<[f32; 3]>> = tiles
        .names
        .iter()
        .map(|n| {
            let i = tex::tile(textures, n);
            let solid: Vec<&[u8]> = i.px.chunks_exact(4).filter(|p| p[3] > 127).collect();
            (solid.len() * 3 > i.px.len() / 4).then(|| [0, 1, 2].map(|k| solid.iter().map(|p| p[k] as f32).sum::<f32>() / solid.len() as f32))
        })
        .collect();
    // Across, down, and how near.
    let see = |p: [i16; 3]| {
        let [x, y, z] = p.map(|v| v as f32 / 256.0);
        [(x - z) * 0.866, (x + z) * 0.5 - y, x + y + z]
    };
    let quads: Vec<([[f32; 3]; 4], [f32; 3])> = [&mesh.land, &mesh.water]
        .iter()
        .flat_map(|m| m.v.chunks_exact(4))
        .filter_map(|q| {
            let c = (*colours.get(q[0].layer as usize)?)?;
            let n = FACES.get(q[0].normal as usize)?.0;
            let lit = (if n[1] > 0 { 1.0 } else if n[0] != 0 { 0.62 } else { 0.8 }) * (q.iter().map(|v| v.light as f32).sum::<f32>() / 1020.0).max(0.35);
            Some(([0, 1, 2, 3].map(|k| see(q[k].pos)), c.map(|v| v * lit)))
        })
        .collect();
    let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in quads.iter().flat_map(|q| q.0) {
        for k in 0..2 {
            (low[k], high[k]) = (low[k].min(p[k]), high[k].max(p[k]));
        }
    }
    let scale = ((W - 16) as f32 / (high[0] - low[0]).max(1.0)).min((H - 16) as f32 / (high[1] - low[1]).max(1.0));
    let off = [0, 1].map(|k| ([W, H][k] as f32 - (high[k] + low[k]) * scale) / 2.0);
    let mut px = vec![0u8; W * H * 4];
    let mut near = vec![f32::MIN; W * H];
    for (q, c) in quads {
        let q = q.map(|p| [p[0] * scale + off[0], p[1] * scale + off[1], p[2]]);
        for [a, b, d] in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
            let area = (b[0] - a[0]) * (d[1] - a[1]) - (b[1] - a[1]) * (d[0] - a[0]);
            if area.abs() < 1e-3 {
                continue;
            }
            let span = |k: usize, most: usize| (a[k].min(b[k]).min(d[k]).floor().max(0.0) as usize)..(a[k].max(b[k]).max(d[k]).ceil().max(0.0) as usize).min(most);
            for y in span(1, H) {
                for x in span(0, W) {
                    let at = [x as f32 + 0.5, y as f32 + 0.5];
                    let side = |p: [f32; 3], r: [f32; 3]| ((r[0] - p[0]) * (at[1] - p[1]) - (r[1] - p[1]) * (at[0] - p[0])) / area;
                    let w = [side(b, d), side(d, a), side(a, b)];
                    if w.iter().any(|w| *w < -1e-4) {
                        continue;
                    }
                    let z = w[0] * a[2] + w[1] * b[2] + w[2] * d[2];
                    let i = y * W + x;
                    if z > near[i] {
                        near[i] = z;
                        px[i * 4..i * 4 + 4].copy_from_slice(&[c[0] as u8, c[1] as u8, c[2] as u8, 255]);
                    }
                }
            }
        }
    }
    tex::Image { w: W as u32, h: H as u32, px }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_servers_are_left_out_one_by_one() {
        let good = serde_json::json!({"name": "Made up", "address": "play.example.com:25566", "description": "For tests", "versions": "26.4", "language": "English", "tags": ["survival"], "website": "https://example.com"});
        let with = |k: &str, v: &str| {
            let mut s = good.clone();
            s[k] = v.into();
            s
        };
        let all = serde_json::json!({"servers": [good, 7, with("address", "world:x"), with("address", "a.b:0"), with("address", "https://a.b"), with("website", "http://example.com"), with("name", "a\u{202e}b"), with("description", &"x".repeat(201))]});
        let got = servers(all.to_string().as_bytes()).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].tags, ["survival"]);
        assert!(servers(b"<html>").is_none());
        assert!(servers(&vec![b' '; MOST_LIST as usize + 1]).is_none());
    }

    #[test]
    fn a_wrong_sha256_or_a_path_is_refused() {
        let data = br#"{"version":1,"biome":"forest","edits":[{"x":0,"y":0,"z":0,"block":"stone"}]}"#;
        let entry = serde_json::json!({"name": "Made up", "maker": "Tester", "file": "made-up.json", "size": data.len(), "sha256": crate::update::sha256(data).unwrap(), "preview": "made-up.png"});
        let list = |k: &str, v: &str| {
            let mut e = entry.clone();
            e[k] = v.into();
            islands(serde_json::json!({ "islands": [e] }).to_string().as_bytes()).unwrap()
        };
        let good = list("maker", "Tester");
        assert!(island(data, &good[0]).is_ok());
        assert!(island(data, &list("sha256", &"0".repeat(64))[0]).is_err());
        for path in ["../a.json", "a/b.json", "a\\b.json", "c:a.json", ".json", "a.exe"] {
            assert!(list("file", path).is_empty() && list("preview", path).is_empty(), "{path}");
        }
        let with = |block: &str| {
            let sly = String::from_utf8_lossy(data).replace("stone", block).into_bytes();
            let of = Island { size: sly.len() as u64, sha256: crate::update::sha256(&sly).unwrap(), ..good[0].clone() };
            island(&sly, &of)
        };
        assert!(with("No Block").is_err());
        // Reading the file already turns a path into stone.
        assert_eq!(with("../x").unwrap().edits[0].block, "stone");
    }
}

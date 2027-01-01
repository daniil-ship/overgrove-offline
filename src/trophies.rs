//! Things on an instance's island for what the player did, told by the worlds' stats and advancements.
use crate::world::{Ground, Mesh, Tiles};
use serde_json::Value;
use std::{fs, path::Path};

enum Shape {
    Cube,
    Cake,
    Table,
    Egg,
    Beacon,
    Bell,
}
pub struct Trophy {
    pub words: &'static str,
    side: &'static str,
    top: &'static str,
    shape: Shape,
    /// Advancement ids, and the names they had before 1.12.
    done: &'static [&'static str],
    /// A statistic and how much of it earns this.
    stat: Option<(&'static str, u64)>,
}
const fn t(words: &'static str, side: &'static str, top: &'static str, shape: Shape, done: &'static [&'static str], stat: Option<(&'static str, u64)>) -> Trophy {
    Trophy { words, side, top, shape, done, stat }
}
/// Proudest first: they get the best spots.
pub const ALL: [Trophy; 15] = [
    t("Dragon egg: you beat the Ender Dragon", "dragon_egg", "dragon_egg", Shape::Egg, &["end/kill_dragon", "achievement.theEnd2"], None),
    t("Beacon: you lit a beacon", "beacon", "beacon", Shape::Beacon, &["nether/create_beacon", "achievement.fullBeacon"], None),
    t("Netherite block: you made a netherite ingot", "netherite_block", "netherite_block", Shape::Cube, &["nether/netherite_armor"], Some(("crafted:netherite_ingot", 1))),
    t("Diamond block: you found diamonds", "diamond_block", "diamond_block", Shape::Cube, &["story/mine_diamond", "achievement.diamonds"], None),
    t("Cake: you played a whole Minecraft day", "cake_side", "cake_top", Shape::Cake, &[], Some(("play", 24_000))),
    t("Jukebox: you played for ten hours", "jukebox_side", "jukebox_top", Shape::Cube, &[], Some(("play", 720_000))),
    t("End stone: you reached the End", "end_stone", "end_stone", Shape::Cube, &["story/enter_the_end", "achievement.theEnd"], None),
    t("Obsidian: you went to the Nether", "obsidian", "obsidian", Shape::Cube, &["story/enter_the_nether", "achievement.portal"], None),
    t("Bell: you saved a village from a raid", "bell_side", "bell_top", Shape::Bell, &["adventure/hero_of_the_village"], None),
    t("Enchanting table: you enchanted something", "enchanting_table_side", "enchanting_table_top", Shape::Table, &["story/enchant_item", "achievement.enchantments"], None),
    t("Emerald block: you traded with a villager", "emerald_block", "emerald_block", Shape::Cube, &["adventure/trade"], Some(("traded_with_villager", 1))),
    t("Target: you defeated 100 mobs", "target_side", "target_top", Shape::Cube, &[], Some(("mob_kills", 100))),
    t("Prismarine: you caught a fish", "prismarine", "prismarine", Shape::Cube, &["husbandry/fishy_business"], Some(("fish_caught", 1))),
    t("Iron block: you smelted iron", "iron_block", "iron_block", Shape::Cube, &["story/smelt_iron", "achievement.acquireIron"], None),
    t("Hay bale: you planted your first crop", "hay_block_side", "hay_block_top", Shape::Cube, &["husbandry/plant_seed", "achievement.makeBread"], None),
];

/// What one world's files say: a bit per trophy that an advancement earns, and the counts.
#[derive(Default)]
struct Tally {
    got: u16,
    counts: [u64; ALL.len()],
}
/// Every JSON file in a folder, within bounds. A broken one says nothing.
fn jsons(dir: &Path, mut each: impl FnMut(Value)) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten().take(16) {
        let fits = e.metadata().is_ok_and(|m| m.is_file() && m.len() <= 4 << 20);
        if fits && e.path().extension().is_some_and(|x| x == "json") {
            if let Some(v) = fs::read(e.path()).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
                each(v);
            }
        }
    }
}
/// A statistic by its name since 1.13, or before it.
fn count(v: &Value, name: &str) -> u64 {
    let custom = |n: &str| v["stats"]["minecraft:custom"][format!("minecraft:{n}")].as_u64();
    let found = match name {
        "play" => custom("play_time").or_else(|| custom("play_one_minute")).or_else(|| v["stat.playOneMinute"].as_u64()),
        "mob_kills" => custom(name).or_else(|| v["stat.mobKills"].as_u64()),
        "fish_caught" => custom(name).or_else(|| v["stat.fishCaught"].as_u64()),
        "traded_with_villager" => custom(name).or_else(|| v["stat.tradedWithVillager"].as_u64()),
        _ => name.strip_prefix("crafted:").and_then(|item| v["stats"]["minecraft:crafted"][format!("minecraft:{item}")].as_u64()),
    };
    found.unwrap_or(0)
}
/// The trophies earned in any world of this saves folder, one bit each.
pub fn read(saves: &Path) -> u16 {
    let mut all = Tally::default();
    for w in fs::read_dir(saves).into_iter().flatten().flatten().take(200) {
        let w = w.path();
        // Since 26.1 both live under players/.
        for at in [w.clone(), w.join("players")] {
            jsons(&at.join("stats"), |v| {
                for (n, t) in ALL.iter().enumerate() {
                    if let Some((name, _)) = t.stat {
                        all.counts[n] = all.counts[n].saturating_add(count(&v, name));
                    }
                    if t.done.iter().any(|d| d.starts_with("achievement.") && v[*d].as_u64().is_some_and(|x| x > 0)) {
                        all.got |= 1 << n;
                    }
                }
            });
            jsons(&at.join("advancements"), |v| {
                for (n, t) in ALL.iter().enumerate() {
                    if t.done.iter().any(|d| v[format!("minecraft:{d}")]["done"] == true) {
                        all.got |= 1 << n;
                    }
                }
            });
        }
    }
    ALL.iter().enumerate().filter(|(n, t)| t.stat.is_some_and(|(_, need)| all.counts[*n] >= need)).fold(all.got, |m, (n, _)| m | 1 << n)
}

/// A free spot for every trophy earned: flat ground near the player, clear of the portal, the path to it and the animals.
pub fn place(mask: u16, ground: &Ground, player: [i32; 2], animals: &[[i32; 2]]) -> Vec<(usize, [i32; 3])> {
    let near = |a: [i32; 2], b: [i32; 2], n: i32| (a[0] - b[0]).abs() <= n && (a[1] - b[1]).abs() <= n;
    let base = ground.at(player).unwrap_or(0);
    let mut spots: Vec<[i32; 3]> = (-9..=9)
        .flat_map(|x| (-9..=9).map(move |z| [player[0] + x, player[1] + z]))
        .filter_map(|p| {
            let y = ground.at(p)?;
            let level = [[1, 0], [0, 1], [-1, 0], [0, -1]].iter().all(|d| ground.at([p[0] + d[0], p[1] + d[1]]).is_some_and(|n| (n - y).abs() <= 1));
            let portal = (-2..=3).contains(&p[0]) && (-6..=0).contains(&p[1]);
            (level && (y - base).abs() <= 3 && !portal && !near(p, player, 1) && !animals.iter().any(|a| near(p, *a, 0))).then_some([p[0], y, p[1]])
        })
        .collect();
    // A loose ring around the player, filled from the front. Where a plant grows only if there is nowhere else: it would grow through.
    spots.sort_by_key(|s| {
        let (x, z) = ((s[0] - player[0]) as f32, (s[2] - player[1]) as f32);
        (!ground.bare([s[0], s[2]]), ((x.hypot(z) - 4.0).abs() * 10.0 - z * 2.0 + x.abs()) as i32)
    });
    let mut out: Vec<(usize, [i32; 3])> = vec![];
    for n in (0..ALL.len()).filter(|n| mask & 1 << n != 0) {
        let free = |gap: i32| spots.iter().find(|s| !out.iter().any(|(_, o)| near([o[0], o[2]], [s[0], s[2]], gap)));
        // A small island holds them shoulder to shoulder.
        if let Some(s) = free(1).or_else(|| free(0)) {
            out.push((n, *s));
        }
    }
    out
}

/// A small model standing on y = 0, centred.
pub fn mesh(n: usize, tiles: &mut Tiles) -> Mesh {
    let t = &ALL[n];
    let (side, top) = (tiles.id(t.side), tiles.id(t.top));
    let mut m = Mesh::default();
    const ALL_OF_IT: [u8; 4] = [0, 0, 16, 16];
    // A box with the parts of the pictures that belong on it.
    let mut put = |a: [f32; 3], b: [f32; 3], side: (u16, [u8; 4]), top: (u16, [u8; 4])| m.boxed([-0.5, 0.0, -0.5], a, b, side, top);
    // A box as wide as it is deep, `r` from its middle: it shows what the game shows at that place in the block.
    let at = |r: u8, low: u8, high: u8, layer: u16| {
        let (wide, edge) = (r * 2, 8 - r);
        ([edge as f32, low as f32, edge as f32], [(8 + r) as f32, high as f32, (8 + r) as f32], (layer, [edge, 16 - high, wide, high - low]), (layer, [edge, edge, wide, wide]))
    };
    match t.shape {
        Shape::Cube => put([3.0, 0.0, 3.0], [13.0, 10.0, 13.0], (side, ALL_OF_IT), (top, ALL_OF_IT)),
        Shape::Cake => {
            let (a, b, s, _) = at(7, 0, 8, side);
            put(a, b, s, (top, [1, 1, 14, 14]));
        }
        Shape::Table => put([1.0, 0.0, 1.0], [15.0, 10.5, 15.0], (side, [0, 4, 16, 12]), (top, ALL_OF_IT)),
        Shape::Egg => {
            for (r, low, high) in [(5, 0, 1), (6, 1, 3), (7, 3, 8), (6, 8, 11), (5, 11, 13), (4, 13, 14), (3, 14, 15), (2, 15, 16)] {
                let (a, b, s, t) = at(r, low, high, side);
                put(a, b, s, t);
            }
        }
        Shape::Beacon => {
            let (a, b, s, t) = at(6, 0, 3, tiles.id("obsidian"));
            put(a, b, s, t);
            put([3.0, 3.0, 3.0], [13.0, 13.0, 13.0], (side, ALL_OF_IT), (top, ALL_OF_IT));
        }
        // Its pictures are only 8 wide: the bell itself, and the rim below it.
        Shape::Bell => {
            put([2.0, 0.0, 2.0], [14.0, 3.0, 14.0], (side, [0, 7, 8, 2]), (top, [0, 0, 8, 8]));
            put([3.5, 3.0, 3.5], [12.5, 13.5, 12.5], (side, [1, 0, 6, 7]), (top, [1, 1, 6, 6]));
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earned_from_old_and_new_layouts_and_broken_files_say_nothing() {
        let d = std::env::temp_dir().join(format!("overgrove-trophies-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for p in ["a/players/stats", "a/players/advancements", "b/stats", "c/advancements"] {
            fs::create_dir_all(d.join(p)).unwrap();
        }
        fs::write(d.join("a/players/stats/u.json"), r#"{"stats":{"minecraft:custom":{"minecraft:play_time":20000}}}"#).unwrap();
        fs::write(d.join("a/players/advancements/u.json"), r#"{"minecraft:end/kill_dragon":{"done":true},"minecraft:story/mine_diamond":{"done":false}}"#).unwrap();
        fs::write(d.join("b/stats/u.json"), r#"{"stat.playOneMinute":5000,"achievement.portal":1}"#).unwrap();
        fs::write(d.join("c/advancements/u.json"), "{ broken").unwrap();
        let got = read(&d);
        let has = |word: &str| got & 1 << ALL.iter().position(|t| t.words.starts_with(word)).unwrap() != 0;
        assert!(has("Dragon") && has("Cake") && has("Obsidian") && !has("Diamond") && !has("Jukebox"));
        assert_eq!(got.count_ones(), 3);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn pictures_fit_their_boxes() {
        // The clear part of a picture must never end up on a trophy.
        for (word, [x0, y0, x1, y1]) in [("Cake", [1, 1, 15, 16]), ("Enchanting", [0, 0, 16, 16]), ("Bell", [0, 0, 8, 9])] {
            let n = ALL.iter().position(|t| t.words.starts_with(word)).unwrap();
            let m = mesh(n, &mut Tiles::default());
            assert!(m.v.iter().all(|v| (x0..=x1).contains(&v.uv[0]) && (y0..=y1).contains(&v.uv[1])), "{word}");
            let low = m.v.iter().filter(|v| v.normal > 1).map(|v| v.uv[1]).min().unwrap();
            assert_eq!(low, match word { "Cake" => 8, "Enchanting" => 4, _ => 0 });
        }
    }

    #[test]
    fn every_biome_has_room_for_all_of_them() {
        for biome in ["forest", "cherry", "snow", "desert", "reef", "deep"] {
            let ground = crate::world::island(biome, &mut Tiles::default()).ground;
            let got = place(0x7FFF, &ground, [0, 0], &[[4, 3]]);
            assert_eq!(got.len(), ALL.len(), "{biome}");
            for (i, (_, p)) in got.iter().enumerate() {
                assert!(p[0].abs().max(p[2].abs()) > 1 && !((-2..=3).contains(&p[0]) && (-6..=0).contains(&p[2])) && [p[0], p[2]] != [4, 3]);
                assert!(got[..i].iter().all(|(_, o)| o != p));
            }
        }
    }
}

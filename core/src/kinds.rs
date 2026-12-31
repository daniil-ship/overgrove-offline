//! Sorting Minecraft's versions into kinds, and the experiments Mojang keeps outside its list.
use crate::{
    meta::VersionInfo,
    net::{self, Job},
};
use std::{fs, io::Read, path::Path, sync::atomic::AtomicBool};

/// Each kind of version with its name, in the order they are offered.
pub const KINDS: [(&str, &str); 8] = [
    ("release", "Releases"),
    ("pre", "Pre-releases"),
    ("snapshot", "Snapshots"),
    ("fools", "April Fools"),
    ("experiment", "Experiments"),
    ("old_beta", "Beta"),
    ("old_alpha", "Alpha"),
    ("older", "Before Alpha"),
];
const FOOLS: [&str; 9] = ["15w14a", "1.RV-Pre1", "3D Shareware v1.34", "20w14infinite", "22w13oneblockatatime", "23w13a_or_b", "24w14potato", "25w14craftmine", "26w14a"];

/// Mojang calls most of them "snapshot". Their names say more.
pub(crate) fn kind_of(id: &str, mojang: &str) -> &'static str {
    match mojang {
        "release" => "release",
        "old_beta" => "old_beta",
        "old_alpha" if id.starts_with('a') => "old_alpha",
        "old_alpha" => "older",
        _ if FOOLS.contains(&id) => "fools",
        // A plain number, such as 1.7.1, was a release that got replaced before everyone had it.
        _ if ["-pre", "-rc", " Pre-Release"].iter().any(|p| id.contains(p)) || id.bytes().all(|b| b.is_ascii_digit() || b == b'.') => "pre",
        _ => "snapshot",
    }
}

/// Minecraft has a demo mode since the middle of 2013: 1.6, or the snapshot 13w23a.
pub fn has_demo(id: &str) -> bool {
    let n: Vec<u32> = id.split(|c: char| !c.is_ascii_digit()).map_while(|n| n.parse().ok()).collect();
    match n[..] {
        [1, minor, ..] => minor >= 6,
        [13, week, ..] => week >= 23,
        [year, ..] => year > 13,
        _ => false,
    }
}

/// Name, host and path. Mojang posted these on its site only, and the path has the checksum.
/// shortcut: a new experiment needs a new line here, as there is no list of them to ask.
const EXPERIMENTS: [(&str, &str, &str); 28] = [
    ("1.21.11_unobfuscated", "piston-data", "v1/objects/82332dfb17146de34cb7a36d2b910e3b2009191a/1_21_11_unobfuscated.zip"),
    ("1.21.11-rc3_unobfuscated", "piston-data", "v1/objects/7abe399a1b3c07754c5dc3ec4e5c6f50ee03c10e/1_21_11-rc3_unobfuscated.zip"),
    ("1.21.11-rc2_unobfuscated", "piston-data", "v1/objects/fb70de3ae3e19825622b7687d2fd783d78c4b05f/1_21_11-rc2_unobfuscated.zip"),
    ("1.21.11-rc1_unobfuscated", "piston-data", "v1/objects/38712002b9d02061e662b69c44753a47d24da516/1_21_11-rc1_unobfuscated.zip"),
    ("1.21.11-pre5_unobfuscated", "piston-data", "v1/objects/931df659128f913ce356d6036c318c5d9a039e85/1_21_11-pre5_unobfuscated.zip"),
    ("1.21.11-pre4_unobfuscated", "piston-data", "v1/objects/834666571f1e1374923b73f4baec4203d44e9c0d/1_21_11-pre4_unobfuscated.zip"),
    ("1.21.11-pre3_unobfuscated", "piston-data", "v1/objects/7717a481468cc33d2414d82ee9c0450f56264db0/1_21_11-pre3_unobfuscated.zip"),
    ("1.21.11-pre2_unobfuscated", "piston-data", "v1/objects/528731e05b7be26c90fedf8f2ef6470abb0d1994/1_21_11-pre2_unobfuscated.zip"),
    ("1.21.11-pre1_unobfuscated", "piston-data", "v1/objects/f98a0c053a8246cce12f8f29f2ba4ce00872fd53/1_21_11-pre1_unobfuscated.zip"),
    ("25w46a_unobfuscated", "piston-data", "v1/objects/f9c5e4f9c1469296299635b498438e94d312f0c6/25w46a_unobfuscated.zip"),
    ("25w45a_unobfuscated", "piston-data", "v1/objects/de334d80d9ddc5abb94c611b8ad10f9125c4c421/25w45a_unobfuscated.zip"),
    ("1.19_deep_dark_experimental_snapshot-1", "launcher", "v1/objects/b1e589c1d6ed73519797214bc796e53f5429ac46/1_19_deep_dark_experimental_snapshot-1.zip"),
    ("1.18_experimental-snapshot-7", "launcher", "v1/objects/ab4ecebb133f56dd4c4c4c3257f030a947ddea84/1_18_experimental-snapshot-7.zip"),
    ("1.18_experimental-snapshot-6", "launcher", "v1/objects/4697c84c6a347d0b8766759d5b00bc5a00b1b858/1_18_experimental-snapshot-6.zip"),
    ("1.18_experimental-snapshot-5", "launcher", "v1/objects/d9cb7f6fb4e440862adfb40a385d83e3f8d154db/1_18_experimental-snapshot-5.zip"),
    ("1.18_experimental-snapshot-4", "launcher", "v1/objects/b92a360cbae2eb896a62964ad8c06c3493b6c390/1_18_experimental-snapshot-4.zip"),
    ("1.18_experimental-snapshot-3", "launcher", "v1/objects/846648ff9fe60310d584061261de43010e5c722b/1_18_experimental-snapshot-3.zip"),
    ("1.18_experimental-snapshot-2", "launcher", "v1/objects/0adfe4f321aa45248fc88ac888bed5556633e7fb/1_18_experimental-snapshot-2.zip"),
    ("1.18_experimental-snapshot-1", "launcher", "v1/objects/231bba2a21e18b8c60976e1f6110c053b7b93226/1_18_experimental-snapshot-1.zip"),
    ("1.16_combat-6", "launcher", "experiments/combat/ea08f7eb1f96cdc82464e27c0f95d23965083cfb/1_16_combat-6.zip"),
    ("1.16_combat-5", "launcher", "experiments/combat/9b2b984d635d373564b50803807225c75d7fd447/1_16_combat-5.zip"),
    ("1.16_combat-3", "launcher", "experiments/combat/2557b99d95588505e988886220779087d7d6b1e9/1_16_combat-3.zip"),
    ("1.16_combat-0", "launcher", "experiments/combat/5a8ceec8681ed96ab6ecb9607fb5d19c8a755559/1_16_combat-0.zip"),
    ("1.15_combat-6", "launcher", "experiments/combat/52263d42a626b40c947e523128f7a195ec5af76a/1_15_combat-6.zip"),
    ("1.15_combat-1", "launcher", "experiments/combat/ac11ea96f3bb2fa2b9b76ab1d20cacb1b1f7ef60/1_15_combat-1.zip"),
    ("1.14_combat-3", "launcher", "experiments/combat/0f209c9c84b81c7d4c88b4632155b9ae550beb89/1_14_combat-3.zip"),
    ("1.14_combat-0", "launcher", "experiments/combat/d164bb6ecc5fca9ac02878c85f11befae61ac1ca/1_14_combat-0.zip"),
    ("1.14_combat-212796", "launcher", "experiments/combat/610f5c9874ba8926d5ae1bcce647e5f0e6e7c889/1_14_combat-212796.zip"),
];

/// Puts each experiment before the version it grew out of, as the list runs from new to old.
pub(crate) fn add_experiments(all: &mut Vec<VersionInfo>) {
    for (id, _, _) in EXPERIMENTS.iter().rev() {
        let from = id.split_once('_').map_or(*id, |p| p.0);
        let at = all.iter().position(|v| v.id == from || v.kind == "experiment" && v.id.split_once('_').is_some_and(|p| p.0 == from)).unwrap_or(all.len());
        all.insert(at, VersionInfo { id: id.to_string(), release: false, kind: "experiment" });
    }
}

/// An experiment's version file, out of the little archive Mojang posted.
pub(crate) fn experiment(root: &Path, id: &str) -> Option<Result<Vec<u8>, String>> {
    let (_, host, path) = EXPERIMENTS.iter().find(|e| e.0 == id)?;
    Some((|| {
        let sha1 = path.rsplit('/').nth(1).unwrap_or_default();
        let zip = root.join("meta/versions").join(format!("{id}.zip"));
        let job = Job { url: format!("https://{host}.mojang.com/{path}"), path: zip.clone(), sha1: Some(sha1.into()), size: 0 };
        if !job.present() {
            net::download(&job, &AtomicBool::new(false), &|_| {})?;
        }
        json_in(&zip).ok_or_else(|| format!("The file for Minecraft {id} is damaged. Try again."))
    })())
}

fn json_in(zip: &Path) -> Option<Vec<u8>> {
    let mut z = zip::ZipArchive::new(fs::File::open(zip).ok()?).ok()?;
    // Macs add a hidden twin of every file.
    let name = z.file_names().flatten().find(|n| n.ends_with(".json") && !n.rsplit('/').next().unwrap_or_default().starts_with('.')).map(|n| n.into_owned())?;
    let mut out = vec![];
    z.by_name(&name).ok()?.take(4 << 20).read_to_end(&mut out).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_sorted_into_kinds() {
        for (id, mojang, kind) in [
            ("26.4.1", "release", "release"), ("26.4-pre-2", "snapshot", "pre"), ("26.4-rc-1", "snapshot", "pre"), ("1.14 Pre-Release 1", "snapshot", "pre"), ("1.7.1", "snapshot", "pre"),
            ("26.4-snapshot-3", "snapshot", "snapshot"), ("13w16b", "snapshot", "snapshot"), ("26w14a", "snapshot", "fools"), ("1.RV-Pre1", "snapshot", "fools"), ("b1.7.3", "old_beta", "old_beta"),
            ("a1.2.6", "old_alpha", "old_alpha"), ("inf-20100618", "old_alpha", "older"), ("rd-132211", "old_alpha", "older"),
        ] {
            assert_eq!(kind_of(id, mojang), kind, "{id}");
        }
    }

    #[test]
    fn old_versions_have_no_demo() {
        for (id, demo) in [("26.4.1", true), ("1.6", true), ("1.21.11-rc3_unobfuscated", true), ("13w23b", true), ("26w14a", true), ("1.5.2", false), ("13w16b", false), ("b1.7.3", false), ("rd-132211", false)] {
            assert_eq!(has_demo(id), demo, "{id}");
        }
    }

    #[test]
    fn experiments_stand_beside_their_version() {
        let mut all: Vec<VersionInfo> = ["1.19", "1.18", "1.17"].map(|id| VersionInfo { id: id.into(), release: true, kind: "release" }).into();
        add_experiments(&mut all);
        let at = |id: &str| all.iter().position(|v| v.id == id).unwrap();
        assert!(at("1.18_experimental-snapshot-7") < at("1.18_experimental-snapshot-1") && at("1.18_experimental-snapshot-1") < at("1.18") && at("1.19") < at("1.18_experimental-snapshot-7"));
        assert_eq!(all.len(), 31);
        assert!(EXPERIMENTS.iter().all(|e| e.2.rsplit('/').nth(1).is_some_and(|h| h.len() == 40)));
    }
}

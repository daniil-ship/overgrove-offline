//! Horizon mod library client (playhorizon.dev/mods/index.json & horizon-rust/horizon-mods).
use crate::{modrinth::Kind, net, update};
use serde::Deserialize;
use std::{fs, path::Path};

const PRIMARY_INDEX: &str = "https://playhorizon.dev/mods/index.json";
const FALLBACK_INDEX: &str = "https://horizon-rust.github.io/horizon-mods/index.json";

#[derive(Clone, Debug, Deserialize)]
pub struct HorizonIndex {
    pub projects: Vec<HorizonProject>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct HorizonProject {
    pub id: String,
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub versions: Vec<HorizonVersion>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct HorizonVersion {
    pub version: String,
    #[serde(default)]
    pub published: String,
    pub file: HorizonFile,
}

#[derive(Clone, Debug, Deserialize)]
pub struct HorizonFile {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub sha256: String,
}

pub fn fetch_index() -> Result<HorizonIndex, String> {
    net::json::<HorizonIndex>(PRIMARY_INDEX).or_else(|_| net::json::<HorizonIndex>(FALLBACK_INDEX))
}

pub fn matches_kind(project_kind: &str, want: Kind) -> bool {
    match want {
        Kind::Mod => matches!(project_kind, "mod" | "native-mod"),
        Kind::ResourcePack => project_kind == "resourcepack",
        Kind::Shader => matches!(project_kind, "shader" | "shaderpack"),
        Kind::DataPack => project_kind == "datapack",
        Kind::ModPack => project_kind == "modpack",
    }
}

pub fn install_folder(project_kind: &str) -> &'static str {
    match project_kind {
        "resourcepack" => "resourcepacks",
        "shader" | "shaderpack" => "shaderpacks",
        "datapack" => "datapacks",
        _ => "mods",
    }
}

pub fn download_and_verify(file: &HorizonFile, dest: &Path, tick: &dyn Fn(u64) -> bool) -> Result<(), String> {
    net::download(&file.url, dest, "", tick)?;
    if !file.sha256.is_empty() {
        let bytes = fs::read(dest).map_err(|e| format!("Could not read downloaded file: {e}"))?;
        let actual = update::sha256(&bytes);
        if actual.as_deref() != Some(&file.sha256.to_ascii_lowercase()) {
            let _ = fs::remove_file(dest);
            return Err("Downloaded Horizon file did not match its SHA-256 checksum.".into());
        }
    }
    Ok(())
}

pub fn check_updates(place: &crate::modrinth::Place) -> Result<Vec<crate::modrinth::Item>, String> {
    let mut items = place.items();
    if items.is_empty() {
        return Ok(items);
    }
    let index = fetch_index()?;
    for item in items.iter_mut() {
        let fname = Path::new(&item.file).file_name().and_then(|n| n.to_str()).unwrap_or("");
        let proj = index.projects.iter().find(|p| {
            (!item.project.is_empty() && p.id == item.project)
                || p.versions.iter().any(|v| v.file.name.eq_ignore_ascii_case(fname))
        });
        let Some(p) = proj else { continue };
        let Some(latest) = p.versions.first() else { continue };
        if item.project.is_empty() {
            item.project = p.id.clone();
            item.title = p.name.clone();
            item.icon = p.icon.clone();
        }
        let same_ver = !item.version.is_empty() && item.version == latest.version;
        let same_file = fname.eq_ignore_ascii_case(&latest.file.name);
        if !same_ver && !same_file {
            item.newer = Some(Box::new(crate::modrinth::Version {
                id: latest.version.clone(),
                project_id: p.id.clone(),
                version_number: latest.version.clone(),
                version_type: "release".into(),
                date_published: latest.published.clone(),
                game_versions: vec![],
                loaders: vec![],
                files: vec![crate::modrinth::File {
                    url: latest.file.url.clone(),
                    filename: latest.file.name.clone(),
                    primary: true,
                    size: latest.file.size,
                    hashes: crate::modrinth::Hashes { sha1: String::new(), sha512: String::new() },
                }],
                dependencies: vec![],
            }));
        }
    }
    Ok(items)
}

pub fn update_item(
    place: &crate::modrinth::Place,
    item: &crate::modrinth::Item,
    newer: &crate::modrinth::Version,
    tick: &dyn Fn(&str, f32) -> bool,
) -> Result<(), String> {
    let file = newer.file()?;
    if !tick(&format!("Downloading {}", item.title), 0.2) {
        return Err(net::CANCELLED.into());
    }
    let old_path = place.path(item);
    let folder = Path::new(&item.file).parent().unwrap_or_else(|| Path::new("mods"));
    let new_rel = format!("{}/{}", folder.to_string_lossy().replace('\\', "/"), file.filename);
    let mut dest = place.game.join(&new_rel);
    if item.off {
        let mut os = dest.into_os_string();
        os.push(".disabled");
        dest = os.into();
    }
    let hfile = HorizonFile {
        name: file.filename.clone(),
        url: file.url.clone(),
        size: file.size,
        sha256: String::new(),
    };
    download_and_verify(&hfile, &dest, &|done| tick(&format!("Downloading {}", item.title), 0.2 + 0.7 * (done as f32 / file.size.max(1) as f32).min(1.0)))?;
    if old_path != dest && old_path.exists() {
        let _ = fs::remove_file(&old_path);
    }
    place.change(|list| {
        list.retain(|x| x.file != item.file && x.file != new_rel);
        list.push(crate::modrinth::Item {
            kind: item.kind,
            project: newer.project_id.clone(),
            version: newer.id.clone(),
            title: item.title.clone(),
            file: new_rel.clone(),
            url: file.url.clone(),
            sha1: String::new(),
            sha512: String::new(),
            size: file.size,
            number: newer.version_number.clone(),
            icon: item.icon.clone(),
            off: item.off,
            newer: None,
        });
    })?;
    let _ = tick("Updated", 1.0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_horizon_index_and_maps_kinds() {
        let raw = r#"{
            "schema": 1,
            "projects": [{
                "id": "3dskinlayers",
                "kind": "native-mod",
                "name": "3dskinlayers",
                "summary": "3D Skin Layers for Horizon",
                "authors": ["horizon-rust"],
                "downloads": 1747,
                "versions": [{
                    "version": "1.0.0",
                    "published": "2026-11-19",
                    "game": "26.3",
                    "file": {
                        "name": "3dskinlayers-1.0.0.hmod",
                        "url": "https://github.com/horizon-rust/horizon-mods/releases/download/3dskinlayers-1.0.0/3dskinlayers-1.0.0.hmod",
                        "size": 13581,
                        "sha256": "d2c8566077a50b0708bf7b66f24a819f767d5ddd7877a78ef8fde82a7b825c28"
                    }
                }]
            }]
        }"#;
        let idx: HorizonIndex = serde_json::from_str(raw).unwrap();
        assert_eq!(idx.projects.len(), 1);
        assert_eq!(idx.projects[0].id, "3dskinlayers");
        assert!(matches_kind(&idx.projects[0].kind, Kind::Mod));
        assert!(!matches_kind(&idx.projects[0].kind, Kind::ResourcePack));
        assert_eq!(install_folder(&idx.projects[0].kind), "mods");
        assert_eq!(install_folder("resourcepack"), "resourcepacks");
        assert_eq!(install_folder("shader"), "shaderpacks");
    }
}

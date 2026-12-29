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

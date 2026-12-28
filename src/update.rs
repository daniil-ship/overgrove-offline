//! New versions of Overgrove, from its GitHub releases.
use crate::{config::{REPOSITORY, VERSION}, net};
use serde::Deserialize;
use std::{fs, path::{Path, PathBuf}, process::Command};

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    /// "sha256:…", which GitHub works out itself.
    digest: Option<String>,
    browser_download_url: String,
}
#[derive(Clone)]
pub struct Newer {
    pub version: String,
    url: String,
    size: u64,
    sha256: String,
}
fn parts(v: &str) -> Option<[u32; 3]> {
    let mut n = v.trim_start_matches('v').split('.').map(|p| p.parse().ok());
    let out = [n.next()??, n.next()??, n.next()??];
    n.next().is_none().then_some(out)
}
pub fn look() -> Result<Option<Newer>, String> {
    if REPOSITORY.is_empty() {
        return Ok(None);
    }
    let r: Release = net::json(&format!("https://api.github.com/repos/{REPOSITORY}/releases/latest"))?;
    Ok(pick(r))
}
fn pick(r: Release) -> Option<Newer> {
    if parts(&r.tag_name)? <= parts(VERSION)? {
        return None;
    }
    let a = r.assets.into_iter().find(|a| a.name.eq_ignore_ascii_case("Overgrove.exe"))?;
    // Without a checksum, or from anywhere else, it is not installed.
    let sha256 = a.digest?.strip_prefix("sha256:")?.to_ascii_lowercase();
    (sha256.len() == 64 && a.browser_download_url.starts_with(&format!("https://github.com/{REPOSITORY}/releases/download/"))).then_some(Newer { version: r.tag_name.trim_start_matches('v').into(), url: a.browser_download_url, size: a.size, sha256 })
}
pub fn fetch(n: &Newer, dir: &Path, tick: &(dyn Fn(&str, f32) -> bool + Sync)) -> Result<PathBuf, String> {
    let to = dir.join(format!("Overgrove {}.exe", n.version));
    net::download(&n.url, &to, "", &|b| tick("Downloading", b as f32 / n.size.max(1) as f32))?;
    tick("Checking the download", 1.0);
    let b = fs::read(&to).map_err(|e| format!("The update could not be read: {e}"))?;
    if sha256(&b).as_deref() != Some(&n.sha256) || !b.starts_with(b"MZ") {
        let _ = fs::remove_file(&to);
        return Err("The update didn't match its checksum, so it was thrown away. Try again later.".into());
    }
    Ok(to)
}
/// Windows lets a running program be renamed but not replaced: step aside, put the new one in place, start it.
pub fn swap(new: &Path) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let old = me.with_extension("old");
    let _ = fs::remove_file(&old);
    fs::rename(&me, &old).map_err(|e| format!("Windows didn't let Overgrove update itself: {e}"))?;
    if let Err(e) = fs::copy(new, &me) {
        let _ = fs::rename(&old, &me);
        return Err(format!("The update could not be put in place: {e}"));
    }
    let _ = fs::remove_file(new);
    Command::new(&me).arg("--again").spawn().map(|_| ()).map_err(|e| format!("Updated, but it could not start again by itself: {e}"))
}
/// The version before this one, left by the last update.
pub fn tidy() {
    if let Ok(me) = std::env::current_exe() {
        let _ = fs::remove_file(me.with_extension("old"));
    }
}
pub fn sha256(data: &[u8]) -> Option<String> {
    use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) }.is_ok().then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions_and_checksums() {
        assert!(parts("v1.10.0") > parts("1.9.3") && parts("1.2").is_none() && parts("1.2.3-beta").is_none());
        assert_eq!(sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}

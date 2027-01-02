//! New versions of Overgrove, from its GitHub releases.
use crate::lang::tf;
use crate::{config::{REPOSITORY, VERSION}, net};
use overgrove_core::amount;
use serde::Deserialize;
use std::{fs, path::{Path, PathBuf}, process::Command};

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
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
/// One piece of "beta.10": numbers count as numbers, and come before words.
#[derive(PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Piece {
    Number(u32),
    Word(String),
}
/// Sorts as versions do: the numbers, then a beta before its full release.
type Parts = ([u32; 3], bool, Vec<Piece>);
fn parts(v: &str) -> Option<Parts> {
    let v = v.trim_start_matches('v');
    let (v, pre) = v.split_once('-').map_or((v, None), |(v, p)| (v, Some(p)));
    let mut n = v.split('.').map(|p| p.parse().ok());
    let out = [n.next()??, n.next()??, n.next()??];
    let pre_parts = pre.map_or_else(Vec::new, |p| p.split('.').map(|p| p.parse().map_or_else(|_| Piece::Word(p.into()), Piece::Number)).collect());
    n.next().is_none().then_some((out, pre.is_none(), pre_parts))
}
pub fn is_beta(v: &str) -> bool {
    v.contains('-')
}
/// "0.3.0-beta.2" as people read it: "0.3.0 Beta 2".
pub fn label(v: &str) -> String {
    match v.split_once('-') {
        Some((n, pre)) => format!("{n} Beta {}", pre.trim_start_matches("beta").trim_start_matches('.')).trim_end().into(),
        None => v.into(),
    }
}
/// With `beta`, GitHub's newest release of either kind counts; without, only full ones.
pub fn look(beta: bool) -> Result<Option<Newer>, String> {
    if REPOSITORY.is_empty() {
        return Ok(None);
    }
    let releases = format!("https://api.github.com/repos/{REPOSITORY}/releases");
    let all = if beta { net::json(&format!("{releases}?per_page=30"))? } else { vec![net::json(&format!("{releases}/latest"))?] };
    Ok(pick(VERSION, beta, all))
}
fn pick(current: &str, beta: bool, all: Vec<Release>) -> Option<Newer> {
    let have = parts(current)?;
    let fits = all.into_iter().filter(|r| !r.draft && (beta || !r.prerelease && !is_beta(&r.tag_name)));
    fits.filter_map(|r| Some((parts(&r.tag_name).filter(|v| *v > have)?, usable(r)?))).max_by(|a, b| a.0.cmp(&b.0)).map(|x| x.1)
}
fn usable(r: Release) -> Option<Newer> {
    let a = r.assets.into_iter().find(|a| a.name.eq_ignore_ascii_case("Overgrove.exe"))?;
    // Without a checksum, or from anywhere else, it is not installed.
    let sha256 = a.digest?.strip_prefix("sha256:")?.to_ascii_lowercase();
    (sha256.len() == 64 && a.browser_download_url.starts_with(&format!("https://github.com/{REPOSITORY}/releases/download/"))).then_some(Newer { version: r.tag_name.trim_start_matches('v').into(), url: a.browser_download_url, size: a.size, sha256 })
}
pub fn fetch(n: &Newer, dir: &Path, tick: &(dyn Fn(&str, f32) -> bool + Sync)) -> Result<PathBuf, String> {
    let to = dir.join(format!("Overgrove {}.exe", n.version));
    net::download(&n.url, &to, "", &|b| tick(&tf!("Downloading{0}", amount(b, n.size)), b as f32 / n.size.max(1) as f32))?;
    tick("Checking the download", 1.0);
    let b = fs::read(&to).map_err(|e| tf!("The update could not be read: {0}", e))?;
    if sha256(&b).as_deref() != Some(&n.sha256) || !b.starts_with(b"MZ") {
        let _ = fs::remove_file(&to);
        return Err("The update didn't match its checksum, so it was thrown away. Try again later.".into());
    }
    Ok(to)
}
/// Windows lets a running program be renamed but not replaced. An older version may still be running under the first name.
pub fn step_aside(exe: &Path) -> std::io::Result<PathBuf> {
    let old = (0..20).map(|n| exe.with_extension(format!("old{n}"))).find(|o| !o.exists() || fs::remove_file(o).is_ok());
    let old = old.unwrap_or_else(|| exe.with_extension("old"));
    fs::rename(exe, &old).map(|()| old)
}
/// Steps aside, puts the new one in place and starts it.
pub fn swap(new: &Path) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let old = step_aside(&me).map_err(|e| tf!("Windows didn't let Overgrove update itself: {0}", e))?;
    if let Err(e) = fs::copy(new, &me) {
        let _ = fs::rename(&old, &me);
        return Err(tf!("The update could not be put in place: {0}", e));
    }
    let _ = fs::remove_file(new);
    Command::new(&me).arg("--again").spawn().map(|_| ()).map_err(|e| tf!("Updated, but it could not start again by itself: {0}", e))
}
/// The versions before this one, left by updates. One that still runs stays until next time.
pub fn tidy(exe: &Path) {
    for end in ["old".into(), "part".into()].into_iter().chain((0..20).map(|n| format!("old{n}"))) {
        let _ = fs::remove_file(exe.with_extension(end));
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
    /// An open file can't be deleted, just like a program that runs.
    #[test]
    fn steps_aside_twice_while_the_first_still_runs() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("overgrove-aside-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Overgrove.exe");
        fs::write(&exe, "1").unwrap();
        let first = step_aside(&exe).unwrap();
        let running = fs::OpenOptions::new().read(true).share_mode(1).open(&first).unwrap();
        fs::write(&exe, "2").unwrap();
        let second = step_aside(&exe).unwrap();
        assert!(first != second && fs::read(&second).unwrap() == b"2");
        drop(running);
        tidy(&exe);
        assert!(!first.exists() && !second.exists());
        fs::remove_dir(&dir).unwrap();
    }
    #[test]
    fn versions_and_checksums() {
        assert!(parts("v1.10.0") > parts("1.9.3") && parts("1.2").is_none() && parts("1.2.x-beta").is_none());
        assert_eq!(sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
    #[test]
    fn betas_in_order_and_chosen_only_when_wanted() {
        let order = ["0.2.9", "0.3.0-beta.2", "0.3.0-beta.10", "0.3.0", "0.3.1-beta.1"];
        assert!(order.windows(2).all(|w| parts(w[0]) < parts(w[1])));
        assert_eq!((label("0.3.0-beta.2").as_str(), label("0.3.0").as_str()), ("0.3.0 Beta 2", "0.3.0"));
        let release = |tag: &str, pre: bool, draft: bool| serde_json::json!({"tag_name": tag, "prerelease": pre, "draft": draft, "assets": [{"name": "Overgrove.exe", "size": 1, "digest": format!("sha256:{}", "a".repeat(64)), "browser_download_url": format!("https://github.com/{REPOSITORY}/releases/download/{tag}/Overgrove.exe")}]});
        let sample = || -> Vec<Release> { serde_json::from_value(serde_json::json!([release("v0.4.0", false, true), release("v0.3.0-beta.2", true, false), release("v0.3.0-beta.10", true, false), release("v0.2.5", false, false)])).unwrap() };
        let got = |current: &str, beta: bool| pick(current, beta, sample()).map(|n| n.version);
        if !REPOSITORY.is_empty() {
            assert_eq!(got("0.2.0", false).as_deref(), Some("0.2.5"));
            assert_eq!(got("0.2.0", true).as_deref(), Some("0.3.0-beta.10"));
            assert_eq!(got("0.3.0-beta.2", false), None);
            // The full release reaches someone on a beta, switch off.
            let full: Release = serde_json::from_value(release("v0.3.0", false, false)).unwrap();
            assert_eq!(pick("0.3.0-beta.10", false, vec![full]).map(|n| n.version).as_deref(), Some("0.3.0"));
        }
    }
}

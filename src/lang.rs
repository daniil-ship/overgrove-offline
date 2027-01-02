//! Other languages. The English text is the key; a text that isn't in the file is shown as it is.
//! Files are downloaded when a language is chosen, and only that one is in memory.
use std::{borrow::Cow, collections::HashMap, fmt::{Display, Write}, path::{Path, PathBuf}, sync::{Arc, RwLock, atomic::{AtomicBool, Ordering}}};

/// The languages whose file is in the repository, by code.
const INDEX: &str = include_str!("../lang/index.json");
const PEOPLE: &str = include_str!("../lang/people.json");
const MOST: u64 = 1 << 20;

type Map = HashMap<String, Arc<str>>;
static ON: AtomicBool = AtomicBool::new(false);
static MAP: RwLock<Option<Map>> = RwLock::new(None);

/// A sentence with values in it: the template is translated first, then filled. `{0}`, `{1}` in it.
macro_rules! tf {
    ($t:literal $(, $a:expr)* $(,)?) => {
        $crate::lang::fill($t, &[$(&$a as &dyn std::fmt::Display),*])
    };
}
pub(crate) use tf;

#[derive(serde::Deserialize)]
pub struct Language {
    /// Its name in itself.
    pub name: String,
    /// Per cent that people have checked.
    pub checked: u8,
}

pub fn offered() -> std::collections::BTreeMap<String, Language> {
    serde_json::from_str(INDEX).unwrap_or_default()
}
/// Translators who want to be named.
pub fn people() -> Vec<String> {
    serde_json::from_str(PEOPLE).unwrap_or_default()
}

/// The translation, if there is one. English takes no lock and nothing is allocated.
pub fn tr(s: &str) -> Option<Arc<str>> {
    if !ON.load(Ordering::Relaxed) {
        return None;
    }
    MAP.read().ok()?.as_ref()?.get(s).cloned()
}
pub fn t(s: &str) -> Cow<'_, str> {
    tr(s).map_or(Cow::Borrowed(s), |t| Cow::Owned(t.to_string()))
}
pub fn fill(template: &str, args: &[&dyn Display]) -> String {
    let t = tr(template);
    put(t.as_deref().unwrap_or(template), args)
}
fn put(mut s: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    while let Some(i) = s.find('{') {
        out.push_str(&s[..i]);
        s = &s[i..];
        match holder(s).and_then(|(n, len)| Some((args.get(n)?, len))) {
            Some((a, len)) => {
                let _ = write!(out, "{a}");
                s = &s[len..];
            }
            None => {
                out.push('{');
                s = &s[1..];
            }
        }
    }
    out + s
}
/// `{12}` at the start of `s`: the number, and how long it all is.
fn holder(s: &str) -> Option<(usize, usize)> {
    let end = s.find('}')?;
    Some((s.get(1..end)?.parse().ok()?, end + 1))
}
fn holders(s: &str) -> Vec<usize> {
    let mut all: Vec<usize> = s.match_indices('{').filter_map(|(i, _)| holder(&s[i..]).map(|h| h.0)).collect();
    all.sort_unstable();
    all
}

/// A language file that came from the internet: anything odd is left out, and a broken file is refused.
fn parse(data: &[u8]) -> Option<Map> {
    if data.len() as u64 > MOST {
        return None;
    }
    let all: HashMap<String, String> = serde_json::from_slice(data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data)).ok()?;
    let fine = |k: &str, v: &str| !v.is_empty() && holders(k) == holders(v) && !v.chars().any(|c| (c.is_control() && !(c == '\n' && k.contains('\n'))) || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'));
    Some(all.into_iter().filter(|(k, v)| fine(k, v)).map(|(k, v)| (k, v.into())).collect())
}
fn set(map: Option<Map>) {
    if let Ok(mut m) = MAP.write() {
        ON.store(map.is_some(), Ordering::Relaxed);
        *m = map;
    }
}
pub fn english() {
    set(None);
}
/// The version is in the name, so a new Overgrove fetches its own.
fn file(root: &Path, code: &str) -> PathBuf {
    root.join("lang").join(format!("{code}-{}.json", crate::config::VERSION))
}
/// From the disk. False when it isn't there or is no good.
pub fn load(root: &Path, code: &str) -> bool {
    let p = file(root, code);
    let small = std::fs::metadata(&p).is_ok_and(|m| m.len() <= MOST);
    let map = if small { std::fs::read(p).ok().and_then(|d| parse(&d)) } else { None };
    let found = map.is_some();
    set(map);
    found
}
/// Downloads and saves it. Off the window's thread.
pub fn fetch(root: &Path, code: &str) -> Result<(), ()> {
    if crate::config::REPOSITORY.is_empty() {
        return Err(());
    }
    let url = format!("https://raw.githubusercontent.com/{}/v{}/lang/{code}.json", crate::config::REPOSITORY, crate::config::VERSION);
    let data = crate::net::bytes(&url, MOST).map_err(drop)?;
    parse(&data).ok_or(())?;
    let to = file(root, code);
    std::fs::create_dir_all(root.join("lang")).map_err(drop)?;
    let part = to.with_extension("part");
    std::fs::write(&part, data).and_then(|()| std::fs::rename(&part, &to)).map_err(drop)
}

/// The code to use for a setting: "" follows Windows. None is English.
pub fn code(setting: &str) -> Option<String> {
    let want = if setting.is_empty() { matching(&windows_locale()) } else { setting.to_string() };
    offered().contains_key(&want).then_some(want)
}
fn windows_locale() -> String {
    use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
    let mut name = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, Some(&mut name), 0) };
    String::from_utf16_lossy(&name[..(n.max(1) - 1) as usize])
}
/// "vi-VN" is "vi"; Chinese goes by its script, Portuguese by its country.
fn matching(locale: &str) -> String {
    let lang = locale.split('-').next().unwrap_or_default();
    match lang {
        "zh" if ["Hant", "TW", "HK", "MO"].iter().any(|p| locale.split('-').any(|q| q == *p)) => "zh-Hant",
        "zh" => "zh-Hans",
        "pt" if locale == "pt-BR" => "pt-BR",
        "pt" => "pt-PT",
        "no" | "nn" => "nb",
        l => l,
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_is_not_there_stays_english() {
        assert!(tr("no such text").is_none());
        assert_eq!(tf!("Playing {0} {1} {x}", "a {0}", 2), "Playing a {0} 2 {x}");
        assert_eq!(matching("zh-TW"), "zh-Hant");
        assert_eq!(matching("vi-VN"), "vi");
    }

    #[test]
    fn wrong_entries_and_bad_files_are_left_out() {
        let m = parse(br#"{"A {0}":"B {0}","C {0}":"D","E":"F\u0007","G":"H\u202eI"}"#).unwrap();
        assert_eq!(m.keys().collect::<Vec<_>>(), ["A {0}"]);
        assert!(parse(b"{\"a\":1}").is_none() && parse(b"<html>").is_none());
        assert!(parse(&vec![b' '; MOST as usize + 1]).is_none());
    }

    #[test]
    fn every_offered_file_is_whole_and_known() {
        let en: HashMap<String, String> = serde_json::from_str(include_str!("../lang/en.json")).unwrap();
        for code in offered().keys() {
            let file = std::fs::read(format!("{}/lang/{code}.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
            let all: HashMap<String, String> = serde_json::from_slice(&file).unwrap();
            let strange: Vec<&String> = all.keys().filter(|k| !en.contains_key(*k)).collect();
            assert!(strange.is_empty(), "{code}, not in en.json: {strange:?}");
            assert_eq!(parse(&file).unwrap().len(), all.len(), "{code}");
        }
        assert!(offered().keys().eq(["de", "es", "fr", "id", "ja", "ko", "pl", "pt-BR", "ru", "tr", "vi", "zh-Hans"]));
    }
}

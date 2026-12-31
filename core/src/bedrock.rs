//! Minecraft Bedrock: two halves of one module.
//!
//! The first half downloads Bedrock UWP packages straight from Microsoft's
//! Windows Update delivery service (fe3.delivery.mp.microsoft.com), with no
//! Microsoft Store and no account. A GetExtendedUpdateInfo2 SOAP call for a
//! build's update ID returns a short-lived download link; release and preview
//! builds need no account. Each .appx is checked against its SHA-1. The newest
//! builds (1.21.120+) are GDK (.msixvc) packages, encrypted and tied to an
//! owned Xbox Live account, so they can't be freely downloaded; this covers the
//! UWP set, every version a Store-free download can offer.
//!
//! The second half manages an installed Bedrock: its worlds, resource and
//! behaviour packs, and starting it. The game keeps one folder for everything,
//! so nothing here belongs to one instance alone. Only worlds and packs are
//! opened: licences and bought content beside them are left alone.

use crate::net;
use crate::launch::{Phase, game_window};
use crate::transfer::Progress;
use base64::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read, Write},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, LPARAM, WAIT_TIMEOUT, WPARAM},
        System::{Diagnostics::ToolHelp::*, Registry::*, Threading::*},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL, WM_CLOSE}},
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};


const SECURED_URL: &str = "https://fe3.delivery.mp.microsoft.com/ClientWebService/client.asmx/secured";

/// A Windows 10 x64 desktop, entity-escaped for the XML body.
const DEVICE_ATTRIBUTES: &str = "E:BranchReadinessLevel=CBB&amp;OSArchitecture=AMD64&amp;App=WU&amp;InstallationType=Client&amp;AppVer=10.0.17134.471&amp;OSVersion=10.0.17134.472&amp;DeviceFamily=Windows.Desktop";

/// The UWP builds this launcher knows, recorded from Microsoft's servers. UWP
/// stopped when Minecraft moved to GDK, so this list doesn't change.
const DATA: &str = include_str!("../assets/bedrock-versions.json");

#[derive(Deserialize, Clone, Debug)]
pub struct Version {
    /// "1.21.114.1"
    pub version: String,
    pub preview: bool,
    /// Microsoft's file name, "Microsoft.MinecraftUWP_1.21.11401.0_x64__8wekyb3d8bbwe.Appx".
    pub package: String,
    /// Bytes.
    pub size: u64,
    /// Lower-case hex SHA-1 of the package, as Microsoft's update service gives it.
    pub sha1: String,
    /// The Windows Update update ID that turns into a download link.
    pub update_id: String,
    /// When Microsoft published the file, Unix seconds.
    pub date: u64,
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.version)
    }
}

impl Version {
    pub fn kind(&self) -> &'static str {
        if self.preview { "Preview" } else { "Release" }
    }

    /// The name the download is saved under: "Minecraft-UWP-1.21.114.1-x64.appx".
    pub fn file_name(&self) -> String {
        let kind = if self.preview { "Preview-" } else { "" };
        format!("Minecraft-UWP-{kind}{}-x64.appx", self.version)
    }

    fn numbers(&self) -> Vec<u64> {
        self.version.split('.').map(|p| p.parse().unwrap_or(0)).collect()
    }
}

fn sort(v: &mut [Version]) {
    // newest first; a preview of a series follows its release
    v.sort_by_key(|x| (std::cmp::Reverse(x.numbers()), x.preview));
}

/// Every UWP version, newest first.
pub fn versions() -> Vec<Version> {
    let mut v: Vec<Version> = serde_json::from_str(DATA).expect("bundled bedrock versions.json");
    sort(&mut v);
    v
}

/// "1.21.120.04" -> "1.21.120.4": each number without its leading zeros.
fn normalise(v: &str) -> Option<String> {
    let parts: Vec<u64> = v.trim().split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    Some(parts.iter().map(u64::to_string).collect::<Vec<_>>().join("."))
}

fn version_numbers(v: &str) -> Vec<u64> {
    v.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// The version a user asked for: "latest" (newest release), "latest-preview", an
/// exact version ("1.21.114.1", leading zeros allowed), or a prefix ("1.21.114",
/// "1.19") which picks the newest release starting with it.
pub fn find<'a>(all: &'a [Version], wanted: &str) -> Option<&'a Version> {
    let wanted = wanted.trim().trim_start_matches('v');
    match wanted {
        "latest" | "release" => return all.iter().find(|v| !v.preview),
        "preview" | "latest-preview" => return all.iter().find(|v| v.preview),
        _ => {}
    }
    let w = version_numbers(wanted);
    if w.is_empty() || wanted.split('.').any(|p| p.parse::<u64>().is_err()) {
        return None;
    }
    all.iter()
        .find(|v| v.numbers() == w)
        .or_else(|| all.iter().filter(|v| !v.preview).find(|v| v.numbers().starts_with(&w)))
}

fn request_body(update_id: &str, revision: u32) -> String {
    format!(
        concat!(
            r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:a="http://www.w3.org/2005/08/addressing">"#,
            r#"<s:Header><a:Action s:mustUnderstand="1">http://www.microsoft.com/SoftwareDistribution/Server/ClientWebService/GetExtendedUpdateInfo2</a:Action>"#,
            r#"<a:MessageID>urn:uuid:a68d4c75-ab85-4ca8-87db-136d281a2e28</a:MessageID><a:To s:mustUnderstand="1">{url}</a:To>"#,
            r#"<o:Security s:mustUnderstand="1" xmlns:o="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd">"#,
            r#"<Timestamp xmlns="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd"><Created>2019-01-01T00:00:00.000Z</Created><Expires>2100-01-01T00:00:00.000Z</Expires></Timestamp>"#,
            r#"<wuws:WindowsUpdateTicketsToken wsu:id="ClientMSA" xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd" xmlns:wuws="http://schemas.microsoft.com/msus/2014/10/WindowsUpdateAuthorization"><TicketType Name="AAD" Version="1.0" Policy="MBI_SSL"/></wuws:WindowsUpdateTicketsToken>"#,
            r#"</o:Security></s:Header><s:Body><GetExtendedUpdateInfo2 xmlns="http://www.microsoft.com/SoftwareDistribution/Server/ClientWebService">"#,
            r#"<updateIDs><UpdateIdentity><UpdateID>{id}</UpdateID><RevisionNumber>{rev}</RevisionNumber></UpdateIdentity></updateIDs>"#,
            r#"<infoTypes><XmlUpdateFragmentType>FileUrl</XmlUpdateFragmentType></infoTypes><deviceAttributes>{da}</deviceAttributes>"#,
            r#"</GetExtendedUpdateInfo2></s:Body></s:Envelope>"#
        ),
        url = SECURED_URL,
        id = update_id,
        rev = revision,
        da = DEVICE_ATTRIBUTES,
    )
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn between<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = s.find(open)? + open.len();
    let end = s[start..].find(close)? + start;
    Some(&s[start..end])
}

struct FileLocation {
    sha1: String,
    url: String,
}

/// The `<FileLocation>`s of a GetExtendedUpdateInfo2 answer.
fn parse_locations(xml: &str) -> Vec<FileLocation> {
    xml.split("<FileLocation>")
        .skip(1)
        .filter_map(|part| {
            let digest = between(part, "<FileDigest>", "</FileDigest>")?;
            let url = unescape(between(part, "<Url>", "</Url>")?);
            // The digest is base64; decode it to the hex SHA-1 Microsoft also records.
            let bytes = base64::engine::general_purpose::STANDARD.decode(digest.trim()).ok()?;
            Some(FileLocation { sha1: bytes.iter().map(|b| format!("{b:02x}")).collect(), url })
        })
        .collect()
}

/// Ask Microsoft for a fresh download link to the file with SHA-1 `sha1` in
/// update `update_id`. Release and preview builds need no account.
pub fn download_url(update_id: &str, sha1: &str) -> Result<String, String> {
    let body = request_body(update_id, 1);
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_secs(2 * attempt));
        }
        let xml = net::post_text(SECURED_URL, &body, "application/soap+xml; charset=utf-8")?;
        let locs = parse_locations(&xml);
        return locs
            .into_iter()
            .find(|l| l.sha1.eq_ignore_ascii_case(sha1))
            .map(|l| l.url)
            .ok_or_else(|| "Microsoft's update service didn't offer this package".to_string());
    }
    Err("Microsoft's update service offered no download link for this package".to_string())
}

/// Is the version's package already on disk, checked against its SHA-1?
pub fn is_downloaded(v: &Version, dir: &Path) -> bool {
    net::matches_sha1(&dir.join(v.file_name()), &v.sha1)
}

/// Download a version's .appx into `dir`, checking it against its SHA-1. A
/// `.part` file carries an interrupted download on. Returns the saved file.
pub fn download(
    v: &Version,
    dir: &Path,
    cancel: &AtomicBool,
    on_bytes: &dyn Fn(i64),
) -> Result<PathBuf, String> {
    let path = dir.join(v.file_name());
    if is_downloaded(v, dir) {
        return Ok(path);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Couldn't make {}: {e}", parent.display()))?;
    }
    let url = download_url(&v.update_id, &v.sha1)?;
    let job = net::Job { url, path, sha1: Some(v.sha1.clone()), size: v.size };
    net::download(&job, cancel, on_bytes)?;
    Ok(job.path)
}

const CLOSE_FIRST: &str = "Minecraft Bedrock is running. Close it, then try again.";
const NOT_OPENED: &str = "Minecraft Bedrock hasn't been opened yet. Play it once, then come back.";
const NEW: &str = ".overgrove-new-pack";

/// A stand-in for the game's folder, for tests. With it, the real game is never looked at or started.
fn stand_in() -> Option<PathBuf> {
    std::env::var_os("OVERGROVE_BEDROCK").filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn folder_of(base: &Path, preview: bool) -> PathBuf {
    if preview { PathBuf::from(format!("{} Preview", base.display())) } else { base.into() }
}

// ---- The installed game ----

#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub preview: bool,
    pub version: String,
    /// What Windows starts it by.
    app: String,
}

/// The release and the Preview, as far as Microsoft Store installed them for this player.
pub fn installed() -> Vec<Installed> {
    if let Some(base) = stand_in() {
        return [false, true].into_iter().filter(|p| folder_of(&base, *p).exists()).map(|preview| Installed { preview, version: "1.26.0.0".into(), app: String::new() }).collect();
    }
    const AT: PCWSTR = w!("Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages");
    let mut out: Vec<Installed> = vec![];
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, AT, None, KEY_READ, &mut key).is_err() {
            return out;
        }
        for n in 0.. {
            let mut name = [0u16; 256];
            let mut len = 256;
            if RegEnumKeyExW(key, n, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                break;
            }
            let full = String::from_utf16_lossy(&name[..len as usize]);
            // Name_version_processor_resource_publisher
            let part: Vec<&str> = full.split('_').collect();
            let [title, version, .., publisher] = part[..] else { continue };
            let preview = match title {
                "Microsoft.MinecraftUWP" => false,
                "Microsoft.MinecraftWindowsBeta" => true,
                _ => continue,
            };
            let mut root = [0u16; 1024];
            let mut size = 2048;
            let got = RegGetValueW(key, &HSTRING::from(&full), w!("PackageRootFolder"), RRF_RT_REG_SZ, None, Some(root.as_mut_ptr().cast()), Some(&mut size)).is_ok();
            let root = String::from_utf16_lossy(&root[..root.iter().position(|c| *c == 0).unwrap_or(0)]);
            let id = got.then(|| read_small(&Path::new(&root).join("AppxManifest.xml"))).flatten().and_then(|x| {
                let x = String::from_utf8_lossy(&x).into_owned();
                let id = x.split("<Application ").nth(1)?.split("Id=\"").nth(1)?.split('"').next()?.to_string();
                id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.').then_some(id)
            });
            let new = Installed { preview, version: version.into(), app: format!("{title}_{publisher}!{}", id.as_deref().unwrap_or("Game")) };
            // An update leaves the old version listed for a while.
            out.retain(|o| o.preview != preview || numbers(&o.version) > numbers(version));
            if !out.iter().any(|o| o.preview == preview) {
                out.push(new);
            }
        }
        let _ = RegCloseKey(key);
    }
    out.sort_by_key(|i| i.preview);
    out
}

fn shell(what: &str) -> bool {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(what), None, None, SW_SHOWNORMAL) }.0 as usize > 32
}

/// The game's own page in Microsoft Store.
pub fn open_store(preview: bool) {
    shell(&format!("ms-windows-store://pdp/?ProductId={}", if preview { "9P5X4QVLC2XR" } else { "9NBLGGH2JHXJ" }));
}

/// The running game, if any. Both editions share the program's name, so the folder tells them apart.
fn process(preview: bool) -> Option<u32> {
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        let mut more = Process32FirstW(all, &mut e).is_ok();
        while more && found.is_none() {
            let name = String::from_utf16_lossy(&e.szExeFile[..e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0)]);
            if name.eq_ignore_ascii_case("Minecraft.Windows.exe") {
                let mut at = [0u16; 1024];
                let mut len = 1024;
                let known = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID).is_ok_and(|h| {
                    let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(at.as_mut_ptr()), &mut len).is_ok();
                    let _ = CloseHandle(h);
                    ok
                });
                let at = String::from_utf16_lossy(&at[..len as usize]);
                // One that hides its folder counts as both: worlds are safer that way.
                if !known || (at.contains("Preview") || at.contains("WindowsBeta")) == preview {
                    found = Some(e.th32ProcessID);
                }
            }
            more = Process32NextW(all, &mut e).is_ok();
        }
        let _ = CloseHandle(all);
        found
    }
}

/// Opens the game the way the Start menu does, or straight into one of its worlds, and stays until it closes.
pub(crate) fn play(preview: bool, world: Option<&str>, cancel: &AtomicBool, say: &dyn Fn(Phase, &str, Option<u32>)) -> Result<(), String> {
    let game = installed().into_iter().find(|i| i.preview == preview).ok_or("Minecraft Bedrock isn't installed. Get it from Microsoft Store, then press Play again.")?;
    if stand_in().is_some() {
        return Err("This is a test folder, so the game was not started.".into());
    }
    say(Phase::Starting, "Opening Minecraft", None);
    let what = match world {
        // Documented by Microsoft; the ID has to be encoded since 1.26.
        Some(id) => format!("minecraft://connect?localLevelId={}", encoded(id)),
        None => format!("shell:AppsFolder\\{}", game.app),
    };
    if !shell(&what) {
        return Err("Windows couldn't open Minecraft Bedrock. Open it once from the Start menu, then try again.".into());
    }
    let asked = Instant::now();
    let mut pid = loop {
        if cancel.load(Relaxed) {
            return Ok(());
        }
        if let Some(p) = process(preview) {
            break p;
        }
        if asked.elapsed().as_secs() > 120 {
            return Err("Minecraft Bedrock didn't open. Open it once from the Start menu: it may want to update or sign in first.".into());
        }
        thread::sleep(Duration::from_millis(500));
    };
    say(Phase::Starting, "Opening the game window", Some(pid));
    let (seen, mut playing, mut closing) = (Instant::now(), false, None::<Instant>);
    loop {
        let handle: Option<HANDLE> = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.ok();
        loop {
            if !playing && (game_window(pid).is_some() || seen.elapsed().as_secs() > 20) {
                playing = true;
                say(Phase::Playing, "Playing", Some(pid));
            }
            if cancel.load(Relaxed) {
                match closing {
                    // Asked, never forced: the game may be saving a world.
                    None => {
                        closing = Some(Instant::now());
                        if let Some(window) = game_window(pid) {
                            let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                        }
                    }
                    Some(t) if t.elapsed().as_secs() > 20 => break,
                    _ => {}
                }
            }
            let wait = if playing { 1000 } else { 200 };
            let on = match handle {
                Some(h) => unsafe { WaitForSingleObject(h, wait) == WAIT_TIMEOUT },
                None => {
                    thread::sleep(Duration::from_millis(wait as u64 * 2));
                    process(preview).is_some()
                }
            };
            if !on {
                break;
            }
        }
        if let Some(h) = handle {
            let _ = unsafe { CloseHandle(h) };
        }
        if cancel.load(Relaxed) {
            return Ok(());
        }
        // It may start itself again, for example after signing in.
        thread::sleep(Duration::from_secs(2));
        match process(preview) {
            Some(p) => pid = p,
            None => return Ok(()),
        }
    }
}

fn encoded(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

// ---- Manifests ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PackKind {
    Behavior,
    Resource,
    Skin,
    Template,
}

impl PackKind {
    pub fn label(self) -> &'static str {
        match self {
            PackKind::Behavior => "Behavior pack",
            PackKind::Resource => "Resource pack",
            PackKind::Skin => "Skin pack",
            PackKind::Template => "World template",
        }
    }
    fn folder(self) -> &'static str {
        match self {
            PackKind::Behavior => "behavior_packs",
            PackKind::Resource => "resource_packs",
            PackKind::Skin => "skin_packs",
            PackKind::Template => "world_templates",
        }
    }
    fn list(self) -> Option<&'static str> {
        match self {
            PackKind::Behavior => Some("world_behavior_packs.json"),
            PackKind::Resource => Some("world_resource_packs.json"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Pack {
    pub dir: PathBuf,
    pub uuid: String,
    pub name: String,
    pub about: String,
    pub kind: PackKind,
    pub icon: Option<PathBuf>,
    /// As the manifest writes it: a list or, in newer ones, words.
    version: Value,
    needs: Vec<String>,
}

impl Pack {
    pub fn version(&self) -> String {
        match &self.version {
            Value::String(s) => s.clone(),
            v => v.as_array().into_iter().flatten().map(Value::to_string).collect::<Vec<_>>().join("."),
        }
    }
    /// Whether it can be switched on for one world.
    pub fn switches(&self) -> bool {
        self.kind.list().is_some()
    }
}

fn numbers(v: &str) -> Vec<u64> {
    v.split(['.', '-', '+']).map_while(|n| n.parse().ok()).collect()
}

/// At most a megabyte: texts of a pack are small, and these come from strangers.
fn read_small(p: &Path) -> Option<Vec<u8>> {
    let mut b = vec![];
    fs::File::open(p).ok()?.take((1 << 20) + 1).read_to_end(&mut b).ok()?;
    (b.len() <= 1 << 20).then_some(b)
}

/// JSON as pack makers write it: with a byte order mark, comments and commas too many.
fn loose(b: &[u8]) -> Option<Value> {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    if let Ok(v) = serde_json::from_slice(b) {
        return Some(v);
    }
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let (mut n, mut text) = (0, false);
    while n < b.len() {
        let c = b[n];
        if text {
            out.push(c);
            if c == b'\\' && n + 1 < b.len() {
                n += 1;
                out.push(b[n]);
            } else if c == b'"' {
                text = false;
            }
        } else if b[n..].starts_with(b"//") {
            while n < b.len() && b[n] != b'\n' {
                n += 1;
            }
            continue;
        } else if b[n..].starts_with(b"/*") {
            n += 2;
            while n < b.len() && !b[n..].starts_with(b"*/") {
                n += 1;
            }
            n += 2;
            continue;
        } else {
            if matches!(c, b']' | b'}') {
                while out.last().is_some_and(u8::is_ascii_whitespace) {
                    out.pop();
                }
                if out.last() == Some(&b',') {
                    out.pop();
                }
            }
            text = c == b'"';
            out.push(c);
        }
        n += 1;
    }
    serde_json::from_slice(&out).ok()
}

/// Without the game's colour codes, in one line and not endless.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut c = s.chars();
    while let Some(x) = c.next() {
        match x {
            '§' => drop(c.next()),
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {}
            x if x.is_control() => out.push(' '),
            x => out.push(x),
        }
    }
    out.trim().chars().take(200).collect()
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.bytes().enumerate().all(|(n, c)| if matches!(n, 8 | 13 | 18 | 23) { c == b'-' } else { c.is_ascii_hexdigit() })
}

fn read_pack(dir: &Path) -> Result<Pack, String> {
    let folder = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let bad = |why: &str| format!("The pack in \"{folder}\" can't be used: {why}. Ask its maker for a new file.");
    let m = read_small(&dir.join("manifest.json")).and_then(|b| loose(&b)).ok_or_else(|| bad("its manifest is damaged"))?;
    let head = &m["header"];
    let uuid = head["uuid"].as_str().map(|u| u.trim().to_ascii_lowercase()).filter(|u| is_uuid(u)).ok_or_else(|| bad("it has no valid ID"))?;
    let version = head["version"].clone();
    let fits = match &version {
        Value::String(s) => !numbers(s).is_empty() && s.len() < 40,
        Value::Array(a) => (1..=4).contains(&a.len()) && a.iter().all(Value::is_u64),
        _ => false,
    };
    if !fits {
        return Err(bad("it has no valid version"));
    }
    let types: Vec<&str> = m["modules"].as_array().into_iter().flatten().filter_map(|x| x["type"].as_str()).collect();
    let is = |t: &[&str]| types.iter().any(|x| t.contains(x));
    let kind = if is(&["world_template"]) {
        PackKind::Template
    } else if is(&["data", "script", "client_data", "javascript"]) {
        PackKind::Behavior
    } else if is(&["resources"]) {
        PackKind::Resource
    } else if is(&["skin_pack"]) {
        PackKind::Skin
    } else {
        return Err(bad("it doesn't say what kind of pack it is"));
    };
    // "pack.name" stands for a line in its language file.
    let words = |key: &str| {
        let s = head[key].as_str().unwrap_or("");
        let found = (!s.contains(' ') && !s.is_empty()).then(|| read_small(&dir.join("texts").join("en_US.lang"))).flatten().and_then(|b| {
            String::from_utf8_lossy(&b).lines().find_map(|l| l.trim_start_matches('\u{feff}').strip_prefix(s)?.strip_prefix('=').map(|v| v.split("\t#").next().unwrap_or(v).to_string()))
        });
        plain(found.as_deref().unwrap_or(s))
    };
    let name = Some(words("name")).filter(|n| !n.is_empty()).unwrap_or(folder.clone());
    let icon = Some(dir.join("pack_icon.png")).filter(|p| p.metadata().is_ok_and(|m| m.is_file() && m.len() < 4 << 20));
    let needs = m["dependencies"].as_array().into_iter().flatten().filter_map(|d| d["uuid"].as_str()).map(str::to_ascii_lowercase).collect();
    Ok(Pack { dir: dir.into(), uuid, about: words("description"), name, kind, icon, version, needs })
}

// ---- The game's folder ----

#[derive(Clone, Debug)]
pub struct BedrockWorld {
    pub dir: PathBuf,
    /// The folder's name, which is also the game's ID for it.
    pub id: String,
    pub name: String,
    pub size: u64,
    pub played: Option<SystemTime>,
    pub icon: Option<PathBuf>,
    /// The packs switched on, by ID.
    pub packs: Vec<String>,
}

pub struct Bedrock {
    /// Where the game keeps its users since 1.21.120, and its older single folder.
    users: PathBuf,
    old: PathBuf,
    preview: bool,
    running: fn(bool) -> bool,
}

fn size_of_folder(p: &Path) -> u64 {
    folders_and_files(p).map(|(e, dir)| if dir { size_of_folder(&e) } else { e.metadata().map_or(0, |m| m.len()) }).sum()
}

/// What is in a folder and whether each is a folder; links are left out.
fn folders_and_files(p: &Path) -> impl Iterator<Item = (PathBuf, bool)> + use<> {
    fs::read_dir(p).into_iter().flatten().flatten().filter_map(|e| e.file_type().ok().filter(|t| t.is_dir() || t.is_file()).map(|t| (e.path(), t.is_dir())))
}

fn folders(p: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    folders_and_files(p).filter(|e| e.1).map(|e| e.0)
}

impl Bedrock {
    pub fn open(preview: bool) -> Bedrock {
        let var = |v: &str| PathBuf::from(std::env::var_os(v).unwrap_or_default());
        if let Some(base) = stand_in() {
            let base = folder_of(&base, preview);
            return Bedrock { users: base.join("Users"), old: base.join("games").join("com.mojang"), preview, running: |_| false };
        }
        let family = if preview { "Microsoft.MinecraftWindowsBeta_8wekyb3d8bbwe" } else { "Microsoft.MinecraftUWP_8wekyb3d8bbwe" };
        Bedrock {
            users: folder_of(&var("APPDATA").join("Minecraft Bedrock"), preview).join("Users"),
            old: var("LOCALAPPDATA").join("Packages").join(family).join("LocalState").join("games").join("com.mojang"),
            preview,
            running: |p| process(p).is_some(),
        }
    }

    fn accounts(&self) -> Vec<PathBuf> {
        let mut all: Vec<(Option<SystemTime>, PathBuf)> = folders(&self.users)
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().bytes().all(|c| c.is_ascii_digit())))
            .map(|p| p.join("games").join("com.mojang"))
            .filter(|p| p.is_dir())
            .map(|p| (p.join("minecraftWorlds").metadata().and_then(|m| m.modified()).ok(), p))
            .collect();
        all.sort_by(|a, b| b.cmp(a));
        all.into_iter().map(|a| a.1).collect()
    }

    /// The folder every account shares, once the game made it.
    pub fn folder(&self) -> Result<PathBuf, String> {
        if self.users.is_dir() {
            Ok(self.users.join("Shared").join("games").join("com.mojang"))
        } else if self.old.is_dir() {
            Ok(self.old.clone())
        } else {
            Err(NOT_OPENED.into())
        }
    }

    fn places(&self) -> Vec<PathBuf> {
        self.folder().ok().into_iter().chain(self.accounts()).collect()
    }

    /// Where a new world goes: with the account that played last.
    pub fn world_folder(&self) -> Result<PathBuf, String> {
        let shared = self.folder()?;
        Ok(self.accounts().into_iter().next().unwrap_or(shared).join("minecraftWorlds"))
    }

    /// An error while the game runs: it would write over a change, or read half of one.
    pub fn free(&self) -> Result<(), String> {
        if (self.running)(self.preview) { Err(CLOSE_FIRST.into()) } else { Ok(()) }
    }

    pub fn worlds(&self) -> Vec<BedrockWorld> {
        let mut out: Vec<BedrockWorld> = self
            .places()
            .iter()
            .flat_map(|p| folders(&p.join("minecraftWorlds")))
            .filter(|d| d.join("level.dat").is_file())
            .filter_map(|dir| {
                let id = dir.file_name()?.to_str()?.to_string();
                if id.starts_with(".overgrove-") {
                    return None;
                }
                let name = read_small(&dir.join("levelname.txt")).map(|b| plain(&String::from_utf8_lossy(&b))).filter(|n| !n.is_empty()).unwrap_or(id.clone());
                let icon = ["world_icon.jpeg", "world_icon.png"].iter().map(|n| dir.join(n)).find(|p| p.metadata().is_ok_and(|m| m.is_file() && m.len() < 4 << 20));
                let packs = [PackKind::Behavior, PackKind::Resource].iter().filter_map(|k| read_list(&dir.join(k.list()?)).ok()).flatten().filter_map(|e| e["pack_id"].as_str().map(str::to_ascii_lowercase)).collect();
                Some(BedrockWorld { id, name, size: size_of_folder(&dir), played: dir.join("level.dat").metadata().and_then(|m| m.modified()).ok(), icon, packs, dir })
            })
            .collect();
        out.sort_by_key(|w| std::cmp::Reverse(w.played));
        out
    }

    pub fn packs(&self) -> Vec<Pack> {
        let mut out: Vec<Pack> = vec![];
        for p in self.places() {
            for f in ["behavior_packs", "resource_packs", "skin_packs", "world_templates", "development_behavior_packs", "development_resource_packs", "development_skin_packs"] {
                for d in folders(&p.join(f)) {
                    // Some lie one folder deeper than they should.
                    let at = if d.join("manifest.json").is_file() { Some(d) } else { folders(&d).find(|d| d.join("manifest.json").is_file()) };
                    out.extend(at.and_then(|d| read_pack(&d).ok()));
                }
            }
        }
        out.sort_by_key(|p| (p.name.to_lowercase(), p.kind));
        out
    }

    /// Switches a pack on or off for one world. Packs it depends on come along when it goes on.
    pub fn set_pack(&self, world: &Path, pack: &Pack, on: bool) -> Result<(), String> {
        self.free()?;
        let all = if on { self.packs() } else { vec![] };
        let mut todo = vec![pack.clone()];
        let mut n = 0;
        while n < todo.len() {
            for need in todo[n].needs.clone() {
                if on && !todo.iter().any(|t| t.uuid == need) {
                    todo.extend(all.iter().find(|p| p.uuid == need && p.switches()).cloned());
                }
            }
            n += 1;
        }
        // The packs it needs first, so a failure never leaves it on without them.
        todo.iter().rev().try_for_each(|p| {
            let file = world.join(p.kind.list().ok_or("Only behavior and resource packs can be switched on for a world.")?);
            let mut list = read_list(&file)?;
            let is = |e: &Value| e["pack_id"].as_str().is_some_and(|i| i.eq_ignore_ascii_case(&p.uuid));
            match (on, list.iter().position(is)) {
                (true, Some(at)) if list[at]["version"] == p.version || p.uuid != pack.uuid => return Ok(()),
                (true, Some(at)) => list[at]["version"] = p.version.clone(),
                (true, None) => list.push(json!({ "pack_id": p.uuid, "version": p.version })),
                (false, None) => return Ok(()),
                (false, Some(_)) => list.retain(|e| !is(e)),
            }
            write_list(&file, &list)
        })
    }

    /// Puts packs, worlds and templates from a file into the game. `bin` takes the older version of a pack.
    /// Answers with a sentence for the player. A file that can't be used changes nothing.
    pub fn install(&self, file: &Path, bin: &dyn Fn(&Path) -> Result<(), String>, progress: Progress) -> Result<String, String> {
        self.free()?;
        let shared = self.folder()?;
        fs::create_dir_all(&shared).map_err(disk)?;
        /// Gone whichever way this ends.
        struct Stage(PathBuf);
        impl Drop for Stage {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        // Beside the packs, so putting them in place is only a change of name.
        let stage = Stage(shared.join(NEW));
        let _ = fs::remove_dir_all(&stage.0);
        fs::create_dir_all(&stage.0).map_err(disk)?;

        let mut room = Room { bytes: 8 << 30, files: 60_000 };
        let first = stage.0.join("0");
        unpack(file, &first, &mut room, progress)?;
        let (mut found, mut inner) = (vec![], vec![]);
        look(&first, 2, &mut found, &mut inner);
        for (n, f) in inner.iter().enumerate() {
            let to = stage.0.join((n + 1).to_string());
            unpack(f, &to, &mut room, progress)?;
            look(&to, 2, &mut found, &mut vec![]);
        }
        if found.is_empty() {
            return Err("There is no Bedrock pack or world in that file.".into());
        }
        // All of them are read before any of them is moved.
        let read: Vec<Option<Pack>> = found.iter().map(|d| if d.join("manifest.json").is_file() { read_pack(d).map(Some) } else { Ok(None) }).collect::<Result<_, _>>()?;
        if !progress("Putting it in place", 0.95) {
            return Err(crate::net::CANCELLED.into());
        }
        self.free()?;

        let have = self.packs();
        let (mut placed, mut old): (Vec<PathBuf>, Vec<(Pack, PathBuf, Pack)>) = (vec![], vec![]);
        let (mut added, mut updated, mut same, mut newer) = (vec![], vec![], vec![], vec![]);
        let moved = (|| {
            for (from, pack) in found.iter().zip(read) {
                let base = match pack.as_ref().map(|p| p.kind) {
                    None => self.world_folder()?,
                    Some(PackKind::Template) => self.world_folder()?.with_file_name("world_templates"),
                    Some(k) => shared.join(k.folder()),
                };
                let mine = pack.as_ref().and_then(|p| have.iter().find(|h| h.uuid == p.uuid && h.kind == p.kind));
                if let (Some(p), Some(h)) = (&pack, mine) {
                    let (new, now) = (numbers(&p.version()), numbers(&h.version()));
                    if new <= now {
                        if new == now { &mut same } else { &mut newer }.push(p.name.clone());
                        continue;
                    }
                }
                fs::create_dir_all(&base).map_err(disk)?;
                let to = free_folder(&base, pack.as_ref().map(|p| p.name.as_str()));
                fs::rename(from, &to).map_err(disk)?;
                placed.push(to.clone());
                match pack {
                    None => added.push(read_small(&to.join("levelname.txt")).map_or("A world".into(), |b| plain(&String::from_utf8_lossy(&b)))),
                    Some(p) => match mine {
                        Some(h) => {
                            updated.push(p.name.clone());
                            old.push((h.clone(), to, p));
                        }
                        None => added.push(p.name),
                    },
                }
            }
            Ok(())
        })();
        if let Err(e) = moved {
            placed.iter().for_each(|p| drop(fs::remove_dir_all(p)));
            return Err(e);
        }
        let mut left = 0;
        for (was, to, now) in old {
            // The new one is in place already: should this stop here, both are there and none is lost.
            if bin(&was.dir).is_err() {
                let _ = fs::remove_dir_all(&to);
                return Err(format!("The older {} couldn't be moved to the recycle bin, so it stays as it was. Close programs that use its folder, then try again.", was.name));
            }
            // A world asks for the exact version, so it would lose the pack otherwise.
            for w in self.worlds().iter().filter(|w| now.switches() && w.packs.contains(&now.uuid)) {
                left += self.set_pack(&w.dir, &now, true).is_err() as usize;
            }
        }
        added.dedup();
        updated.dedup();
        same.dedup();
        newer.dedup();
        let mut out = vec![];
        for (names, words) in [(&added, "Added"), (&updated, "Updated"), (&same, "Already there:"), (&newer, "Kept, because yours is newer:")] {
            if !names.is_empty() {
                let more = names.len().saturating_sub(3);
                let names = names.iter().take(3).map(String::as_str).collect::<Vec<_>>().join(", ");
                out.push(if more > 0 { format!("{words} {names} and {more} more.") } else { format!("{words} {names}.") });
            }
        }
        if !updated.is_empty() {
            out.push("The older version is in the recycle bin.".into());
        }
        if left > 0 {
            out.push("Some worlds still ask for the older version: switch the pack off and on there.".into());
        }
        Ok(out.join(" "))
    }
}

fn disk(e: io::Error) -> String {
    format!("Couldn't write to Minecraft's folder: {e}. Check that the disk isn't full and the game is closed.")
}

/// A new name in `base`. Short, because the game can't open very long paths.
fn free_folder(base: &Path, name: Option<&str>) -> PathBuf {
    let stem: String = name.unwrap_or("").chars().filter(char::is_ascii_alphanumeric).take(16).collect();
    let mut n = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    loop {
        let to = base.join(if stem.is_empty() { format!("og{n:x}") } else { format!("{stem}-{:x}", n & 0xffff_ffff) });
        if !to.exists() {
            return to;
        }
        n += 1;
    }
}

/// The packs and worlds in an unpacked file, and packed ones inside it. Nothing inside a pack or world counts.
fn look(at: &Path, deep: u32, found: &mut Vec<PathBuf>, inner: &mut Vec<PathBuf>) {
    if at.join("manifest.json").is_file() || at.join("level.dat").is_file() {
        found.push(at.into());
        return;
    }
    for (p, dir) in folders_and_files(at) {
        if dir && deep > 0 {
            look(&p, deep - 1, found, inner);
        } else if !dir && p.extension().is_some_and(|x| ["mcpack", "mcworld", "mctemplate", "mcaddon"].iter().any(|k| x.eq_ignore_ascii_case(k))) {
            inner.push(p);
        }
    }
}

struct Room {
    bytes: u64,
    files: u32,
}

/// A path from a zip that stays inside its folder and means the same to Windows as it says.
fn inside(name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    if name.starts_with('/') || name.len() > 400 {
        return None;
    }
    let mut out = PathBuf::new();
    for part in name.split('/').filter(|p| !p.is_empty() && *p != ".") {
        let stem = part.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
        let device = matches!(&*stem, "con" | "prn" | "aux" | "nul" | "conin$" | "conout$") || (stem.starts_with("com") || stem.starts_with("lpt")) && stem.chars().count() == 4 && !stem.ends_with(|c: char| c.is_ascii_alphabetic());
        if device || part.ends_with(['.', ' ']) || part.contains([':', '*', '?', '"', '<', '>', '|']) || part.chars().any(char::is_control) {
            return None;
        }
        out.push(part);
    }
    Some(out)
}

fn unpack(file: &Path, to: &Path, room: &mut Room, progress: Progress) -> Result<(), String> {
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let bad = |why: &str| format!("\"{name}\" can't be added: {why}. Nothing was changed.");
    let from = fs::File::open(file).map_err(|e| bad(&e.to_string()))?;
    let mut zip = zip::ZipArchive::new(io::BufReader::new(from)).map_err(|_| bad("it is damaged or not an add-on. Download it again"))?;
    fs::create_dir_all(to).map_err(disk)?;
    let all = zip.len();
    room.files = room.files.checked_sub(all as u32).ok_or_else(|| bad("it holds too many files"))?;
    for n in 0..all {
        if !progress(&format!("Unpacking {name}, {} of {all}", n + 1), 0.9 * n as f32 / all as f32) {
            return Err(crate::net::CANCELLED.into());
        }
        let f = zip.by_index(n).map_err(|_| bad("a file in it is damaged"))?;
        if f.is_symlink() {
            return Err(bad("it has links to other files, which isn't safe"));
        }
        let rel = f.name().ok().and_then(|n| inside(&n)).ok_or_else(|| bad("it has a file name that isn't safe"))?;
        let at = to.join(&rel);
        if f.is_dir() || rel.as_os_str().is_empty() {
            fs::create_dir_all(at).map_err(disk)?;
            continue;
        }
        if at.as_os_str().encode_wide().count() > 1000 {
            return Err(bad("its folders are too deep"));
        }
        fs::create_dir_all(at.parent().unwrap_or(to)).map_err(disk)?;
        let mut out = fs::File::options().write(true).create_new(true).open(&at).map_err(|e| if e.kind() == io::ErrorKind::AlreadyExists { bad("it holds the same file twice") } else { disk(e) })?;
        // What it really unpacks to counts, not what it says.
        let got = io::copy(&mut f.take(room.bytes + 1), &mut out).map_err(|e| if e.kind() == io::ErrorKind::InvalidData || e.kind() == io::ErrorKind::InvalidInput || e.kind() == io::ErrorKind::UnexpectedEof || e.kind() == io::ErrorKind::Other { bad("a file in it is damaged") } else { disk(e) })?;
        room.bytes = room.bytes.checked_sub(got).ok_or_else(|| bad("it unpacks to more than 8 GB"))?;
    }
    Ok(())
}

fn read_list(file: &Path) -> Result<Vec<Value>, String> {
    if !file.exists() {
        return Ok(vec![]);
    }
    match read_small(file).and_then(|b| if b.iter().all(u8::is_ascii_whitespace) { Some(json!([])) } else { loose(&b) }) {
        Some(Value::Array(a)) => Ok(a),
        _ => Err("This world's list of packs can't be read, so it was left as it is. Open the world's settings in Minecraft and change its packs there.".into()),
    }
}

/// The list as it was stays beside it as .bak.
fn write_list(file: &Path, list: &[Value]) -> Result<(), String> {
    if file.exists() {
        fs::copy(file, file.with_extension("json.bak")).map_err(disk)?;
    }
    let part = file.with_extension("json.part");
    let done = fs::File::create(&part).and_then(|mut f| {
        f.write_all(&serde_json::to_vec_pretty(list)?)?;
        f.sync_all()
    });
    done.and_then(|()| fs::rename(&part, file)).map_err(|e| {
        let _ = fs::remove_file(&part);
        disk(e)
    })
}


mod tests {
    use super::*;

#[test]
    fn bundled_data() {
        let v = versions();
        assert!(v.len() > 100);
        for x in &v {
            assert_eq!(x.sha1.len(), 40, "{}", x.version);
            assert_eq!(x.update_id.len(), 36, "{}", x.version);
            assert!(x.size > 0 && x.date > 0, "{}", x.version);
        }
        let mut names: Vec<_> = v.iter().map(|x| x.version.clone()).collect();
        names.dedup();
        assert_eq!(names.len(), v.len());
    }

    #[test]
    fn locations() {
        let xml = r#"<FileLocations><FileLocation><FileDigest>oUHLzen+ADSe3ZiBD69i/mtV17o=</FileDigest><Url>http://dl.delivery.mp.microsoft.com/filestreamingservice/files/a0585ab5</Url></FileLocation><FileLocation><FileDigest>DjOXCoVbKuPaPIywtF613BpbpAI=</FileDigest><Url>http://tlu.dl.delivery.mp.microsoft.com/files/69fa?P1=1&amp;P2=404</Url></FileLocation></FileLocations>"#;
        let l = parse_locations(xml);
        assert_eq!(l.len(), 2);
        assert_eq!(l[1].sha1, "0e33970a855b2ae3da3c8cb0b45eb5dc1a5ba402");
        assert_eq!(l[1].url, "http://tlu.dl.delivery.mp.microsoft.com/files/69fa?P1=1&P2=404");
    }

    #[test]
    fn body() {
        let b = request_body("3738c248-0603-4560-abf4-fdd66e7cd852", 1);
        assert!(b.contains("<UpdateID>3738c248-0603-4560-abf4-fdd66e7cd852</UpdateID><RevisionNumber>1</RevisionNumber>"));
        assert!(b.contains("<a:To s:mustUnderstand=\"1\">https://fe3."));
    }

    #[test]
    fn finding() {
        let v = versions();
        assert!(!find(&v, "latest").unwrap().preview);
        assert!(find(&v, "preview").unwrap().preview);
        assert_eq!(find(&v, "1.21.114.01").unwrap().version, "1.21.114.1");
        assert_eq!(find(&v, "1.19").unwrap().version, "1.19.83.1");
        assert!(find(&v, "9.9").is_none());
        assert_eq!(find(&v, "1.21.114.1").unwrap().file_name(), "Minecraft-UWP-1.21.114.1-x64.appx");
    }

    const A: &str = "aaaaaaaa-1111-4111-8111-aaaaaaaaaaaa";
    const B: &str = "bbbbbbbb-2222-4222-8222-bbbbbbbbbbbb";
    fn place(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("overgrove-bedrock-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn game(d: &Path) -> Bedrock {
        Bedrock { users: d.join("Users"), old: d.join("old"), preview: false, running: |_| false }
    }
    fn manifest(uuid: &str, name: &str, version: &str, kind: &str, more: &str) -> String {
        format!("\u{feff}{{ // made by hand\n\"format_version\": 2, /* , */ \"header\": {{\"name\": \"{name}\", \"description\": \"see http://x.y, ] ok\", \"uuid\": \"{uuid}\", \"version\": {version},}},\n\"modules\": [{{\"type\": \"{kind}\"}},], {more}}}")
    }
    fn zip(to: &Path, files: &[(&str, &[u8])]) -> PathBuf {
        let mut z = zip::ZipWriter::new(fs::File::create(to).unwrap());
        for (n, b) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
        to.into()
    }
    fn count(p: &Path) -> usize {
        fs::read_dir(p).map_or(0, |d| d.count())
    }

    #[test]
    fn hand_written_manifests() {
        let d = place("manifest");
        fs::create_dir_all(d.join("texts")).unwrap();
        fs::write(d.join("manifest.json"), manifest(&A.to_uppercase(), "pack.name", "[1, 2, 3]", "script", "")).unwrap();
        fs::write(d.join("texts/en_US.lang"), "\u{feff}pack.name=§lBig §cTools\t# title\r\n").unwrap();
        let p = read_pack(&d).unwrap();
        assert_eq!((p.uuid.as_str(), p.name.as_str(), p.about.as_str(), p.version().as_str(), p.kind), (A, "Big Tools", "see http://x.y, ] ok", "1.2.3", PackKind::Behavior));
        fs::write(d.join("manifest.json"), manifest(A, "New", "\"2.0.1-beta\"", "resources", "")).unwrap();
        assert_eq!(numbers(&read_pack(&d).unwrap().version()), [2, 0, 1]);
        for bad in [manifest("../../x", "n", "[1]", "data", ""), manifest(A, "n", "[]", "data", ""), manifest(A, "n", "{}", "data", ""), manifest(A, "n", "[1]", "magic", ""), "{".into(), "[]".into(), "/*".into()] {
            fs::write(d.join("manifest.json"), bad).unwrap();
            assert!(read_pack(&d).is_err());
        }
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    #[ignore = "looks at the game installed on this PC, without starting or changing it"]
    fn the_real_game() {
        let b = Bedrock::open(false);
        println!("{:?} running {:?}, {} worlds, {} packs", installed(), process(false), b.worlds().len(), b.packs().len());
        assert!(installed().iter().all(|i| i.app.contains("_8wekyb3d8bbwe!")));
    }

    #[test]
    fn unsafe_names() {
        for bad in ["../a", "a/../../b", "/etc", "C:/x", "a:b", "..\\x", "con", "a/NUL.txt", "com1.png", "x.", "x ", "a\0b"] {
            assert!(inside(bad).is_none(), "{bad}");
        }
        assert_eq!(inside("a\\b/./c.json").unwrap(), Path::new("a").join("b").join("c.json"));
        assert!(inside("comb/console.json").is_some());
    }

    #[test]
    fn a_file_is_added_whole_or_not_at_all() {
        let d = place("add");
        let g = game(&d);
        let bin = d.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let away = |p: &Path| fs::rename(p, bin.join(p.file_name().unwrap())).map_err(|e| e.to_string());
        let ok = |_: &str, _: f32| true;
        let one = zip(&d.join("one.mcpack"), &[("In/manifest.json", manifest(A, "Tools", "[1,0,0]", "data", "").as_bytes()), ("In/scripts/a.js", b"1")]);
        assert_eq!(g.install(&one, &away, &ok).unwrap_err(), NOT_OPENED);
        let mine = d.join("Users/123/games/com.mojang");
        fs::create_dir_all(mine.join("minecraftWorlds")).unwrap();
        assert!(g.install(&one, &away, &ok).unwrap().starts_with("Added Tools."));
        let shared = d.join("Users/Shared/games/com.mojang");
        assert_eq!((g.packs().len(), count(&shared.join("behavior_packs"))), (1, 1));
        assert!(g.install(&one, &away, &ok).unwrap().starts_with("Already there: Tools."));

        // Broken and hostile ones: nothing is added and nothing is left behind.
        let bomb = zip(&d.join("t.mcpack"), &[("manifest.json", manifest(B, "Bomb", "[1,0,0]", "data", "").as_bytes()), ("big", &vec![0; 5000])]);
        assert!(unpack(&bomb, &d.join("bomb"), &mut Room { bytes: 4000, files: 9 }, &ok).unwrap_err().contains("8 GB"));
        assert!(unpack(&bomb, &d.join("many"), &mut Room { bytes: 9000, files: 1 }, &ok).unwrap_err().contains("too many"));
        let good = manifest(B, "Good", "[1,0,0]", "data", "");
        let bad = [
            zip(&d.join("a.mcpack"), &[("manifest.json", good.as_bytes()), ("../../evil.txt", b"x")]),
            zip(&d.join("b.mcaddon"), &[("G/manifest.json", good.as_bytes()), ("H/manifest.json", b"{nonsense")]),
            zip(&d.join("c.mcpack"), &[("readme.txt", b"hi")]),
            { fs::write(d.join("d.mcpack"), b"not a zip").unwrap(); d.join("d.mcpack") },
            {
                let mut z = zip::ZipWriter::new(fs::File::create(d.join("e.mcpack")).unwrap());
                z.start_file("manifest.json", zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(good.as_bytes()).unwrap();
                z.add_symlink("out", "C:/Windows", zip::write::SimpleFileOptions::default()).unwrap();
                z.finish().unwrap();
                d.join("e.mcpack")
            },
        ];
        for f in &bad {
            assert!(g.install(f, &away, &ok).is_err(), "{}", f.display());
        }
        assert!(g.install(&bomb, &away, &|t: &str, _| !t.contains("2 of 2")).is_err());
        assert_eq!((g.packs().len(), count(&shared), d.join("evil.txt").exists(), count(&bin)), (1, 1, false, 0));

        // A world that uses the pack follows its update; an older file changes nothing.
        let world = mine.join("minecraftWorlds/ab=");
        fs::create_dir_all(&world).unwrap();
        fs::write(world.join("level.dat"), "x").unwrap();
        g.set_pack(&world, &g.packs()[0], true).unwrap();
        let two = zip(&d.join("two.mcpack"), &[("manifest.json", manifest(A, "Tools", "[1,1,0]", "data", "").as_bytes())]);
        // The older one can't be moved away: it stays, and the new one goes.
        assert!(g.install(&two, &|_: &Path| Err("busy".into()), &ok).is_err());
        assert_eq!((g.packs().len(), g.packs()[0].version()), (1, "1.0.0".into()));
        assert!(g.install(&two, &away, &ok).unwrap().starts_with("Updated Tools."));
        assert_eq!((g.packs().len(), g.packs()[0].version(), count(&bin)), (1, "1.1.0".into(), 1));
        assert_eq!(read_list(&world.join("world_behavior_packs.json")).unwrap()[0]["version"], json!([1, 1, 0]));
        assert!(g.install(&one, &away, &ok).unwrap().contains("yours is newer"));

        // An add-on with packed packs and a world inside.
        let res = zip(&d.join("r.mcpack"), &[("manifest.json", manifest(B, "Looks", "[1,0,0]", "resources", "").as_bytes())]);
        let w = zip(&d.join("w.mcworld"), &[("level.dat", b"x"), ("levelname.txt", b"Isle"), ("db/CURRENT", b"1"), ("behavior_packs/x/manifest.json", b"{}")]);
        let all = zip(&d.join("all.mcaddon"), &[("r.mcpack", &fs::read(res).unwrap()), ("w/w.mcworld", &fs::read(w).unwrap())]);
        assert!(g.install(&all, &away, &ok).unwrap().contains("Looks"));
        assert!(g.worlds().iter().any(|w| w.name == "Isle" && w.dir.starts_with(&mine)));
        assert_eq!((g.packs().len(), shared.join(NEW).exists()), (2, false));

        let busy = Bedrock { running: |_| true, ..game(&d) };
        assert_eq!(busy.install(&all, &away, &ok).unwrap_err(), CLOSE_FIRST);
        assert!(busy.set_pack(&world, &busy.packs()[0], false).is_err());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_worlds_packs_change_and_nothing_else() {
        let d = place("lists");
        // The older layout, with one folder for all.
        let g = game(&d);
        let (world, packs) = (d.join("old/minecraftWorlds/w"), d.join("old"));
        for (at, text) in [("behavior_packs/a", manifest(A, "A", "[2,0,0]", "data", &format!("\"dependencies\": [{{\"uuid\": \"{B}\", \"version\": [1,0,0]}}, {{\"module_name\": \"@minecraft/server\"}}]"))), ("resource_packs/b", manifest(B, "B", "[1,0,0]", "resources", &format!("\"dependencies\": [{{\"uuid\": \"{A}\"}}]")))] {
            fs::create_dir_all(packs.join(at)).unwrap();
            fs::write(packs.join(at).join("manifest.json"), text).unwrap();
        }
        fs::create_dir_all(&world).unwrap();
        fs::write(world.join("level.dat"), "x").unwrap();
        let (bp, rp) = (world.join("world_behavior_packs.json"), world.join("world_resource_packs.json"));
        let was = r#"[{"pack_id":"cccccccc-0000-4000-8000-cccccccccccc","version":[1,0,0],"subpack":"hd"}]"#;
        fs::write(&bp, was).unwrap();
        let a = g.packs().into_iter().find(|p| p.uuid == A).unwrap();
        g.set_pack(&world, &a, true).unwrap();
        g.set_pack(&world, &a, true).unwrap();
        let list = read_list(&bp).unwrap();
        assert_eq!((list.len(), &list[0]["subpack"], &list[1]["version"]), (2, &json!("hd"), &json!([2, 0, 0])));
        assert_eq!(read_list(&rp).unwrap()[0]["pack_id"], B);
        assert_eq!(fs::read_to_string(world.join("world_behavior_packs.json.bak")).unwrap(), was);
        assert_eq!(g.worlds()[0].packs.len(), 3);
        g.set_pack(&world, &a, false).unwrap();
        assert_eq!(Value::Array(read_list(&bp).unwrap()), serde_json::from_str::<Value>(was).unwrap());
        fs::write(&bp, "{broken").unwrap();
        assert!(g.set_pack(&world, &a, true).is_err());
        assert_eq!(fs::read_to_string(&bp).unwrap(), "{broken");
        assert_eq!(encoded("60RRR-IDNj0="), "60RRR-IDNj0%3D");
        fs::remove_dir_all(d).unwrap();
    }
}

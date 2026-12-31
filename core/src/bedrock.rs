//! Downloading Minecraft: Bedrock Edition packages straight from Microsoft's
//! Windows Update delivery service — no Microsoft Store, no account.
//!
//! Bedrock's Windows client is a Microsoft Store / Xbox Game Pass app. The UWP
//! builds (.appx, every release from 0.14.0.1 up to 1.21.114.x) are served by
//! Microsoft's Windows Update delivery service (fe3.delivery.mp.microsoft.com).
//! A GetExtendedUpdateInfo2 SOAP call for a build's update ID returns a
//! short-lived download link; release and preview builds need no Microsoft
//! account. The downloaded package is checked against its SHA-1.
//!
//! The newest builds (1.21.120+) are GDK (.msixvc) packages: encrypted and tied
//! to an Xbox Live account that owns the game, so they can't be freely
//! downloaded. This module covers the UWP set, which is every version a
//! Store-free download can offer.

use crate::net;
use base64::Engine;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// Microsoft's Windows Update delivery service, the one the Store itself asks.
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

fn numbers(v: &str) -> Vec<u64> {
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
    let w = numbers(wanted);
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

#[cfg(test)]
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
}

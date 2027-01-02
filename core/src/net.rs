//! Streaming downloads: to a .part file, checked, then renamed.

use sha1::{Digest, Sha1};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};
use crate::proxy::{self, Agents};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// Connections in all, however many things download at once: polite to the servers.
const CONNECTIONS: usize = 24;
/// Smaller files are fetched again from the start; for bigger ones a broken download goes on where it stopped.
const RESUME: u64 = 1 << 20;
const TRIES: u32 = 4;
pub(crate) const CANCELLED: &str = "Cancelled";

pub(crate) static AGENT: Agents = Agents::new(|| {
    ureq::Agent::config_builder()
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .user_agent("Overgrove/0.1")
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        // A stalled download is retried instead of hanging.
        .timeout_per_read(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(3600)))
        .max_idle_connections(CONNECTIONS)
        .max_idle_connections_per_host(CONNECTIONS)
});

#[derive(Clone, Debug)]
pub(crate) struct Job {
    pub url: String,
    pub path: PathBuf,
    pub sha1: Option<String>,
    /// 0 = unknown.
    pub size: u64,
}

impl Job {
    /// Files already there are only size-checked, so a second launch is fast.
    pub fn present(&self) -> bool {
        fs::metadata(&self.path).is_ok_and(|m| m.is_file() && (self.size == 0 || m.len() == self.size))
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn matches_sha1(path: &Path, sha1: &str) -> bool {
    sha1_of(path).is_some_and(|found| found.eq_ignore_ascii_case(sha1))
}

pub(crate) fn sha1_of(path: &Path) -> Option<String> {
    let mut f = fs::File::open(path).ok()?;
    let mut hash = Sha1::new();
    let mut buf = [0; 16 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hash.update(&buf[..n]),
            Err(_) => return None,
        }
    }
    Some(hex(&hash.finalize()))
}

/// Read in pieces: a game download is too big to hold in memory.
pub fn sha256_of(path: &Path) -> Option<String> {
    digest(path, windows::Win32::Security::Cryptography::BCRYPT_SHA256_ALG_HANDLE, 32)
}
/// Only finds damage; it is no proof of where a file came from.
pub(crate) fn md5_of(path: &Path) -> Option<String> {
    digest(path, windows::Win32::Security::Cryptography::BCRYPT_MD5_ALG_HANDLE, 16)
}
fn digest(path: &Path, kind: windows::Win32::Security::Cryptography::BCRYPT_ALG_HANDLE, len: usize) -> Option<String> {
    use windows::Win32::Security::Cryptography::*;
    let mut f = fs::File::open(path).ok()?;
    let (mut hash, mut out) = (BCRYPT_HASH_HANDLE::default(), vec![0u8; len]);
    let mut buf = vec![0; 64 * 1024];
    unsafe {
        BCryptCreateHash(kind, &mut hash, None, None, 0).ok().ok()?;
        let done = loop {
            match f.read(&mut buf) {
                Ok(0) => break BCryptFinishHash(hash, &mut out, 0).is_ok(),
                Ok(n) if BCryptHashData(hash, &buf[..n], 0).is_ok() => {}
                _ => break false,
            }
        };
        let _ = BCryptDestroyHash(hash);
        done.then(|| hex(&out))
    }
}

fn disk(path: &Path, e: std::io::Error) -> String {
    format!("Couldn't write {}: {e}. Check free disk space and that antivirus isn't blocking it.", path.display())
}

/// ", 3.4 of 40.0 MB": how a status line says how far a download is. Empty when the size isn't known.
pub fn amount(done: u64, total: u64) -> String {
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    if total == 0 { String::new() } else { format!(", {:.1} of {:.1} MB", mb(done.min(total)), mb(total)) }
}

static BUSY: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());
/// One of the connections, given back when dropped.
struct Slot;
impl Slot {
    fn take(cancel: &AtomicBool) -> Option<Slot> {
        let mut busy = lock(&BUSY.0);
        while *busy >= CONNECTIONS {
            if cancel.load(Relaxed) {
                return None;
            }
            busy = BUSY.1.wait_timeout(busy, Duration::from_millis(100)).unwrap_or_else(|p| p.into_inner()).0;
        }
        *busy += 1;
        Some(Slot)
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        *lock(&BUSY.0) -= 1;
        BUSY.1.notify_one();
    }
}

/// The file a download is written to. A big one has a steady name, so a later try finds what already came.
/// Nobody else can open it meanwhile; a second download of the same thing gets a name of its own.
fn part_file(job: &Job, name: &str) -> Result<(PathBuf, fs::File, bool), (String, bool)> {
    use std::os::windows::fs::OpenOptionsExt;
    static SERIAL: AtomicUsize = AtomicUsize::new(0);
    // Only what can be checked afterwards is worth going on with.
    if job.size >= RESUME {
        let part = job.path.with_file_name(format!("{name}.part"));
        if let Ok(f) = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(&part) {
            return Ok((part, f, true));
        }
    }
    let part = job.path.with_file_name(format!("{name}.{}-{}.part", std::process::id(), SERIAL.fetch_add(1, Relaxed)));
    let f = fs::File::create(&part).map_err(|e| (disk(&part, e), false))?;
    Ok((part, f, false))
}

/// One attempt. `Err((message, worth_retrying))`.
fn attempt(job: &Job, cancel: &AtomicBool, got: &mut u64, on_bytes: &dyn Fn(i64)) -> Result<(), (String, bool)> {
    let name = job.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let name = name.trim_end_matches(".new");
    let _slot = Slot::take(cancel).ok_or((CANCELLED.to_string(), false))?;
    if let Some(dir) = job.path.parent() {
        fs::create_dir_all(dir).map_err(|e| (disk(dir, e), false))?;
    }
    let (part, mut out, steady) = part_file(job, name)?;
    // Set when what came so far is good and only the connection wasn't.
    let mut keep = false;
    let result = (|| {
        let mut have = if steady { out.metadata().map_or(0, |m| m.len()) } else { 0 };
        if have >= job.size {
            have = 0;
        }
        let mut request = AGENT.get().get(&job.url);
        if have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        let res = request.call().map_err(|e| {
            keep = true;
            match e {
                // What we have doesn't fit what the server has: start over.
                ureq::Error::StatusCode(416) => {
                    keep = false;
                    (format!("Couldn't go on with {name}. Try again."), true)
                }
                ureq::Error::StatusCode(c) => (format!("Couldn't download {name}: the server answered {c}. Try again later."), c >= 500 || c == 429),
                e => (via(format!("Couldn't download {name}. Check your internet connection and try again. ({e})")), true),
            }
        })?;
        let goes_on = res.status().as_u16() == 206 && res.headers().get("Content-Range").and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with(&format!("bytes {have}-")));
        if !goes_on {
            have = 0;
        }
        let mut hash = Sha1::new();
        let mut buf = vec![0; 32 * 1024];
        out.set_len(have).map_err(|e| (disk(&part, e), false))?;
        // What is already there is hashed too, so the whole file is checked.
        let mut left = have;
        while left > 0 {
            let n = out.read(&mut buf).map_err(|e| (disk(&part, e), false))?;
            if n == 0 {
                return Err((format!("{name} changed while it was read. Try again."), true));
            }
            hash.update(&buf[..n]);
            left -= n as u64;
        }
        *got += have;
        on_bytes(have as i64);
        let mut body = res.into_body().into_reader();
        loop {
            if cancel.load(Relaxed) {
                keep = true;
                return Err((CANCELLED.into(), false));
            }
            let n = body.read(&mut buf).map_err(|e| {
                keep = true;
                (format!("The download of {name} broke off. Check your internet connection. ({e})"), true)
            })?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| (disk(&part, e), false))?;
            hash.update(&buf[..n]);
            *got += n as u64;
            on_bytes(n as i64);
        }
        if job.size != 0 && *got < job.size {
            keep = true;
            return Err((format!("The download of {name} broke off. Check your internet connection."), true));
        }
        if job.size != 0 && *got != job.size || job.sha1.as_ref().is_some_and(|s| !hex(&hash.finalize()).eq_ignore_ascii_case(s)) {
            return Err((format!("{name} arrived damaged. Try again."), true));
        }
        Ok(())
    })();
    let small = out.metadata().map_or(true, |m| m.len() < RESUME);
    drop(out);
    let result = result.and_then(|()| match fs::rename(&part, &job.path) {
        // A running game can hold the old file open; that's fine if it's already right.
        Err(e) if !job.present() => Err((disk(&job.path, e), false)),
        _ => Ok(()),
    });
    if result.is_ok() || !(steady && keep) || small {
        let _ = fs::remove_file(&part); // gone already after a successful rename
    }
    result
}

/// How big a file on a server is.
pub(crate) fn size(url: &str) -> Result<u64, String> {
    let res = AGENT.get().head(url).call().map_err(|e| via(format!("Couldn't reach Microsoft's servers. Check your internet connection and try again. ({e})")))?;
    res.headers().get("Content-Length").and_then(|v| v.to_str().ok()?.parse().ok()).filter(|n| *n > 0).ok_or_else(|| "Microsoft's server didn't say how big that version is. Try again later.".into())
}
pub(crate) fn download(job: &Job, cancel: &AtomicBool, on_bytes: &dyn Fn(i64)) -> Result<(), String> {
    let mut tries = 1;
    loop {
        if cancel.load(Relaxed) {
            return Err(CANCELLED.into());
        }
        let mut got = 0;
        match attempt(job, cancel, &mut got, on_bytes) {
            Ok(()) => return Ok(()),
            Err((msg, retry)) => {
                on_bytes(-(got as i64));
                if !retry || tries == TRIES {
                    return Err(msg);
                }
                thread::sleep(Duration::from_millis(300 << tries));
                tries += 1;
            }
        }
    }
}

/// One very big file over several connections, in pieces. A list beside it says which pieces are there,
/// so a later try goes on with the rest. The caller checks the whole.
pub(crate) fn download_wide(job: &Job, piece: u64, cancel: &AtomicBool, on_bytes: &(dyn Fn(i64) + Sync)) -> Result<(), String> {
    use std::os::windows::fs::{FileExt, OpenOptionsExt};
    let (part, list) = (job.path.with_extension("part"), job.path.with_extension("pieces"));
    if let Some(dir) = job.path.parent() {
        fs::create_dir_all(dir).map_err(|e| disk(dir, e))?;
    }
    // Nobody else writes it meanwhile.
    let out = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(&part).map_err(|e| disk(&part, e))?;
    let begun = out.metadata().is_ok_and(|m| m.len() == job.size);
    let known = fs::read_to_string(&list).ok().filter(|_| begun).unwrap_or_default();
    let mut lines = known.lines();
    let have: HashSet<u64> = if lines.next() == Some(&piece.to_string()) { lines.filter_map(|l| l.parse().ok()).collect() } else { HashSet::new() };
    out.set_len(job.size).map_err(|e| disk(&part, e))?;
    if have.is_empty() {
        fs::write(&list, format!("{piece}\n")).map_err(|e| disk(&list, e))?;
    }
    let noted = Mutex::new(fs::OpenOptions::new().append(true).open(&list).map_err(|e| disk(&list, e))?);
    let (next, failed) = (AtomicU64::new(0), Mutex::new(None::<String>));
    let fetch = |n: u64| -> Result<(), String> {
        let (from, to) = (n * piece, ((n + 1) * piece).min(job.size));
        if have.contains(&n) {
            on_bytes((to - from) as i64);
            return Ok(());
        }
        let (mut at, mut tries) = (from, 1);
        let mut buf = vec![0; 64 * 1024];
        while at < to {
            let _slot = Slot::take(cancel).ok_or(CANCELLED)?;
            let lost = |e: String| via(format!("The download broke off. Check your internet connection, then try again: it goes on where it stopped. ({e})"));
            let got = (|| -> Result<(), (String, bool)> {
                let res = AGENT.get().get(&job.url).header("Range", format!("bytes={at}-{}", to - 1)).call().map_err(|e| (lost(e.to_string()), true))?;
                if res.status().as_u16() != 206 {
                    return Err(("Microsoft's server didn't send the part that was asked for. Try again later.".into(), false));
                }
                let mut body = res.into_body().into_reader().take(to - at);
                loop {
                    if cancel.load(Relaxed) || lock(&failed).is_some() {
                        return Err((CANCELLED.into(), false));
                    }
                    let got = body.read(&mut buf).map_err(|e| (lost(e.to_string()), true))?;
                    if got == 0 {
                        return if at == to { Ok(()) } else { Err((lost("it ended early".into()), true)) };
                    }
                    let mut put = 0;
                    while put < got {
                        put += out.seek_write(&buf[put..got], at + put as u64).map_err(|e| (disk(&part, e), false))?;
                    }
                    at += got as u64;
                    on_bytes(got as i64);
                }
            })();
            if let Err((e, again)) = got {
                if !again || tries == TRIES {
                    return Err(e);
                }
                thread::sleep(Duration::from_millis(300 << tries));
                tries += 1;
            }
        }
        // Written for good before it counts as there.
        out.sync_data().map_err(|e| disk(&part, e))?;
        writeln!(lock(&noted), "{n}").map_err(|e| disk(&list, e))
    };
    thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                loop {
                    let n = next.fetch_add(1, Relaxed);
                    if n * piece >= job.size || cancel.load(Relaxed) || lock(&failed).is_some() {
                        break;
                    }
                    if let Err(e) = fetch(n) {
                        lock(&failed).get_or_insert(e);
                    }
                }
            });
        }
    });
    if cancel.load(Relaxed) {
        return Err(CANCELLED.into());
    }
    if let Some(e) = lock(&failed).take() {
        return Err(e);
    }
    drop((out, noted));
    fs::rename(&part, &job.path).map_err(|e| disk(&job.path, e))?;
    let _ = fs::remove_file(&list);
    Ok(())
}

/// Downloads every job on a small pool; the first real failure stops the rest.
pub(crate) fn download_all(jobs: &[Job], cancel: &AtomicBool, on_bytes: &(dyn Fn(i64) + Sync)) -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(None);
    let stop = AtomicBool::new(false);
    let done = AtomicU64::new(0);
    // Biggest first, so the last file to arrive is a small one.
    let mut order: Vec<&Job> = jobs.iter().collect();
    order.sort_by_key(|j| std::cmp::Reverse(j.size));
    thread::scope(|s| {
        for _ in 0..CONNECTIONS.min(jobs.len()) {
            s.spawn(|| {
                while let Some(job) = order.get(next.fetch_add(1, Relaxed)) {
                    if cancel.load(Relaxed) || stop.load(Relaxed) {
                        break;
                    }
                    match download(job, cancel, on_bytes) {
                        Ok(()) => {
                            done.fetch_add(1, Relaxed);
                        }
                        Err(e) => {
                            stop.store(true, Relaxed);
                            lock(&failed).get_or_insert(e);
                        }
                    }
                }
            });
        }
    });
    if cancel.load(Relaxed) {
        return Err(CANCELLED.into());
    }
    match lock(&failed).take() {
        Some(e) => Err(e),
        None if done.load(Relaxed) == jobs.len() as u64 => Ok(()),
        None => Err("The download stopped unexpectedly. Try again.".into()),
    }
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Drops repeated paths and files already on disk.
pub(crate) fn missing(jobs: Vec<Job>) -> Vec<Job> {
    let mut seen = HashSet::new();
    jobs.into_iter().filter(|j| seen.insert(j.path.clone()) && !j.present()).collect()
}

fn keep_if_json(new: &Path, path: &Path) -> Result<(), String> {
    let whole = fs::read(new).is_ok_and(|b| {
        if path.extension().is_some_and(|e| e == "xml") {
            b.trim_ascii_end().ends_with(b"</metadata>")
        } else {
            serde_json::from_slice::<serde::de::IgnoredAny>(&b).is_ok()
        }
    });
    if !whole {
        let _ = fs::remove_file(new);
        return Err("The server sent something unreadable. Check your internet connection (a Wi-Fi sign-in page?) and try again.".into());
    }
    fs::rename(new, path).map_err(|e| disk(path, e))
}

pub(crate) const MD5: usize = 0x21; // BCRYPT_*_ALG_HANDLE
pub(crate) const SHA512: usize = 0x61;

/// MD5 or SHA-512 from Windows itself.
pub(crate) fn windows_hash<const N: usize>(algorithm: usize, data: &[u8]) -> Option<[u8; N]> {
    windows::core::link!("bcrypt.dll" "system" fn BCryptHash(algorithm: usize, secret: *const u8, secret_len: u32, input: *const u8, input_len: u32, output: *mut u8, output_len: u32) -> i32);
    let mut out = [0; N];
    let len = u32::try_from(data.len()).ok()?;
    let status = unsafe { BCryptHash(algorithm, std::ptr::null(), 0, data.as_ptr(), len, out.as_mut_ptr(), N as u32) };
    (status == 0).then_some(out)
}

/// With a proxy set, that is the likelier thing to be wrong.
fn via(otherwise: String) -> String {
    proxy::failed().map_or(otherwise, String::from)
}

/// One web service call: status and JSON answer (null if empty). Never put secrets in the URL.
pub(crate) fn api(method: &str, url: &str, bearer: Option<&str>, body: Option<(&str, &[u8])>) -> Result<(u16, serde_json::Value), String> {
    let bearer = bearer.map(|token| format!("Bearer {token}"));
    api_as(method, url, bearer.as_deref().map(|b| ("Authorization", b)), body)
}
/// With one header that says who is asking. It never follows the server elsewhere.
pub(crate) fn api_as(method: &str, url: &str, who: Option<(&str, &str)>, body: Option<(&str, &[u8])>) -> Result<(u16, serde_json::Value), String> {
    let offline = |e: ureq::Error| via(format!("Couldn't reach the server. Check your internet connection and try again. ({e})"));
    let mut request = ureq::http::Request::builder().method(method).uri(url).header("Accept", "application/json");
    if let Some((name, value)) = who {
        request = request.header(name, value);
    }
    if let Some((kind, _)) = body {
        request = request.header("Content-Type", kind);
    }
    let request = request.body(body.map_or(&[][..], |b| b.1)).map_err(|_| "Couldn't build the request.".to_string())?;
    let agent = AGENT.get();
    let request = agent.configure_request(request).max_redirects(if who.is_some() { 0 } else { 10 }).http_status_as_error(false).allow_non_standard_methods(true).build();
    let mut response = agent.run(request).map_err(offline)?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().map_err(offline)?;
    Ok((status, serde_json::from_str(&text).unwrap_or_default()))
}

/// A tiny text file such as a checksum.
pub(crate) fn text(url: &str) -> Result<String, String> {
    let fail = |e: ureq::Error| match e {
        ureq::Error::StatusCode(c) => format!("Couldn't download it: the server answered {c}. Pick another version."),
        e => via(format!("Couldn't reach the download server. Check your internet connection and try again. ({e})")),
    };
    AGENT.get().get(url).call().map_err(fail)?.body_mut().read_to_string().map_err(fail)
}

/// A small metadata file: fetched fresh, or the copy on disk when offline.
/// With a sha1, a matching copy on disk is used without asking the server.
pub(crate) fn cached(url: &str, path: &Path, sha1: Option<&str>) -> Result<Vec<u8>, String> {
    let up_to_date = sha1.is_some_and(|s| matches_sha1(path, s));
    let fetched = if up_to_date {
        Ok(())
    } else {
        // Without a checksum, keep the old copy unless the new one is JSON (captive portals answer with a web page).
        let to = if sha1.is_some() { path.into() } else { path.with_extension("json.new") };
        let job = Job { url: url.into(), path: to, sha1: sha1.map(Into::into), size: 0 };
        // Fail fast if there is a copy to fall back on.
        let never = AtomicBool::new(false);
        let got = if path.is_file() {
            attempt(&job, &never, &mut 0, &|_| {}).map_err(|e| e.0)
        } else {
            download(&job, &never, &|_| {})
        };
        got.and_then(|()| if sha1.is_some() { Ok(()) } else { keep_if_json(&job.path, path) })
    };
    fs::read(path).map_err(|e| fetched.err().unwrap_or_else(|| format!("Couldn't read {}: {e}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_download_fetches_each_piece_and_only_what_is_missing() {
        use std::io::BufRead;
        let body: Vec<u8> = (0..1_050_000u32).map(|n| (n % 251) as u8).collect();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/wide", server.local_addr().unwrap());
        let (sent, asked) = (body.clone(), std::sync::Arc::new(Mutex::new(vec![])));
        let heard = asked.clone();
        thread::spawn(move || {
            for c in server.incoming() {
                let mut c = c.unwrap();
                let lines: Vec<String> = std::io::BufReader::new(&c).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).collect();
                let range = lines.iter().find_map(|l| Some(l.to_ascii_lowercase().strip_prefix("range: bytes=")?.to_string())).unwrap();
                let (a, b) = range.split_once('-').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
                heard.lock().unwrap().push(a);
                write!(c, "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {a}-{b}/{}\r\nConnection: close\r\n\r\n", b + 1 - a, sent.len()).unwrap();
                let _ = c.write_all(&sent[a..=b]);
            }
        });
        let dir = std::env::temp_dir().join(format!("overgrove-wide-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // Two of the eleven pieces came the last time.
        let mut half = vec![0; body.len()];
        half[..200_000].copy_from_slice(&body[..200_000]);
        fs::write(dir.join("game.part"), half).unwrap();
        fs::write(dir.join("game.pieces"), "100000\n0\n1\n").unwrap();
        let job = Job { url, path: dir.join("game.msixvc"), sha1: None, size: body.len() as u64 };
        let total = std::sync::atomic::AtomicI64::new(0);
        download_wide(&job, 100_000, &AtomicBool::new(false), &|n| {
            total.fetch_add(n, Relaxed);
        }).unwrap();
        assert!(fs::read(&job.path).unwrap() == body);
        assert_eq!(total.load(Relaxed), body.len() as i64);
        let mut asked = asked.lock().unwrap().clone();
        asked.sort();
        assert_eq!(asked, (2..11).map(|n| n * 100_000).collect::<Vec<_>>());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A server of one file that breaks off the first answer in the middle, then honours Range.
    #[test]
    fn a_broken_download_goes_on_where_it_stopped() {
        use std::io::BufRead;
        let body: Vec<u8> = (0..3_000_000u32).map(|n| (n % 251) as u8).collect();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/big", server.local_addr().unwrap());
        let sent = body.clone();
        let asked = thread::spawn(move || {
            let mut asked = Vec::new();
            for (n, c) in server.incoming().take(2).enumerate() {
                let mut c = c.unwrap();
                let lines: Vec<String> = std::io::BufReader::new(&c).lines().map(Result::unwrap).take_while(|l| !l.is_empty()).collect();
                let from: usize = lines.iter().find_map(|l| l.to_ascii_lowercase().strip_prefix("range: bytes=")?.trim_end_matches('-').parse().ok()).unwrap_or(0);
                asked.push(from);
                let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
                let range = if from > 0 { format!("Content-Range: bytes {from}-{}/{}\r\n", sent.len() - 1, sent.len()) } else { String::new() };
                write!(c, "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{range}Connection: close\r\n\r\n", sent.len() - from).unwrap();
                let _ = c.write_all(&sent[from..if n == 0 { 2_000_000 } else { sent.len() }]);
            }
            asked
        });
        let dir = std::env::temp_dir().join(format!("overgrove-resume-{}", std::process::id()));
        let job = Job { url, path: dir.join("big"), sha1: Some(hex(&Sha1::digest(&body))), size: body.len() as u64 };
        let total = std::sync::atomic::AtomicI64::new(0);
        download_all(std::slice::from_ref(&job), &AtomicBool::new(false), &|n| {
            total.fetch_add(n, Relaxed);
        })
        .unwrap();
        let asked = asked.join().unwrap();
        assert!(asked[0] == 0 && asked[1] > 0, "{asked:?}");
        assert_eq!(total.load(Relaxed), body.len() as i64);
        assert!(fs::read(&job.path).unwrap() == body);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn amounts() {
        assert_eq!((amount(3 << 19, 40 << 20), amount(5, 0)), (", 1.5 of 40.0 MB".into(), String::new()));
    }

    #[test]
    fn a_file_is_checked_in_pieces() {
        let f = std::env::temp_dir().join(format!("overgrove-hash-{}", std::process::id()));
        fs::write(&f, vec![b'a'; 1_000_000]).unwrap();
        assert_eq!(sha256_of(&f).unwrap(), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
        fs::remove_file(&f).unwrap();
        assert!(sha256_of(&f).is_none());
    }
}

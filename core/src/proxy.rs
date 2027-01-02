//! The proxy every request of Overgrove's goes through, when one is set. Nothing ever goes around it.
use crate::store::ProxySettings;
use std::sync::{Mutex, PoisonError, RwLock};
use ureq::{Agent, Proxy, ProxyProtocol, config::ConfigBuilder, typestate::AgentScope};
use windows::{
    Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
    core::{PCWSTR, w},
};

static SET: RwLock<ProxySettings> = RwLock::new(ProxySettings { mode: String::new(), address: String::new(), user: String::new(), password: String::new() });

/// Where requests go. No Debug: it holds the password.
#[derive(Clone, PartialEq)]
enum Route {
    Direct,
    Via { host: String, port: u16, user: String, password: String },
    /// A proxy is wanted and can't be used, so requests fail. The words say why.
    Blocked(&'static str),
}

const FAILED: &str = "Couldn't connect through the proxy. Check it in Settings.";
const BAD_ADDRESS: &str = "The proxy address isn't valid. Use the form host:port.";
const PAC: &str = "Windows uses a setup script (PAC) for its proxy, which Overgrove can't read. Type the proxy's address instead.";

/// Takes effect with the next request.
pub fn set(p: &ProxySettings) {
    *SET.write().unwrap_or_else(PoisonError::into_inner) = p.clone();
}

fn now() -> Route {
    route(&SET.read().unwrap_or_else(PoisonError::into_inner))
}

/// `host:port`, with or without http:// in front.
fn parse(s: &str) -> Option<(String, u16)> {
    let s = s.trim();
    let s = s.strip_prefix("http://").unwrap_or(s).trim_end_matches('/');
    let (host, port) = s.rsplit_once(':')?;
    let plain = !host.is_empty() && host.len() < 254 && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c));
    Some((host.to_string(), port.parse().ok().filter(|p| *p > 0)?)).filter(|_| plain)
}

fn route(p: &ProxySettings) -> Route {
    let via = |(host, port): (String, u16), user: String, password: String| Route::Via { host, port, user, password };
    match p.mode.as_str() {
        "windows" => {
            let (on, server, script) = windows_settings();
            from_windows(on, &server, &script)
        }
        "address" => {
            let Some(at) = parse(&p.address) else { return Route::Blocked(BAD_ADDRESS) };
            match open(&p.password) {
                Some(password) => via(at, p.user.clone(), password),
                None => Route::Blocked("The proxy password couldn't be read. Type it again in Settings."),
            }
        }
        _ => Route::Direct,
    }
}

/// `server` is like "host:80" or "http=host:80;https=host:443".
fn from_windows(on: bool, server: &str, script: &str) -> Route {
    if !on || server.trim().is_empty() {
        return if script.trim().is_empty() { Route::Direct } else { Route::Blocked(PAC) };
    }
    let named = |k: &str| server.split(';').find_map(|p| p.trim().strip_prefix(k));
    let one = (!server.contains('=')).then_some(server);
    match named("https=").or_else(|| named("http=")).or(one).and_then(parse) {
        Some((host, port)) => Route::Via { host, port, user: String::new(), password: String::new() },
        None => Route::Blocked("Windows' proxy is of a kind Overgrove can't use. Only HTTP proxies work."),
    }
}

fn windows_settings() -> (bool, String, String) {
    const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
    let text = |name: PCWSTR| {
        let mut buf = [0u16; 2048];
        let mut size = size_of_val(&buf) as u32;
        let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) }.is_ok();
        if ok { String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)]) } else { String::new() }
    };
    let (mut on, mut size) = (0u32, 4u32);
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, w!("ProxyEnable"), RRF_RT_REG_DWORD, None, Some((&raw mut on).cast()), Some(&mut size)) }.is_ok();
    (ok && on != 0, text(w!("ProxyServer")), text(w!("AutoConfigURL")))
}

/// The password, encrypted for this Windows user, as it is kept in the settings.
pub fn seal(password: &str) -> Option<String> {
    if password.is_empty() {
        return Some(String::new());
    }
    crate::account::dpapi(password.as_bytes(), true).map(|b| crate::net::hex(&b))
}
fn open(sealed: &str) -> Option<String> {
    if sealed.is_empty() {
        return Some(String::new());
    }
    let bytes: Option<Vec<u8>> = (0..sealed.len()).step_by(2).map(|i| u8::from_str_radix(sealed.get(i..i + 2)?, 16).ok()).collect();
    String::from_utf8(crate::account::dpapi(&bytes?, false)?).ok()
}

/// What to say when a request failed, if a proxy is in the way.
pub fn failed() -> Option<&'static str> {
    match now() {
        Route::Direct => None,
        Route::Via { .. } => Some(FAILED),
        Route::Blocked(why) => Some(why),
    }
}

/// For the Java programs Overgrove runs to install things. They get no password, so one that needs it refuses them.
pub(crate) fn java_args() -> Vec<String> {
    let (host, port) = match now() {
        Route::Direct => return Vec::new(),
        Route::Via { host, port, .. } => (host, port),
        Route::Blocked(_) => ("127.0.0.1".into(), 1),
    };
    ["http", "https"].iter().flat_map(|s| [format!("-D{s}.proxyHost={host}"), format!("-D{s}.proxyPort={port}")]).collect()
}

/// An agent that is built again whenever the proxy changes.
pub struct Agents {
    build: fn() -> ConfigBuilder<AgentScope>,
    made: Mutex<Option<(Route, Agent)>>,
}

impl Agents {
    pub const fn new(build: fn() -> ConfigBuilder<AgentScope>) -> Agents {
        Agents { build, made: Mutex::new(None) }
    }

    pub fn get(&self) -> Agent {
        self.through(now())
    }

    fn through(&self, route: Route) -> Agent {
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, agent)) = made.as_ref().filter(|m| m.0 == route) {
            return agent.clone();
        }
        let via = |host: &str, port: u16, user: &str, password: &str| {
            let mut p = Proxy::builder(ProxyProtocol::Http).host(host).port(port);
            if !user.is_empty() {
                p = p.username(user).password(password);
            }
            // Port 0 answers nobody: better than going straight out.
            p.build().ok().or_else(|| Proxy::new("http://127.0.0.1:0").ok())
        };
        let proxy = match &route {
            Route::Direct => None,
            Route::Via { host, port, user, password } => via(host, *port, user, password),
            Route::Blocked(_) => via("127.0.0.1", 0, "", ""),
        };
        let agent: Agent = (self.build)().proxy(proxy).build().into();
        *made = Some((route, agent.clone()));
        agent
    }
}

/// The Test button: one small request the same way as every other.
pub fn test() -> Result<(), String> {
    const URL: &str = "https://api.modrinth.com/";
    let r = crate::net::AGENT.get().get(URL).config().timeout_global(Some(std::time::Duration::from_secs(15))).build().call();
    match r {
        Ok(_) => Ok(()),
        Err(e) if e.to_string().contains("407") => Err("The proxy refused the name or password.".into()),
        Err(_) => Err(failed().unwrap_or("Couldn't connect. Check your internet connection.").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::mpsc,
    };

    /// Answers every request with "hi" and tells what it was asked.
    fn listen() -> (u16, mpsc::Receiver<String>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                let mut head = String::new();
                let mut lines = BufReader::new(s.try_clone().unwrap());
                while lines.read_line(&mut head).is_ok_and(|n| n > 2) {}
                let _ = tx.send(head);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi");
            }
        });
        (port, rx)
    }

    fn settings(port: u16, user: &str, password: &str) -> ProxySettings {
        ProxySettings { mode: "address".into(), address: format!("127.0.0.1:{port}"), user: user.into(), password: seal(password).unwrap() }
    }

    static AGENTS: Agents = Agents::new(Agent::config_builder);
    fn ask(r: Route, url: &str) -> Option<String> {
        AGENTS.through(r).get(url).call().ok()?.body_mut().read_to_string().ok()
    }

    #[test]
    fn requests_go_through_the_proxy_and_never_around_it() {
        let (proxy, seen) = listen();
        // A name that doesn't exist: only the proxy can answer for it.
        assert_eq!(ask(route(&settings(proxy, "me", "pw")), "http://nowhere.invalid/x").as_deref(), Some("hi"));
        let head = seen.recv().unwrap();
        assert!(head.starts_with("GET http://nowhere.invalid/x "), "{head}");
        assert!(head.to_ascii_lowercase().contains("proxy-authorization: basic bwu6chc="), "{head}");

        let (target, reached) = listen();
        let url = format!("http://127.0.0.1:{target}/y");
        let dead = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(ask(route(&settings(dead, "", "")), &url), None);
        assert_eq!(ask(Route::Blocked(PAC), &url), None);
        assert!(reached.try_recv().is_err(), "it went around the proxy");
        assert_eq!(ask(Route::Direct, &url).as_deref(), Some("hi"));
    }

    #[test]
    fn settings_of_windows_and_of_the_player() {
        let to = |r: Route| match r {
            Route::Direct => "direct".to_string(),
            Route::Via { host, port, .. } => format!("{host}:{port}"),
            Route::Blocked(_) => "blocked".into(),
        };
        assert_eq!(to(from_windows(false, "a:1", "")), "direct");
        assert_eq!(to(from_windows(false, "", "http://x/proxy.pac")), "blocked");
        assert_eq!(to(from_windows(true, "a.b:8080", "")), "a.b:8080");
        assert_eq!(to(from_windows(true, "http=a:1;https=b:2", "")), "b:2");
        assert_eq!(to(from_windows(true, "socks=a:1", "")), "blocked");
        assert_eq!(parse("http://proxy.school:3128/"), Some(("proxy.school".into(), 3128)));
        assert!(parse("a").is_none() && parse("a:0").is_none() && parse("u@a:1").is_none());
        let kept = settings(1, "me", "hunter2");
        assert!(!kept.password.contains("hunter2") && !format!("{kept:?}").contains(&kept.password));
        assert_eq!(open(&kept.password).as_deref(), Some("hunter2"));
    }
}

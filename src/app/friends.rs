//! The Friends tab of an instance: a server for friends, e4mc, and invite codes.
use super::*;
use crate::{
    modrinth::{self, Kind as What},
    modset::Shared,
    net,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, time::Duration};

const E4MC: &str = "qANg5Jrr";
const API: &str = "https://api.modrinth.com/v2";

#[derive(Default)]
pub struct Friends {
    /// One server at a time, and the instance it belongs to.
    server: Option<(String, HostServer)>,
    of: String,
    world: Option<WorldChoice>,
    saves: Vec<String>,
    has_world: bool,
    /// Whether e4mc has a build for this instance. None while asking.
    e4mc: Option<bool>,
    lan: Option<String>,
    command: Field,
    address: Field,
    /// Lines in the console when it was last drawn, to follow new ones.
    seen: usize,
    quit_after: bool,
    /// A friend's code being looked at, and what Modrinth says is in it.
    invite: Option<(Invite, Option<Result<Found, String>>)>,
    /// Test pictures only.
    demo: Option<View>,
}

/// What the tab shows of a server.
#[derive(Clone, Default)]
struct View {
    phase: ServerPhase,
    error: Option<String>,
    players: Vec<String>,
    lines: Vec<String>,
    memory: u64,
    domain: Option<String>,
    port: u16,
    left_out: Vec<String>,
}

/* ---------- invite codes ---------- */
const CODE: &str = "OGI1:";

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Invite {
    v: u8,
    n: String,
    mc: String,
    l: Loader,
    #[serde(default)]
    lv: Option<String>,
    /// The server to join.
    a: String,
    /// Modrinth project id, version id and the start of the file's SHA-1.
    #[serde(default)]
    m: Vec<(String, String, String)>,
    /// Names of the mods that aren't from Modrinth.
    #[serde(default)]
    x: Vec<String>,
}

#[derive(Clone, PartialEq, Debug)]
struct Found {
    mods: Vec<String>,
    versions: Vec<String>,
    missing: Vec<String>,
}

/// A name or IPv4 address, with or without a port. Nothing else may reach the game's command line.
fn address(s: &str) -> Option<String> {
    let s = s.trim();
    let (host, port) = s.split_once(':').map_or((s, None), |(h, p)| (h, Some(p)));
    let label = |l: &str| !l.is_empty() && l.len() < 64 && !l.starts_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let ok = host.len() < 200 && host.contains('.') && host.split('.').all(label) || host == "localhost";
    let ok = ok && port.is_none_or(|p| p.len() < 6 && p.chars().all(|c| c.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|p| p > 0));
    ok.then(|| s.to_string())
}

/// Shown on screen only, so it loses control and direction characters and stays short.
fn clean(s: &str, most: usize) -> String {
    s.chars().filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(most).collect::<String>().trim().to_string()
}

impl Invite {
    fn code(&self) -> String {
        format!("{CODE}{}", crate::world::letters(&serde_json::to_vec(self).unwrap_or_default()))
    }

    /// Anyone can write a code, so every part of it is checked before it is used.
    fn read(code: &str) -> Result<Invite, String> {
        let bad = "That invite code is damaged or incomplete. Ask your friend to copy it again.";
        let body = code.trim().strip_prefix(CODE).ok_or(bad)?;
        if body.len() > 40_000 {
            return Err("That invite code is too long to be one of Overgrove's.".into());
        }
        let bytes = net::base64(body);
        let version = serde_json::from_slice::<serde_json::Value>(&bytes).map_err(|_| bad)?["v"].as_u64();
        if version.ok_or(bad)? != 1 {
            return Err("That invite code is from another Overgrove. Update both and try again.".into());
        }
        let mut i: Invite = serde_json::from_slice(&bytes).map_err(|_| bad)?;
        let plain = |s: &str| !s.is_empty() && s.len() < 40 && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-+ ".contains(c)) && !s.contains("..");
        let id = |s: &str| s.len() == 8 && s.chars().all(|c| c.is_ascii_alphanumeric());
        let hash = |s: &str| s.len() == 12 && s.chars().all(|c| c.is_ascii_hexdigit());
        let ok = i.l != Loader::Bedrock && plain(&i.mc) && i.lv.as_deref().is_none_or(plain) && address(&i.a).is_some() && i.m.len() <= 500 && i.x.len() <= 50 && i.m.iter().all(|m| id(&m.0) && id(&m.1) && hash(&m.2));
        if !ok {
            return Err(bad.into());
        }
        i.n = clean(&i.n, 60);
        if i.n.is_empty() {
            i.n = "A friend's server".into();
        }
        i.x = i.x.iter().map(|x| clean(x, 60)).filter(|x| !x.is_empty()).collect();
        Ok(i)
    }

    fn of(i: &Instance, items: &[Item], address: String) -> Invite {
        // Horizon is a game, not a server: friends join with plain Minecraft.
        let l = if i.loader == Loader::Horizon { Loader::Vanilla } else { i.loader };
        let (mut m, mut x) = (vec![], vec![]);
        for item in items.iter().filter(|t| t.kind == What::Mod && !t.off && t.project != E4MC && l != Loader::Vanilla) {
            if item.project.len() == 8 && item.version.len() == 8 && item.sha1.len() >= 12 {
                m.push((item.project.clone(), item.version.clone(), item.sha1[..12].to_string()));
            } else if x.len() < 50 {
                x.push(clean(&item.title, 60));
            }
        }
        Invite { v: 1, n: clean(&i.name, 60), mc: i.version.clone(), l, lv: i.loader_version.clone(), a: address, m, x }
    }
}

/// Asks Modrinth what the code's mods are. A version that doesn't match its project and hash is left out.
fn look_up(i: &Invite) -> Result<Found, String> {
    let ids: Vec<&str> = i.m.iter().map(|m| m.1.as_str()).collect();
    let found = modrinth::by_ids(&ids, false)?;
    let titles = projects(&i.m.iter().map(|m| m.0.as_str()).collect::<Vec<_>>())?;
    let mut all = Found { mods: vec![], versions: vec![], missing: i.x.clone() };
    for (project, version, hash) in &i.m {
        let title = titles.iter().find(|t| t.id == *project).map_or_else(|| project.clone(), |t| clean(&t.title, 60));
        let fits = found.iter().find(|v| v.id == *version && v.project_id == *project).is_some_and(|v| v.file().is_ok_and(|f| f.hashes.sha1.starts_with(&hash.to_ascii_lowercase())));
        if fits {
            all.mods.push(title);
            all.versions.push(version.clone());
        } else {
            all.missing.push(title);
        }
    }
    Ok(all)
}

#[derive(Deserialize)]
struct Side {
    id: String,
    title: String,
    #[serde(default)]
    server_side: String,
}
fn projects(ids: &[&str]) -> Result<Vec<Side>, String> {
    let mut all = vec![];
    for some in ids.chunks(100) {
        all.extend(net::json::<Vec<Side>>(&format!("{API}/projects?ids={}", net::escape(&serde_json::json!(some).to_string())))?);
    }
    Ok(all)
}

fn job_key(id: &str) -> String {
    format!("host {id}")
}

impl App {
    /// The tab was opened: reads what it shows. Nothing runs until Start.
    pub(super) fn open_friends(&mut self, i: &Instance) {
        if self.friends.of != i.id {
            (self.friends.world, self.friends.seen) = (None, 0);
        }
        self.friends.of = i.id.clone();
        self.friends.lan = lan_address();
        let game = self.store.game_dir(&i.id);
        self.friends.saves = std::fs::read_dir(game.join("saves")).into_iter().flatten().flatten().filter(|e| e.path().join("level.dat").is_file()).filter_map(|e| e.file_name().into_string().ok()).take(40).collect();
        self.friends.has_world = server_dir(&self.store.root, &i.id).join("world/level.dat").is_file();
        self.friends.e4mc = None;
        if matches!(i.loader, Loader::Vanilla | Loader::Horizon) {
            self.friends.e4mc = Some(false);
            return;
        }
        let (id, lock) = (i.id.clone(), modrinth::Lock::of(i));
        self.later(move || modrinth::versions(E4MC, What::Mod, Some(&lock)).map(|v| !v.is_empty()), move |a, r| {
            if a.friends.of == id {
                match r {
                    Ok(has) => a.friends.e4mc = Some(has),
                    Err(e) => a.say(e),
                }
            }
        });
    }

    fn view(&self, id: &str) -> Option<View> {
        if let Some(v) = &self.friends.demo {
            return Some(v.clone());
        }
        let (_, s) = self.friends.server.as_ref().filter(|s| s.0 == id)?;
        Some(s.look(|x| View { phase: x.phase, error: x.error.clone(), players: x.players.clone(), lines: x.lines.iter().cloned().collect(), memory: x.memory, domain: x.domain.clone(), port: s.port, left_out: s.left_out.clone() }))
    }

    /// A server is up or being got ready for this instance.
    pub(super) fn hosting(&self, id: &str) -> bool {
        self.busy(&job_key(id)) || self.friends.server.as_ref().is_some_and(|(of, s)| of == id && s.alive())
    }

    /// An update restarts Overgrove, so it waits for the server.
    pub(super) fn hosting_holds_update(&mut self) -> bool {
        let on = server_alive() || self.jobs.list.iter().any(|j| j.key.starts_with("host "));
        if on {
            self.say("Stop your server first, then update.");
        }
        on
    }

    /// Closing while a server runs asks what should happen to it; quitting from the icon by the clock stops it properly first.
    pub fn may_close(&mut self, quitting: bool) -> bool {
        if !server_alive() {
            return true;
        }
        if !self.friends.quit_after {
            desktop::show(self.hwnd);
            // One that is stopping already leaves nothing to ask.
            if quitting || self.friends.server.as_ref().is_some_and(|s| s.1.look(|x| x.phase == ServerPhase::Stopping)) {
                self.stop_and_close();
            } else {
                self.open(Sheet::Hosting);
            }
        }
        false
    }

    fn stop_and_close(&mut self) {
        stop_server(Duration::ZERO);
        self.friends.quit_after = true;
        self.sheet = None;
        self.say("Stopping the server. Overgrove closes when the world is saved.");
    }

    pub(super) fn hosting_sheet(&mut self, u: &mut Ui, x: f32, y: f32, iw: f32, foot: f32) {
        let t = u.theme;
        u.block("Friends can only stay on while Overgrove runs. It can keep running as the icon by the clock; quitting from there stops the server.", x, y, iw, 15.0, false, t.soft);
        let half = (iw - 8.0) / 2.0;
        if u.button("stop and close", r(x, foot, half, 48.0), Kind::Quiet, None, "Stop the server", "Save the world, stop the server and close Overgrove", true) {
            self.stop_and_close();
        }
        if u.button("keep hosting", r(x + half + 8.0, foot, half, 48.0), Kind::Primary, None, "Keep it running", "Stay as the icon by the clock", true) {
            self.sheet = None;
            desktop::hide(self.hwnd);
            if !desktop::away() {
                self.say("Windows wouldn't add the icon by the clock, so the window stays open.");
            }
        }
    }

    pub(super) fn friends_tick(&mut self) {
        if !server_alive() {
            self.quit |= self.friends.quit_after;
            self.friends.quit_after = false;
            if self.sheet == Some(Sheet::Hosting) && self.friends.demo.is_none() {
                self.sheet = None;
            }
        }
    }

    fn host(&mut self, i: &Instance) {
        if !self.may("Hosting for friends") {
            return;
        }
        if server_alive() {
            return self.say("A server is already running. Stop it first.");
        }
        if self.jobs.list.iter().any(|j| j.key.starts_with("host ")) {
            return;
        }
        let world = self.friends.world.clone().unwrap_or(if self.friends.has_world { WorldChoice::Keep } else { WorldChoice::New });
        if matches!(world, WorldChoice::Copy(_)) && self.running(&i.id) {
            return self.say("Close the game first, so its world can be copied whole.");
        }
        self.friends.server = None;
        self.friends.seen = 0;
        let (root, i, items) = (self.store.root.clone(), i.clone(), self.items.clone());
        let memory_mb = i.memory_mb.unwrap_or(self.store.settings.memory_mb);
        let (key, title, id) = (job_key(&i.id), format!("Server for {}", i.name), i.id.clone());
        self.job(
            &key,
            &title,
            move |tick| {
                let ids: Vec<&str> = items.iter().filter(|t| t.kind == What::Mod && !t.project.is_empty()).map(|t| t.project.as_str()).collect();
                // Without Modrinth, each jar is still asked about itself.
                let screen: HashSet<String> = projects(&ids).unwrap_or_default().into_iter().filter(|p| p.server_side == "unsupported").map(|p| p.id).collect();
                let client_only = items.iter().filter(|t| screen.contains(&t.project)).filter_map(|t| t.file.strip_prefix("mods/").map(String::from)).collect();
                HostServer::start(prepare_server(&root, &i, &Ask { memory_mb, world, client_only }, tick)?)
            },
            move |a, server| {
                a.friends.server = Some((id, server));
                // A new or copied world is now the server's own.
                (a.friends.world, a.friends.has_world) = (None, true);
            },
        );
    }

    pub(super) fn friends_tab(&mut self, u: &mut Ui, v: Rect, i: &Instance) {
        match self.view(&i.id) {
            Some(s) if s.phase != ServerPhase::Stopped => self.running_server(u, v, i, s),
            s => self.no_server(u, v, i, s),
        }
    }

    fn running_server(&mut self, u: &mut Ui, v: Rect, i: &Instance, s: View) {
        let t = u.theme;
        let (x, w) = (v.x + 12.0, v.w - 24.0);
        let mut y = v.y;
        let words = match s.phase {
            ServerPhase::Starting => "Starting the server".to_string(),
            ServerPhase::Stopping => "Saving the world and stopping".to_string(),
            _ => format!("Running, {} online", count(s.players.len() as u64, "player")),
        };
        let sw = u.button_width("Stop", false, false);
        let pw = u.button_width("Play on it", true, false);
        u.text(&words, x, y + 4.0, w - sw - pw - 16.0, 17.0, true, t.ink);
        if s.memory > 0 {
            u.text(&format!("{} MB of memory in use", s.memory >> 20), x, y + 28.0, w - sw - pw - 16.0, 13.0, false, t.soft);
        }
        if u.button("stop server", r(x + w - sw, y + 2.0, sw, 40.0), Kind::Danger, None, "Stop", "Save the world and stop the server", s.phase != ServerPhase::Stopping) {
            if let Some((_, server)) = &self.friends.server {
                server.stop();
            }
        }
        if s.phase == ServerPhase::Running && self.play_button(u, "join own", r(x + w - sw - pw - 8.0, y + 2.0, pw, 40.0), "play", "Play on it", Some(i)) {
            self.start(&i.id, Some(format!("127.0.0.1:{}", s.port)));
        }
        y += 54.0;
        let lan = self.friends.lan.clone().map(|ip| format!("{ip}:{}", s.port));
        match &lan {
            Some(a) => y = self.address_row(u, "copy lan", x, y, w, "Same Wi-Fi", a),
            None => y += u.block("This PC isn't on a network, so friends can't reach it over Wi-Fi.", x, y, w, 14.0, false, t.bad) + 8.0,
        }
        if let Some(d) = &s.domain {
            y = self.address_row(u, "copy domain", x, y, w, "Internet", d);
        }
        let who = if s.players.is_empty() { "If Windows asks about Java and the firewall, allow private networks, or friends can't join.".to_string() } else { format!("Online: {}", s.players.join(", ")) };
        y += u.block(&who, x, y, w, 13.0, false, t.soft) + 8.0;
        if !s.left_out.is_empty() {
            y += self.left_out(u, x, y, w, &s.left_out);
        }
        let invite = s.domain.clone().or(lan);
        let bw = u.button_width("Copy invite code", true, false);
        if u.button("copy invite", r(x, y, bw, 40.0), Kind::Quiet, Some("copy"), "Copy invite code", "A code that sets up the same game for a friend and joins", invite.is_some() && s.phase == ServerPhase::Running) {
            self.copy_invite(i, invite.unwrap_or_default());
        }
        y += 50.0;
        self.console(u, r(x, y, w, (v.y + v.h - y - 52.0).max(40.0)), &s.lines);
        let cy = v.y + v.h - 44.0;
        let enter = u.field("server command", r(x, cy, w - 86.0, 40.0), &mut self.friends.command, "Command, such as whitelist add Steve", None);
        let ok = !self.friends.command.text.trim().is_empty();
        if (u.button("send command", r(x + w - 78.0, cy, 78.0, 40.0), Kind::Quiet, None, "Send", "", ok) || enter) && ok {
            if let Some((_, server)) = &self.friends.server {
                server.send(self.friends.command.text.trim().trim_start_matches('/'));
            }
            self.friends.command.set("");
        }
    }

    fn address_row(&mut self, u: &mut Ui, key: &str, x: f32, y: f32, w: f32, what: &str, a: &str) -> f32 {
        let t = u.theme;
        u.fill(r(x, y, w, 44.0), 13.0, t.sunk);
        u.text(what, x + 14.0, y + 13.0, 100.0, 13.0, false, t.soft);
        u.text(a, x + 112.0, y + 11.0, w - 164.0, 15.0, true, t.ink);
        if u.button(key, r(x + w - 42.0, y + 3.0, 38.0, 38.0), Kind::Ghost, Some("copy"), "", &format!("Copy the address {a}"), true) {
            let ok = win::copy(a);
            self.say(if ok { format!("Copied {a}") } else { "Another program is using the clipboard. Try again.".into() });
        }
        y + 52.0
    }

    fn left_out(&mut self, u: &mut Ui, x: f32, y: f32, w: f32, names: &[String]) -> f32 {
        let t = u.theme;
        let more = names.len().saturating_sub(3);
        let mut list = names.iter().take(3).map(|n| n.trim_end_matches(".jar")).collect::<Vec<_>>().join(", ");
        if more > 0 {
            list += &format!(" and {more} more");
        }
        u.block(&format!("Left out of the server, as they only work on screen: {list}"), x, y, w, 13.0, false, t.soft) + 8.0
    }

    fn console(&mut self, u: &mut Ui, view: Rect, lines: &[String]) {
        let t = u.theme;
        u.fill(view, 15.0, t.sunk);
        let inner = r(view.x + 14.0, view.y + 8.0, view.w - 20.0, view.h - 16.0);
        const ROW: f32 = 19.0;
        let end = (lines.len() as f32 * ROW - inner.h).max(0.0);
        // New lines are followed; scrolling up stays put until more arrive.
        let mark = lines.len() + lines.last().map_or(0, |l| l.len() * 1000);
        if self.friends.seen != mark {
            self.friends.seen = mark;
            u.scroll_to("console", end);
        }
        let off = u.scroll("console", inner, lines.len() as f32 * ROW);
        let before = inner;
        u.clip_to(Some(before));
        for (n, l) in lines.iter().enumerate().skip((off / ROW) as usize).take((inner.h / ROW) as usize + 2) {
            let bad = l.contains("ERROR") || l.contains("FATAL") || l.contains("Exception") || l.starts_with("Caused by");
            u.text(l, inner.x, inner.y + n as f32 * ROW - off, inner.w - 12.0, 13.0, false, if bad { t.bad } else { t.ink });
        }
        u.clip_to(None);
    }

    fn no_server(&mut self, u: &mut Ui, v: Rect, i: &Instance, last: Option<View>) {
        let t = u.theme;
        let height = u.last_height("friends height");
        let off = u.scroll("friends", v, height);
        u.clip_to(Some(v));
        let (x, w) = (v.x + 12.0, v.w - 24.0);
        let top = v.y - off;
        let mut y = top;
        if let Some(s) = last.as_ref().filter(|s| s.error.is_some()) {
            let e = s.error.clone().unwrap_or_default();
            let h = u.block_height(&e, w - 32.0, 15.0, true) + 24.0;
            u.fill(r(x, y, w, h), 15.0, t.sunk);
            u.block(&e, x + 16.0, y + 12.0, w - 32.0, 15.0, true, t.bad);
            y += h + 8.0;
            let tail: Vec<&String> = s.lines.iter().rev().take(6).rev().collect();
            if !tail.is_empty() {
                u.fill(r(x, y, w, tail.len() as f32 * 19.0 + 16.0), 15.0, t.sunk);
                for (n, l) in tail.iter().enumerate() {
                    u.text(l, x + 14.0, y + 8.0 + n as f32 * 19.0, w - 28.0, 13.0, false, t.ink);
                }
                y += tail.len() as f32 * 19.0 + 28.0;
            }
        }
        u.text("On the same Wi-Fi", x, y, w, 17.0, true, t.ink);
        y += 28.0;
        let mut about = "Overgrove runs Minecraft's server for this instance on your PC, with its own world. Your saves are never changed.".to_string();
        if i.loader == Loader::Horizon {
            about += " The server is plain Minecraft: Horizon and its mods stay on your side.";
        }
        y += u.block(&about, x, y, w, 14.0, false, t.soft) + 14.0;
        if self.busy(&job_key(&i.id)) {
            // The card at the bottom has the steps, the bar and Cancel.
            y += u.block("Getting the server ready. It starts by itself when everything is here.", x, y, w, 15.0, true, t.ink) + 14.0;
        } else {
            y = self.setup(u, x, y, w, i);
        }
        y += 14.0;
        y = self.internet(u, x, y, w, i);
        u.clip_to(None);
        u.set_height("friends height", y - top + 12.0);
    }

    /// Its key is one that holds a new start of the server, so the world can't change under the copy.
    fn world_back(&mut self, i: &Instance) {
        if self.hosting(&i.id) || self.jobs.list.iter().any(|j| j.key.starts_with("host ")) {
            return;
        }
        let (game, dir, name) = (self.store.game_dir(&i.id), server_dir(&self.store.root, &i.id), format!("{} server", i.name));
        let me = self.accounts.current().map(|a| a.id.clone()).unwrap_or_default();
        let id = i.id.clone();
        self.job(&format!("host back {id}"), "Copying the server's world", move |_| {
            world_back(&game, &dir, &name, |world, name| {
                // An unreadable level.dat is copied as it is.
                let _ = crate::saves::from_server(world, name, &me);
            })
        }, move |a, name| {
            if a.friends.of == id {
                a.friends.saves.push(name.clone());
            }
            a.read_worlds();
            a.say(format!("The server's world is in your worlds as \"{name}\"."));
        });
    }
    /// World, licence and Start.
    fn setup(&mut self, u: &mut Ui, x: f32, mut y: f32, w: f32, i: &Instance) -> f32 {
        let t = u.theme;
        let has = self.friends.has_world;
        let chosen = self.friends.world.clone().unwrap_or(if has { WorldChoice::Keep } else { WorldChoice::New });
        let mut chips = vec![];
        if has {
            chips.push(("The server's world".to_string(), WorldChoice::Keep));
        }
        chips.push(("A new world".to_string(), WorldChoice::New));
        chips.extend(self.friends.saves.iter().map(|s| (format!("Copy of {s}"), WorldChoice::Copy(s.clone()))));
        let mut bx = x;
        for (name, choice) in chips {
            let bw = (u.measure(&name, 15.0, true) + 24.0).min(w);
            if bx + bw > x + w {
                (bx, y) = (x, y + 42.0);
            }
            if self.choice(u, &name, r(bx, y, bw, 38.0), chosen == choice) {
                self.friends.world = Some(choice);
            }
            bx += bw + 4.0;
        }
        y += 46.0;
        if has && chosen != WorldChoice::Keep {
            y += u.block("The server's present world is kept beside the new one.", x, y, w, 13.0, false, t.soft) + 8.0;
        }
        if has && chosen == WorldChoice::Keep {
            let words = "Copy it to my worlds";
            let bw = u.button_width(words, true, false);
            if u.button("world back", r(x, y, bw, 40.0), Kind::Quiet, Some("copy"), words, "Adds the server's world to this instance's worlds, beside the ones you have", true) {
                self.world_back(i);
            }
            y += 52.0;
        }
        let accepted = eula_accepted(&self.store.root, &i.id);
        if !accepted {
            y += u.block(&format!("Running a server means agreeing to Minecraft's EULA ({EULA_LINK}). Read it, then accept it yourself."), x, y, w, 14.0, false, t.ink) + 8.0;
            let a = u.button_width("Read the EULA", false, false);
            let b = u.button_width("I accept the EULA", true, false);
            if u.button("read eula", r(x, y, a, 40.0), Kind::Quiet, None, "Read the EULA", EULA_LINK, true) {
                win::browse(EULA_LINK);
            }
            if u.button("accept eula", r(x + a + 8.0, y, b, 40.0), Kind::Quiet, Some("check"), "I accept the EULA", "", true) {
                if let Err(e) = accept_eula(&self.store.root, &i.id) {
                    self.say(e);
                }
            }
            y += 50.0;
        }
        let bw = u.button_width("Start server", true, false);
        if self.full_button(u, "start server", r(x, y, bw, 44.0), Kind::Primary, Some("play"), "Start server", "", accepted, "Hosting for friends") {
            self.host(i);
        }
        y + 52.0
    }

    /// e4mc, and an invite code for an address the player already has.
    fn internet(&mut self, u: &mut Ui, x: f32, mut y: f32, w: f32, i: &Instance) -> f32 {
        let t = u.theme;
        u.text("Over the internet", x, y, w, 17.0, true, t.ink);
        y += 28.0;
        let installed = self.items.iter().any(|m| m.project == E4MC && !m.off);
        let words = match (i.loader, self.friends.e4mc) {
            (Loader::Vanilla | Loader::Horizon, _) => "This needs the e4mc mod, which works with Fabric, Quilt, Forge and NeoForge.".to_string(),
            _ if installed => "e4mc is added. Friends connect through e4mc's service, not Overgrove's. The address appears here once your server runs, or in the game's chat when you open a world to LAN.".to_string(),
            (_, Some(false)) => format!("e4mc has no build for Minecraft {} with {} yet.", i.version, i.loader.label()),
            _ => "The free e4mc mod gives your game an internet address, with no router settings. Friends then connect through e4mc's service, not Overgrove's. Anyone with the address can try to join.".to_string(),
        };
        y += u.block(&words, x, y, w, 14.0, false, t.soft) + 10.0;
        if !installed && self.friends.e4mc == Some(true) {
            let bw = u.button_width("Add e4mc", true, false);
            if self.full_button(u, "add e4mc", r(x, y, bw, 40.0), Kind::Quiet, Some("plus"), "Add e4mc", "", true, "Hosting for friends") {
                self.install(What::Mod, E4MC, "e4mc", None);
            }
            y += 50.0;
        }
        y += u.block("Already have an address? Paste it to make an invite code.", x, y + 4.0, w, 14.0, false, t.soft) + 12.0;
        let bw = u.button_width("Copy invite code", true, false);
        u.field("invite address", r(x, y, w - bw - 8.0, 40.0), &mut self.friends.address, "Address, such as name.e4mc.link", None);
        let a = address(&self.friends.address.text);
        if self.full_button(u, "copy invite", r(x + w - bw, y, bw, 40.0), Kind::Quiet, Some("copy"), "Copy invite code", "", a.is_some(), "Hosting for friends") {
            self.copy_invite(i, a.unwrap_or_default());
        }
        y + 46.0
    }

    fn copy_invite(&mut self, i: &Instance, a: String) {
        let invite = Invite::of(i, &self.items, a);
        let ok = win::copy(&invite.code());
        self.say(match (ok, invite.x.len()) {
            (false, _) => "Another program is using the clipboard. Try again.".into(),
            (_, 0) => "Invite copied. Your friend chooses New instance, Bring one in, Paste a code.".into(),
            (_, n) => format!("Invite copied. It names {} that Modrinth doesn't have; send those yourself.", count(n as u64, "mod")),
        });
    }

    /// A friend's invite was pasted: show what it would make before making anything.
    pub(super) fn read_invite(&mut self, code: &str) {
        match Invite::read(code) {
            Err(e) => self.say(e),
            Ok(invite) => {
                let asked = invite.clone();
                self.friends.invite = Some((invite, None));
                self.open(Sheet::Invite);
                self.later(move || (look_up(&asked), asked), |a, (found, asked)| {
                    if let Some(x) = a.friends.invite.as_mut().filter(|x| x.0 == asked) {
                        x.1 = Some(found);
                    }
                });
            }
        }
    }

    pub(super) fn invite_sheet(&mut self, u: &mut Ui, x: f32, y: f32, iw: f32, foot: f32) {
        let t = u.theme;
        let Some((i, found)) = self.friends.invite.clone() else { return };
        u.text(&i.n, x, y, iw, 17.0, true, t.ink);
        let loader = if i.l == Loader::Vanilla { "no mods".to_string() } else { format!("{} {}", i.l.label(), i.lv.as_deref().unwrap_or_default()) };
        u.text(&format!("Minecraft {}, {}", i.mc, loader.trim()), x, y + 26.0, iw, 14.0, false, t.soft);
        u.text(&format!("Joins the server at {}", i.a), x, y + 46.0, iw, 14.0, false, t.soft);
        let view = r(x, y + 76.0, iw, foot - y - 118.0);
        let ready = match &found {
            None => {
                u.text("Asking Modrinth about the mods", view.x, view.y, iw, 14.0, false, t.soft);
                None
            }
            Some(Err(e)) => {
                u.block(e, view.x, view.y, iw, 14.0, false, t.bad);
                None
            }
            Some(Ok(f)) => {
                let mut rows: Vec<(String, bool)> = f.missing.iter().map(|m| (format!("Missing, not from Modrinth or changed: {m}"), true)).collect();
                rows.extend(f.mods.iter().map(|m| (m.clone(), false)));
                if rows.is_empty() {
                    rows.push(("No mods to download.".into(), false));
                }
                u.fill(view, 15.0, t.sunk);
                let inner = r(view.x + 14.0, view.y + 10.0, view.w - 20.0, view.h - 20.0);
                let off = u.scroll("invite mods", inner, rows.len() as f32 * 22.0);
                u.clip_to(Some(inner));
                for (n, (row, bad)) in rows.iter().enumerate() {
                    u.text(row, inner.x, inner.y + n as f32 * 22.0 - off, inner.w, 14.0, false, if *bad { t.bad } else { t.ink });
                }
                u.clip_to(None);
                Some(f.versions.clone())
            }
        };
        u.text("Only join people you know.", x, foot - 30.0, iw, 13.0, false, t.soft);
        if u.button("join invite", r(x, foot, iw, 48.0), Kind::Primary, None, "Create it and join", "", ready.is_some()) && self.may("Joining a friend's server") {
            self.join_invite(i, ready.unwrap_or_default());
        }
    }

    fn join_invite(&mut self, i: Invite, versions: Vec<String>) {
        self.sheet = None;
        self.friends.invite = None;
        let biome = self.free_biome();
        let shared = Shared::of_mods(i.n.clone(), i.mc, i.l, i.lv, &versions);
        self.job("from invite", "Setting up your friend's game", move |tick| shared.build(&mut Store::open(), biome, &place_of, tick), move |a, (made, gone)| {
            let id = made.id.clone();
            a.welcome_in(made);
            a.store.settings.servers.retain(|s| s.address != i.a || s.instance != id);
            a.store.settings.servers.insert(0, Server { name: i.n.clone(), address: i.a.clone(), instance: id.clone() });
            a.save();
            if gone > 0 {
                a.say(format!("{} couldn't be downloaded, so the server may not let you in.", count(gone as u64, "mod")));
            }
            a.start(&id, Some(i.a.clone()));
        });
        self.jobs.makes_instance("from invite");
    }

    /// Test pictures: what a server or an invite would look like, without either.
    pub(super) fn friends_demo(&mut self, what: &str) {
        let lines = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let log = ["[12:00:01] [Server thread/INFO]: Starting minecraft server version 1.21.1", "[12:00:04] [Server thread/INFO]: Preparing level \"world\"", "[12:00:09] [Server thread/INFO]: Done (5.2s)! For help, type \"help\"", "[12:01:10] [Server thread/INFO]: Alex joined the game", "[12:01:30] [Server thread/INFO]: Steve joined the game", "[12:02:02] [Server thread/INFO]: <Alex> nice island"];
        let base = View { port: 25565, lines: lines(&log), memory: 812 << 20, ..Default::default() };
        self.friends.lan = Some("192.168.1.23".into());
        match what {
            "starting" => self.friends.demo = Some(View { phase: ServerPhase::Starting, lines: lines(&log[..2]), ..base }),
            "running" => self.friends.demo = Some(View { phase: ServerPhase::Running, players: lines(&["Alex", "Steve"]), domain: Some("brave-fox.eu.e4mc.link".into()), left_out: lines(&["sodium.jar", "iris.jar"]), ..base }),
            "error" => self.friends.demo = Some(View { phase: ServerPhase::Stopped, error: Some("The server ran out of memory. Give the instance more in Options.".into()), lines: lines(&["[12:05:00] [Server thread/ERROR]: Encountered an unexpected exception", "java.lang.OutOfMemoryError: Java heap space"]), ..base }),
            "close" => {
                self.open(Sheet::Hosting);
            }
            "invite" => {
                let i = Invite { v: 1, n: "Alex's island".into(), mc: "1.21.1".into(), l: Loader::Fabric, lv: Some("0.16.9".into()), a: "brave-fox.eu.e4mc.link".into(), m: vec![], x: vec![] };
                let f = Found { mods: lines(&["Fabric API", "Lithium", "Farmer's Delight", "Waystones", "Jade", "Xaero's Minimap"]), versions: vec![], missing: lines(&["My own mod"]) };
                self.friends.invite = Some((i, Some(Ok(f))));
                self.open(Sheet::Invite);
            }
            _ => self.tab(manage::Tab::Friends),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invite() -> Invite {
        Invite { v: 1, n: "Ours".into(), mc: "1.21.1".into(), l: Loader::Fabric, lv: Some("0.16.9".into()), a: "192.168.1.5:25565".into(), m: vec![("P7dR8mSH".into(), "abcdEF12".into(), "0123456789ab".into())], x: vec!["Own".into()] }
    }

    #[test]
    fn an_invite_reads_back_and_refuses_the_rest() {
        assert_eq!(Invite::read(&invite().code()).unwrap(), invite());
        type Change = fn(&mut Invite);
        let wrong: [Change; 9] = [
            |i| i.v = 2,
            |i| i.mc = "..\\x".into(),
            |i| i.lv = Some("1/2".into()),
            |i| i.a = "-Xmx1G.x".into(),
            |i| i.a = "host.example:0".into(),
            |i| i.a = "a.b --demo".into(),
            |i| i.m[0].0 = "../../ab".into(),
            |i| i.m[0].2 = "zz".into(),
            |i| i.m = vec![i.m[0].clone(); 501],
        ];
        for change in wrong {
            let mut i = invite();
            change(&mut i);
            assert!(Invite::read(&i.code()).is_err(), "{i:?}");
        }
        let extra = format!("{CODE}{}", crate::world::letters(br#"{"v":1,"n":"a","mc":"1.21","l":"Vanilla","a":"a.b","jvm":"-x"}"#));
        assert!(Invite::read(&extra).is_err() && Invite::read("OGI1:!!!").is_err() && Invite::read(&format!("{CODE}{}", "A".repeat(50_000))).is_err());
        let mut named = invite();
        named.n = "a\u{202e}b\nc".into();
        assert_eq!(Invite::read(&named.code()).unwrap().n, "abc");
    }
}

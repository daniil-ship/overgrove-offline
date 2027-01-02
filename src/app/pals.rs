//! Friends: who is online, what they play, and invites. Off until turned on. The service is in `service/`.
use super::friends::clean;
use super::*;
use crate::{config, lang::tf};
use serde::Deserialize;
use std::{collections::HashSet, time::Duration};

const ROW: f32 = 54.0;

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
struct Answer {
    error: String,
    code: String,
    /// Seconds until the service wants to hear from us again.
    next: u64,
    waiting: u32,
    friends: Vec<Pal>,
    asks: Vec<Pal>,
    invites: Vec<Pal>,
}
#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
struct Pal {
    id: String,
    name: String,
    online: bool,
    playing: String,
    /// An invite's code.
    code: String,
}

#[derive(Default)]
pub struct Pals {
    read: bool,
    key: Option<String>,
    now: Option<Answer>,
    asking: bool,
    due: Option<Instant>,
    problem: Option<String>,
    add: Field,
    /// What was already told about.
    told: HashSet<String>,
    /// What the next press would really do.
    sure: String,
}

/// The service is trusted with who is friends, not with what is drawn.
fn tidy(mut a: Answer) -> Answer {
    for l in [&mut a.friends, &mut a.asks, &mut a.invites] {
        l.truncate(200);
        for p in l.iter_mut() {
            (p.name, p.playing) = (clean(&p.name, 32), clean(&p.playing, 60));
        }
    }
    a.friends.sort_by_key(|p| (!p.online, p.name.to_lowercase()));
    a.code = clean(&a.code, 20);
    a.next = a.next.clamp(30, 3600);
    a
}
fn wrong(e: &str) -> String {
    match e {
        "no code" => "Nobody has that friend code. Ask your friend to copy it again.",
        "self" => "That is your own code. Send it to a friend.",
        "full" => "One of you has too many friends or open requests.",
        "slow" => "That was a lot at once. Try again in a minute.",
        "unknown" => "That friend isn't there any more.",
        _ => "The friends service didn't understand that. Is Overgrove up to date?",
    }.into()
}

impl App {
    pub(super) fn has_pals(&self) -> bool {
        !config::FRIENDS.is_empty()
    }
    pub(super) fn pals_on(&self) -> bool {
        self.pals.key.is_some()
    }
    /// Requests and invites waiting for an answer.
    pub(super) fn pals_news(&self) -> bool {
        self.pals.now.as_ref().is_some_and(|a| !a.asks.is_empty() || !a.invites.is_empty())
    }

    /// The version and loader only: an instance's name is the player's own business.
    fn playing_now(&self) -> String {
        let id = if self.launch.is_some() && self.since.is_some() { Some(&self.playing_id) } else { self.background_runs.iter().find(|r| r.since.is_some()).map(|r| &r.id) };
        let Some(i) = id.and_then(|id| self.store.instances.iter().find(|i| i.id == *id)) else { return String::new() };
        if i.loader == Loader::Vanilla { format!("Minecraft {}", i.version) } else { format!("Minecraft {}, {}", i.version, i.loader.label()) }
    }

    pub(super) fn pals_tick(&mut self) {
        if !self.has_pals() {
            return;
        }
        if !self.pals.read {
            self.pals.read = true;
            self.pals.key = overgrove_core::friend_key(&self.store.root);
        }
        if self.pals.key.is_some() && !self.pals.asking && self.pals.due.is_none_or(|t| t <= Instant::now()) {
            self.ask_pals("hello", "", "");
        }
    }

    /// One request at a time; each answer is the whole picture.
    fn ask_pals(&mut self, what: &'static str, id: &str, code: &str) {
        let Some(key) = self.pals.key.clone().filter(|_| !self.pals.asking) else { return };
        self.pals.asking = true;
        let name = self.accounts.current().map_or("A player".into(), |a| a.name.clone());
        let body = serde_json::json!({ "key": key, "do": what, "id": id, "code": code, "name": name, "playing": self.playing_now() });
        self.later(move || crate::net::post::<Answer>(config::FRIENDS, &body), move |a, got| {
            a.pals.asking = false;
            a.pals.due = Some(Instant::now() + Duration::from_secs(90));
            // Turned off while it was under way.
            if a.pals.key.is_none() {
                return;
            }
            let got = match got {
                Err(e) => {
                    if what != "hello" {
                        a.say(e.clone());
                    }
                    a.pals.problem = Some(e);
                    return;
                }
                Ok(g) if !g.error.is_empty() => return a.say(wrong(&g.error)),
                Ok(g) => tidy(g),
            };
            if what == "forget" {
                overgrove_core::forget_friend_key(&a.store.root);
                a.pals = Pals { read: true, ..Default::default() };
                return a.say("Friends is off, and everything about you there is deleted.");
            }
            a.pals.problem = None;
            a.pals.due = Some(Instant::now() + Duration::from_secs(got.next));
            match what {
                "add" => {
                    a.pals.add.set("");
                    a.say("Done. You are friends once both of you have said yes.");
                }
                "invite" => a.say("Invite sent. It shows up at your friend's within a minute or two."),
                _ => {}
            }
            let fresh = |p: &Pal, kind: &str, told: &mut HashSet<String>| told.insert(format!("{kind} {} {}", p.id, p.code));
            let mut words = None;
            for p in &got.asks {
                if fresh(p, "ask", &mut a.pals.told) {
                    words = Some(tf!("{0} wants to be your friend. Answer in Play with friends.", p.name));
                }
            }
            for p in &got.invites {
                if fresh(p, "invite", &mut a.pals.told) {
                    words = Some(tf!("{0} invites you to play. Join in Play with friends.", p.name));
                }
            }
            if let Some(w) = words {
                a.say(w);
            }
            a.pals.now = Some(got);
            a.tell_client();
        });
    }

    /// The in-game client shows friends from a file, and never goes online itself.
    fn tell_client(&self) {
        let Some(now) = &self.pals.now else { return };
        let friends: Vec<_> = now.friends.iter().filter(|p| p.online).take(50).map(|p| serde_json::json!({ "name": p.name, "online": true, "playing": p.playing })).collect();
        let text = serde_json::json!({ "at": super::now(), "friends": friends }).to_string();
        for i in self.store.instances.iter().filter(|i| self.running(&i.id)) {
            let game = self.store.game_dir(&i.id);
            if game.join("mods").join("overgrove-client.jar").is_file() {
                let to = game.join("config").join("overgrove-friends.json");
                let part = to.with_extension("part");
                let _ = std::fs::create_dir_all(game.join("config")).and_then(|()| std::fs::write(&part, &text)).and_then(|()| std::fs::rename(&part, &to));
            }
        }
    }

    fn turn_on_pals(&mut self) {
        match overgrove_core::new_friend_key(&self.store.root) {
            Ok(k) => {
                self.pals.key = Some(k);
                self.ask_pals("hello", "", "");
            }
            Err(e) => self.say(e),
        }
    }

    /// The side of Play with friends about the player's friends.
    pub(super) fn pals_side(&mut self, u: &mut Ui, x: f32, mut y: f32, iw: f32, foot: f32) {
        let t = u.theme;
        if !self.pals_on() {
            y += u.block("See which friends are online and what they play, and send invites with one press.", x, y, iw, 15.0, false, t.ink) + 12.0;
            u.block("It is off until you turn it on. Overgrove's friends service then keeps your player name, your list of friends, when you were last online and which Minecraft version you play. Only friends you said yes to can see it. Turning it off deletes it all.", x, y, iw, 14.0, false, t.soft);
            if u.button("pals on", r(x, foot, iw, 48.0), Kind::Primary, Some("friends"), "Turn on friends", "", true) {
                self.turn_on_pals();
            }
            return;
        }
        let Some(now) = self.pals.now.clone() else {
            let words = self.pals.problem.clone().unwrap_or("Looking for your friends".into());
            u.block(&words, x, y, iw, 15.0, false, t.soft);
            return self.pals_off(u, x, foot);
        };
        let free = !self.pals.asking;
        let bw = u.button_width("Copy my code", true, false);
        let (a, b) = now.code.split_at(now.code.len().min(5));
        let shown = format!("{a}-{b}");
        u.text("Your friend code", x, y, iw - bw, 13.0, false, t.soft);
        u.text(&shown, x, y + 18.0, iw - bw, 18.0, true, t.ink);
        if u.button("pals copy", r(x + iw - bw, y, bw, 42.0), Kind::Quiet, Some("copy"), "Copy my code", "", true) {
            let ok = win::copy(&shown);
            self.say(if ok { "Code copied. Send it to a friend." } else { "Another program is using the clipboard. Try again." });
        }
        y += 54.0;
        let aw = u.button_width("Add", false, false);
        let enter = u.field("pals add", r(x, y, iw - aw - 8.0, 42.0), &mut self.pals.add, "A friend's code", None);
        let code = self.pals.add.text.trim().to_string();
        if (u.button("pals add go", r(x + iw - aw, y, aw, 42.0), Kind::Quiet, None, "Add", "", free && !code.is_empty()) || enter && !code.is_empty()) && free {
            self.ask_pals("add", "", &code);
        }
        y += 52.0;
        let view = r(x, y, iw, foot - y);
        let rows = now.invites.len() + now.asks.len() + now.friends.len();
        let off = u.scroll("pals", view, rows as f32 * ROW + 24.0);
        u.clip_to(Some(view));
        let mut y = view.y - off;
        let w = iw - 12.0;
        let invite = self.friends.party_code();
        for p in &now.invites {
            let jw = u.button_width("Join", false, false);
            u.text(&p.name, x, y + 8.0, w - jw - 60.0, 15.0, true, t.ink);
            u.text("Invites you to play", x, y + 28.0, w - jw - 60.0, 13.0, false, t.soft);
            if u.button(&format!("pals join {}", p.id), r(x + w - jw - 46.0, y + 6.0, jw, 40.0), Kind::Primary, None, "Join", "", true) {
                self.read_invite(&p.code);
            }
            if u.button(&format!("pals drop {}", p.id), r(x + w - 40.0, y + 6.0, 40.0, 40.0), Kind::Ghost, Some("close"), "", "Not now", free) {
                self.ask_pals("drop", &p.id, "");
            }
            y += ROW;
        }
        for p in &now.asks {
            let yw = u.button_width("Accept", false, false);
            u.text(&p.name, x, y + 8.0, w - yw - 60.0, 15.0, true, t.ink);
            u.text("Wants to be your friend", x, y + 28.0, w - yw - 60.0, 13.0, false, t.soft);
            if u.button(&format!("pals yes {}", p.id), r(x + w - yw - 46.0, y + 6.0, yw, 40.0), Kind::Primary, None, "Accept", "", free) {
                self.ask_pals("yes", &p.id, "");
            }
            if u.button(&format!("pals no {}", p.id), r(x + w - 40.0, y + 6.0, 40.0, 40.0), Kind::Ghost, Some("close"), "", "Decline", free) {
                self.ask_pals("remove", &p.id, "");
            }
            y += ROW;
        }
        for p in &now.friends {
            let sure = self.pals.sure == p.id;
            let label = if sure { "Remove" } else { "Invite" };
            let show = sure || invite.is_some() && p.online;
            let bw = if show { u.button_width(label, false, false) } else { 0.0 };
            u.fill(r(x + 2.0, y + 22.0, 9.0, 9.0), 4.5, if p.online { t.leaf } else { t.sunk });
            let status = if !p.online { "Offline".into() } else if p.playing.is_empty() { "Online".to_string() } else { tf!("Playing {0}", p.playing) };
            u.text(&p.name, x + 22.0, y + 8.0, w - bw - 80.0, 15.0, true, if p.online { t.ink } else { t.soft });
            u.text(&status, x + 22.0, y + 28.0, w - bw - 80.0, 13.0, false, t.soft);
            if show && u.button(&format!("pals do {}", p.id), r(x + w - bw - 46.0, y + 6.0, bw, 40.0), Kind::Quiet, None, label, "", free) {
                self.pals.sure.clear();
                if sure {
                    self.ask_pals("remove", &p.id, "");
                } else if let Some(c) = &invite {
                    self.ask_pals("invite", &p.id, c);
                }
            }
            if u.button(&format!("pals rid {}", p.id), r(x + w - 40.0, y + 6.0, 40.0, 40.0), Kind::Ghost, Some(if sure { "back" } else { "trash" }), "", &if sure { "Keep".to_string() } else { tf!("Remove {0}", p.name) }, true) {
                self.pals.sure = if sure { String::new() } else { p.id.clone() };
            }
            y += ROW;
        }
        if rows == 0 {
            u.block("No friends here yet. Send someone your code, or add theirs.", x, y + 6.0, w, 14.0, false, t.soft);
        } else if let Some(p) = &self.pals.problem {
            u.text(p, x, y + 4.0, w, 13.0, false, t.soft);
        } else if now.waiting > 0 {
            u.text("Some friends haven't answered you yet.", x, y + 4.0, w, 13.0, false, t.soft);
        }
        u.clip_to(None);
        self.pals_off(u, x, foot);
    }

    fn pals_off(&mut self, u: &mut Ui, x: f32, foot: f32) {
        let sure = self.pals.sure == "off";
        let label = if sure { "Yes, delete my friends list" } else { "Turn off and delete" };
        let bw = u.button_width(label, false, false);
        if u.button("pals off", r(x, foot + 8.0, bw, 40.0), Kind::Quiet, None, label, "", !self.pals.asking) {
            if sure {
                self.ask_pals("forget", "", "");
            }
            self.pals.sure = if sure { String::new() } else { "off".into() };
        }
        if sure {
            let nw = u.button_width("Keep", false, false);
            if u.button("pals keep", r(x + bw + 8.0, foot + 8.0, nw, 40.0), Kind::Ghost, None, "Keep", "", true) {
                self.pals.sure.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_strange_answer_is_made_safe() {
        let a: Answer = serde_json::from_str(r#"{"code":"ABCDEFGHJK","next":0,"new":1,"friends":[{"id":"1","name":"zed"},{"id":"2","name":"B\u202eo\n","online":true,"playing":"x"}]}"#).unwrap();
        let a = tidy(a);
        assert!(a.next == 30 && a.friends[0].name == "Bo" && a.friends[1].name == "zed" && a.asks.is_empty());
    }
}

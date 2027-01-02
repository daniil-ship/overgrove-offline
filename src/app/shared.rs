//! A world that friends host in turns: sharing it, taking a turn and giving it back. The folder itself is `crate::shared`.
use super::*;
use crate::lang::tf;
use crate::shared::{self, About, Book, Me, Mine, State, Turn};
use std::time::Duration;

/// How often an open dialog looks at the folder again.
const LOOK: Duration = Duration::from_secs(4);

#[derive(Default)]
pub struct Shared {
    book: Book,
    read: bool,
    /// The world the dialog is about: an instance and a folder in its saves.
    of: (String, String),
    state: Option<State>,
    asking: bool,
    looked: Option<Instant>,
    beat: Option<Instant>,
}

/// A version's numbers, or none for snapshots and the like, whose order the name doesn't tell.
fn numbers(v: &str) -> Option<Vec<u32>> {
    v.split('.').map(|p| p.parse().ok()).collect()
}
/// Minecraft opens a world from an older version, and breaks one from a newer.
fn opens(instance: &str, world: &str) -> bool {
    instance == world || matches!((numbers(instance), numbers(world)), (Some(i), Some(w)) if i >= w)
}
/// A friend's file says when, so it may say anything.
fn day(secs: u64) -> String {
    manage::when(UNIX_EPOCH + Duration::from_secs(secs.min(1 << 34)))
}
fn save_name(saves: &Path, name: &str) -> String {
    let name: String = name.chars().filter(|c| c.is_alphanumeric() || " -_'".contains(*c)).take(50).collect();
    let name = if name.trim().is_empty() { "Shared world" } else { name.trim() };
    (1..).map(|n| if n == 1 { name.to_string() } else { format!("{name} ({n})") }).find(|n| !saves.join(n).exists()).unwrap_or_default()
}

impl App {
    fn me(&self) -> (String, String, String) {
        let a = self.accounts.current();
        (self.shared.book.pc.clone(), a.map_or("A player".into(), |a| a.name.clone()), a.map(|a| a.id.clone()).unwrap_or_default())
    }
    fn book(&mut self, change: impl FnOnce(&mut Vec<Mine>)) {
        change(&mut self.shared.book.worlds);
        if let Err(e) = self.shared.book.save(&self.store.root) {
            self.say(e);
        }
        self.look_shared();
    }
    fn look_shared(&mut self) {
        self.shared.looked = None;
    }
    fn shared_world(&self) -> Option<Mine> {
        self.shared.book.of(&self.shared.of.0, &self.shared.of.1).cloned()
    }
    /// A turn is being taken or given back: the world must not change now.
    pub(super) fn turning(&self, id: &str) -> bool {
        self.busy(&format!("shared {id}"))
    }

    pub(super) fn shared_tick(&mut self) {
        if !self.shared.read {
            self.shared.read = true;
            self.shared.book = Book::load(&self.store.root);
            if let Some(w) = self.shared.book.worlds.iter().find(|w| w.out) {
                let words = tf!("It is still your turn in {0}. Give it back in Worlds when you are done.", w.save);
                self.say(words);
            }
        }
        let out: Vec<PathBuf> = self.shared.book.worlds.iter().filter(|w| w.out).map(|w| w.folder.clone()).collect();
        if !out.is_empty() && self.shared.beat.is_none_or(|t| t.elapsed() > shared::BEAT) {
            self.shared.beat = Some(Instant::now());
            let (pc, who, _) = self.me();
            // A folder that is away for a moment hears the next one.
            self.later(move || out.iter().for_each(|f| drop(shared::beat(f, &Me { pc: &pc, who: &who }))), |_, ()| ());
        }
        if self.sheet == Some(Sheet::Shared) && !self.shared.asking && self.shared.looked.is_none_or(|t| t.elapsed() > LOOK) {
            let Some(w) = self.shared_world() else { return };
            (self.shared.asking, self.shared.looked) = (true, Some(Instant::now()));
            let (pc, of) = (self.shared.book.pc.clone(), self.shared.of.clone());
            self.later(move || shared::state(&w.folder, &pc, w.out), move |a, s| {
                a.shared.asking = false;
                if a.shared.of == of {
                    a.shared.state = Some(s);
                }
            });
        }
    }

    pub(super) fn open_shared(&mut self, id: &str, save: &str) {
        let of = (id.to_string(), save.to_string());
        if self.shared.of != of {
            (self.shared.of, self.shared.state) = (of, None);
        }
        self.look_shared();
        self.open(Sheet::Shared);
    }

    /// Below the worlds: those shared with this instance that aren't on this PC yet, and a way to add one. Returns its height.
    pub(super) fn shared_rows(&mut self, u: &mut Ui, v: Rect, mut y: f32, i: &Instance, here: &[String], draw: bool) -> f32 {
        let (t, top) = (u.theme, y);
        let away: Vec<String> = self.shared.book.worlds.iter().filter(|w| w.instance == i.id && !here.contains(&w.save)).map(|w| w.save.clone()).collect();
        for w in &away {
            if draw {
                let bw = u.button_width("Open", false, false);
                u.text(w, v.x + 12.0, y + 13.0, v.w - bw - 50.0, 16.0, true, t.ink);
                u.text("Shared with you, not on this PC yet", v.x + 12.0, y + 37.0, v.w - bw - 50.0, 13.0, false, t.soft);
                if u.button(&format!("shared {w}"), r(v.x + v.w - 18.0 - bw, y + 12.0, bw, 42.0), Kind::Quiet, None, "Open", "", true) {
                    self.open_shared(&i.id, w);
                }
            }
            y += 66.0;
        }
        if draw {
            let bw = u.button_width("Add a friend's shared world", true, false);
            if u.button("shared add", r(v.x + 12.0, y + 6.0, bw, 42.0), Kind::Quiet, Some("plus"), "Add a friend's shared world", "", true) {
                self.add_shared(i);
            }
        }
        y + 60.0 - top
    }

    fn add_shared(&mut self, i: &Instance) {
        let Some(at) = win::pick_folder(self.hwnd, "Choose the shared folder your friend made") else { return };
        let Some(folder) = shared::find(&at) else {
            return self.say("There is no shared world in that folder. Ask your friend to share it with you, and wait until it has arrived.");
        };
        if let Some(w) = self.shared.book.worlds.iter().find(|w| w.folder == folder).cloned() {
            return self.open_shared(&w.instance, &w.save);
        }
        let Some(t) = shared::turns(&folder).into_iter().next() else { return };
        let save = save_name(&self.store.game_dir(&i.id).join("saves"), &t.name);
        let w = Mine { folder, instance: i.id.clone(), save: save.clone(), have: String::new(), out: false };
        self.book(|b| b.push(w));
        self.open_shared(&i.id, &save);
    }

    fn start_sharing(&mut self, i: &Instance, save: String) {
        if self.in_use(&i.id) {
            return;
        }
        let Some(inside) = win::pick_folder(self.hwnd, "Choose a folder you share with your friends") else { return };
        let (pc, who, _) = self.me();
        let (world, zip) = (self.store.game_dir(&i.id).join("saves").join(&save), self.packed());
        let (id, mc, loader, name) = (i.id.clone(), i.version.clone(), i.loader.label().to_string(), save.clone());
        self.job(&format!("shared {id}"), &tf!("Sharing {0}", save), move |tick| {
            manage::back_up(&world, &zip, tick)?;
            let done = shared::make(&inside, &name).and_then(|f| {
                let t = shared::give(&f, &Me { pc: &pc, who: &who }, "", &About { name: &name, mc: &mc, loader: &loader }, &zip, tick);
                if t.is_err() {
                    // Only goes when it is empty.
                    let _ = std::fs::remove_dir(&f);
                }
                t.map(|t| (f, t.id))
            });
            let _ = std::fs::remove_file(&zip);
            done
        }, move |a, (folder, have)| {
            a.book(|b| {
                b.retain(|w| (&w.instance, &w.save) != (&id, &save));
                b.push(Mine { folder, instance: id, save: save.clone(), have, out: false });
            });
            a.say(tf!("{0} is shared. Your friends add it once the folder has arrived on their PC.", save));
        });
    }
    /// Where a world is packed before it goes to the folder whole.
    fn packed(&self) -> PathBuf {
        self.store.root.join("cache").join("shared-world.zip")
    }

    fn take_turn(&mut self, i: &Instance, w: Mine, over: bool) {
        if self.in_use(&i.id) {
            return;
        }
        let (pc, who, me) = self.me();
        let (_, saves, keep) = self.world_places(i, &w.save);
        let (mc, id) = (i.version.clone(), i.id.clone());
        let on = w.clone();
        self.job(&format!("shared {id}"), &tf!("Taking your turn in {0}", w.save), move |tick| {
            let who = Me { pc: &pc, who: &who };
            let t = shared::take(&w.folder, &who, over, shared::SETTLE, tick)?;
            let done = (|| {
                if !opens(&mc, &t.mc) {
                    return Err(tf!("This world was last played in Minecraft {0}, and this instance has {1}. Update the instance first.", t.mc, mc));
                }
                let at = saves.join(&w.save);
                if t.id != w.have || !at.join("level.dat").is_file() {
                    timeline::restore(&w.folder.join(&t.file), &saves, &w.save, &keep, tick)?;
                    // Or this player would wake up as the last host, with their things.
                    if crate::saves::hand_over(&at, &w.save, &me, t.pc != who.pc).is_none() && t.pc != who.pc {
                        return Err("The world arrived, but its player could not be changed to you. Your friend may take the next turn.".to_string());
                    }
                }
                Ok(t.id.clone())
            })();
            if done.is_err() {
                let _ = shared::let_go(&w.folder, &who);
            }
            done
        }, move |a, have| {
            a.book(|b| {
                if let Some(w) = b.iter_mut().find(|w| w.folder == on.folder) {
                    (w.have, w.out) = (have, true);
                }
            });
            a.shared.beat = Some(Instant::now());
            (a.shared.state, a.shared.of) = (Some(State::Mine), (on.instance.clone(), on.save.clone()));
            a.read_worlds();
            a.say(tf!("It is your turn in {0}.", on.save));
            if a.sheet.is_none() {
                a.open(Sheet::Shared);
            }
        });
    }

    fn give_back(&mut self, i: &Instance, w: Mine) {
        if self.in_use(&i.id) {
            return;
        }
        let (pc, who, _) = self.me();
        let (world, zip) = (self.store.game_dir(&i.id).join("saves").join(&w.save), self.packed());
        let (mc, loader) = (i.version.clone(), i.loader.label().to_string());
        let on = w.clone();
        self.job(&format!("shared {}", i.id), &tf!("Giving back {0}", w.save), move |tick| {
            manage::back_up(&world, &zip, tick)?;
            let t = shared::give(&w.folder, &Me { pc: &pc, who: &who }, &w.have, &About { name: &w.save, mc: &mc, loader: &loader }, &zip, tick);
            let _ = std::fs::remove_file(&zip);
            t.map(|t| t.id)
        }, move |a, have| {
            a.book(|b| {
                if let Some(w) = b.iter_mut().find(|w| w.folder == on.folder) {
                    (w.have, w.out) = (have, false);
                }
            });
            a.shared.state = None;
            a.say(tf!("{0} is back in the shared folder. Keep this PC on until your cloud program is done.", on.save));
        });
    }
    /// The game closed: turns in its worlds go back by themselves.
    pub(super) fn shared_after(&mut self, id: &str) {
        let Some(i) = self.store.instances.iter().find(|i| i.id == id).cloned() else { return };
        // One at a time; a second one can be given back by hand.
        if let Some(w) = self.shared.book.worlds.iter().find(|w| w.instance == id && w.out).cloned() {
            self.give_back(&i, w);
        }
    }

    pub(super) fn shared_sheet(&mut self, u: &mut Ui, x: f32, mut y: f32, iw: f32, foot: f32) {
        let t = u.theme;
        let (id, save) = self.shared.of.clone();
        let Some(i) = self.store.instances.iter().find(|i| i.id == id).cloned() else {
            self.sheet = None;
            return;
        };
        let (half, free) = ((iw - 8.0) / 2.0, !self.turning(&id));
        let Some(w) = self.shared_world() else {
            y += u.block(&tf!("You and your friends can host {0} in turns. Put it in a folder you all have, such as a shared OneDrive or Google Drive folder. One of you plays at a time as the host, the others can join, and the next host goes on where you stopped.", save), x, y, iw, 15.0, false, t.ink) + 12.0;
            u.block("Everyone needs the same Minecraft version and mods. Share only with people you trust: everyone with the folder has the whole world.", x, y, iw, 13.0, false, t.soft);
            if u.button("share world", r(x, foot, iw, 48.0), Kind::Primary, Some("folder"), "Choose a shared folder", "", free) {
                self.start_sharing(&i, save);
            }
            return;
        };
        let stop = |a: &mut App, u: &mut Ui, at: Rect| {
            if u.button("shared stop", at, Kind::Quiet, None, "Stop sharing here", "The world and the folder stay", free) {
                let f = w.folder.clone();
                a.book(|b| b.retain(|w| w.folder != f));
                a.sheet = None;
            }
        };
        let (head, words) = match &self.shared.state {
            None => ("Looking in the shared folder".to_string(), String::new()),
            Some(State::Gone) => ("The shared folder isn't there".into(), tf!("It was at {0}. Check that your cloud program is running.", w.folder.display())),
            Some(State::Arriving) => ("The newest turn is on its way".into(), "Your cloud program is still bringing the world. This changes by itself when it is here.".into()),
            Some(State::Mine) => ("It is your turn".into(), "Play alone, or let your friends join. When you close Minecraft, Overgrove puts the world back for the next one.".into()),
            Some(State::Taken { who, since, silent: false }) => (tf!("{0} is hosting", who), tf!("Since {0}. Ask them for an invite code to join. It is free again when they close Minecraft.", day(*since))),
            Some(State::Taken { who, since, .. }) => (tf!("{0} never gave it back", who), tf!("Their turn began {0}, and their PC has been silent for a while. Ask them first: if you go on now and they played, you will have to choose between the two worlds.", day(*since))),
            Some(State::Split(_)) => ("Two of you played at the same time".into(), "Both worlds are kept. Choose together which one goes on. The other stays in the folder.".into()),
            Some(State::Free(t)) => ("It is free".into(), tf!("{0} played last, {1}.", t.who, day(t.when))),
        };
        u.text(&head, x, y, iw, 18.0, true, t.ink);
        y += 30.0;
        if !words.is_empty() {
            y += u.block(&words, x, y, iw, 15.0, false, t.soft) + 14.0;
        }
        match self.shared.state.clone() {
            Some(State::Free(_)) => {
                stop(self, u, r(x, foot, half, 48.0));
                if u.button("shared take", r(x + half + 8.0, foot, half, 48.0), Kind::Primary, None, "Take my turn", "", free) {
                    self.take_turn(&i, w, false);
                }
            }
            Some(State::Taken { silent: true, .. }) => {
                stop(self, u, r(x, foot, half, 48.0));
                if u.button("shared over", r(x + half + 8.0, foot, half, 48.0), Kind::Primary, None, "Go on without them", "", free) {
                    self.take_turn(&i, w, true);
                }
            }
            Some(State::Mine) => {
                let on = self.running(&id);
                if u.button("shared back", r(x, y, iw, 44.0), Kind::Quiet, Some("undo"), "Give the turn back", "Your friends can host then", free && !on) {
                    self.give_back(&i, w);
                }
                if u.button("shared alone", r(x, foot, half, 48.0), Kind::Quiet, Some("play"), "Play alone", "", free && !on) {
                    self.sheet = None;
                    self.start(&id, Some(format!("world:{save}")));
                }
                if u.button("shared friends", r(x + half + 8.0, foot, half, 48.0), Kind::Primary, Some("friends"), "Play with friends", "", free) {
                    self.party_in(&id, &save);
                }
            }
            Some(State::Split(both)) => {
                for c in both.iter().take(4) {
                    let label = tf!("{0}, {1}", c.who, day(c.when));
                    if u.button(&format!("shared {}", c.id), r(x, y, iw, 44.0), Kind::Quiet, None, &label, "", free) {
                        self.go_on_from(&w, c.clone());
                    }
                    y += 50.0;
                }
            }
            _ => stop(self, u, r(x, foot, iw, 48.0)),
        }
    }

    fn go_on_from(&mut self, w: &Mine, chosen: Turn) {
        let (pc, who, _) = self.me();
        match shared::choose(&w.folder, &Me { pc: &pc, who: &who }, &chosen) {
            Ok(_) => {
                self.shared.state = None;
                self.look_shared();
            }
            Err(e) => self.say(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_newer_world_never_opens_in_an_older_game() {
        assert!(opens("26.4.1", "26.4.1") && opens("26.4.1", "26.4") && opens("1.21.10", "1.21.9") && opens("26w01a", "26w01a"));
        assert!(!opens("26.4", "26.4.1") && !opens("1.21.9", "1.21.10") && !opens("26w01a", "26.4") && !opens("26.4", "26w01a"));
    }
}

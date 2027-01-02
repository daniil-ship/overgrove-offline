//! "Copy to another instance": worlds and chosen settings. The copying itself is in `core/src/copy.rs`.
use crate::lang::tf;
use super::*;

#[derive(Default)]
pub struct Pick {
    of: String,
    to: String,
    what: CopyWhat,
    /// Folder name, and the version that last saved it.
    worlds: Option<Vec<(String, Option<String>)>>,
}

/// Whether version `a` is known to be older than `b`. `all` is newest first.
fn older(a: &str, b: &str, all: &[&str]) -> bool {
    let at = |v: &str| all.iter().position(|x| *x == v);
    let numbers = |v: &str| v.split('.').map(|p| p.parse::<u32>().ok()).collect::<Option<Vec<_>>>();
    match (at(a), at(b)) {
        (Some(a), Some(b)) => a > b,
        _ => matches!((numbers(a), numbers(b)), (Some(a), Some(b)) if a < b),
    }
}

impl App {
    pub(super) fn copying(&self, id: &str) -> bool {
        self.jobs.list.iter().any(|j| j.key.strip_prefix("copy between ").is_some_and(|k| k.split(' ').any(|k| k == id)))
    }
    pub(super) fn open_copy(&mut self, from: &str) {
        let to = self.store.instances.iter().filter(|i| i.id != from && i.loader != Loader::Bedrock).max_by_key(|i| i.last_played).map(|i| i.id.clone());
        let Some(to) = to else { return self.say("There is only one instance. Make another, then copy to it.") };
        self.copy = Pick { of: from.into(), to, what: CopyWhat::default(), worlds: None };
        self.open(Sheet::Copy(from.into()));
        self.ask_versions();
        let (saves, own) = (self.store.game_dir(from).join("saves"), self.store.instances.iter().find(|i| i.id == from).map(|i| i.version.clone()));
        let of = from.to_string();
        self.later(
            move || {
                let mut w: Vec<_> = std::fs::read_dir(saves).into_iter().flatten().flatten().filter(|e| e.path().join("level.dat").is_file() && !e.file_name().to_string_lossy().starts_with(".overgrove-")).map(|e| (e.file_name().to_string_lossy().into_owned(), crate::saves::made_in(&e.path()).or_else(|| own.clone()))).collect();
                w.sort();
                w
            },
            move |a, w| {
                if a.copy.of == of {
                    a.copy.worlds = Some(w);
                }
            },
        );
    }
    pub(super) fn copy_sheet(&mut self, u: &mut Ui, from: &str, x: f32, y: f32, iw: f32, foot: f32) {
        let t = u.theme;
        let others: Vec<(String, String, String)> = self.store.instances.iter().filter(|i| i.id != from && i.loader != Loader::Bedrock).map(|i| (i.id.clone(), i.name.clone(), i.version.clone())).collect();
        let at = others.iter().position(|o| o.0 == self.copy.to).unwrap_or(0);
        let Some((to, name, version)) = others.get(at).cloned() else { return };
        u.text("Copy to", x, y, iw, 13.0, false, t.soft);
        let names: Vec<String> = others.iter().map(|o| format!("{} ({})", o.1, o.2)).collect();
        if let Some(n) = self.dropdown(u, "copy target", r(x, y + 22.0, iw, 44.0), "Copy to", &names, at) {
            self.copy.to = others[n].0.clone();
        }
        let v = r(x - 12.0, y + 78.0, iw + 24.0, foot - y - 140.0);
        let tall = u.last_height("copy list");
        let off = u.scroll("copy list", v, tall);
        u.clip_to(Some(v));
        let top = v.y - off;
        let mut line = top;
        let what = &mut self.copy.what;
        for (key, words, more, on) in [("copy keys", "Key bindings", "", &mut what.keys), ("copy video", "Video settings", "Render distance, field of view and the like", &mut what.video), ("copy sound", "Sound settings", "", &mut what.sound), ("copy servers", "Server list", "Only if the other instance has none", &mut what.servers)] {
            let h = if more.is_empty() { 44.0 } else { 56.0 };
            if u.switch(key, r(x - 12.0, line, iw + 24.0, h), words, more, *on) {
                *on = !*on;
            }
            line += h;
        }
        line += 10.0;
        u.text("Worlds", x, line, iw, 13.0, false, t.soft);
        line += 22.0;
        let all: Vec<&str> = self.versions.as_ref().and_then(|v| v.as_ref().ok()).map(|v| v.iter().map(|v| v.id.as_str()).collect()).unwrap_or_default();
        let mut newer = false;
        match &self.copy.worlds {
            None => u.text("Looking for worlds", x, line + 8.0, iw, 14.0, false, t.soft),
            Some(w) if w.is_empty() => u.text("No worlds here yet", x, line + 8.0, iw, 14.0, false, t.soft),
            Some(w) => {
                for (world, made) in w {
                    let on = self.copy.what.worlds.contains(world);
                    let more = made.as_ref().map_or_else(String::new, |m| tf!("Saved by Minecraft {0}", m));
                    if u.switch(&format!("copy world {world}"), r(x - 12.0, line, iw + 24.0, 56.0), world, &more, on) {
                        if on {
                            self.copy.what.worlds.retain(|x| x != world);
                        } else {
                            self.copy.what.worlds.push(world.clone());
                        }
                    }
                    newer |= on && made.as_ref().is_some_and(|m| older(&version, m, &all));
                    line += 56.0;
                }
            }
        }
        u.clip_to(None);
        u.set_height("copy list", line + 40.0 - top);
        let (note, warn) = if newer {
            (tf!("{0} runs an older Minecraft ({1}). A newer world may break there.", name, version), true)
        } else {
            ("Nothing is overwritten. Settings are backed up first.".to_string(), false)
        };
        u.block(&note, x, foot - 56.0, iw, 13.0, warn, if warn { t.ink } else { t.soft });
        let w = &self.copy.what;
        let any = !w.worlds.is_empty() || w.keys || w.video || w.sound || w.servers;
        if u.button("copy go", r(x, foot, iw, 48.0), Kind::Primary, Some("copy"), "Copy", "", any) {
            self.copy_now(from, &to, &name);
        }
    }
    fn copy_now(&mut self, from: &str, to: &str, name: &str) {
        if self.in_use(from) || self.in_use(to) {
            return;
        }
        self.sheet = None;
        let (a, b, what, name) = (from.to_string(), to.to_string(), self.copy.what.clone(), name.to_string());
        self.job(&format!("copy between {from} {to}"), &tf!("Copying to {0}", name), move |tick| copy_between(&Store::open(), &a, &b, &what, tick), move |app, done| {
            let mut words = Vec::new();
            match done.worlds.len() {
                0 => {}
                1 => words.push("1 world".to_string()),
                n => words.push(tf!("{0} worlds", n)),
            }
            if done.settings > 0 {
                words.push("settings".into());
            }
            if done.servers {
                words.push("the server list".into());
            }
            let mut said = if words.is_empty() { tf!("Nothing new to copy to {0}.", name) } else { tf!("Copied {0} to {1}.", words.join(", "), name) };
            for (old, new) in done.worlds.iter().filter(|w| w.0 != w.1) {
                said += &tf!(" {0} is there as {1}.", old, new);
            }
            for note in done.notes {
                said += &format!(" {note}");
            }
            app.say(said);
        });
    }
    /// For test scripts.
    pub(super) fn copy_step(&mut self, words: &str) {
        match words {
            "all" => {
                let worlds = self.copy.worlds.iter().flatten().map(|w| w.0.clone()).collect();
                self.copy.what = CopyWhat { worlds, keys: true, video: true, sound: true, servers: true };
            }
            "" => {
                if let Some(id) = self.current().map(|i| i.id.clone()) {
                    self.open_copy(&id);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn knows_which_version_is_older() {
        let all = ["26.1", "25w14a", "1.21.4", "1.8.9"];
        assert!(super::older("1.21.4", "26.1", &all) && super::older("1.8.9", "25w14a", &[]) == false);
        assert!(super::older("1.8.9", "1.21", &[]) && !super::older("26.1", "1.21.4", &all));
    }
}

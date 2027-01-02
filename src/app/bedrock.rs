//! Minecraft Bedrock: its instances, worlds, and add-ons from files. Windows holds one release and one Preview at a
//! time, with one folder each for everything. An instance can want a certain version; Play puts that one in first.
use crate::lang::tf;
use super::manage::{Tab, back_up, megabytes, read_backups, when};
use super::*;
use overgrove_core::bedrock::*;
use std::fs;

const SITE: &str = "https://www.curseforge.com/minecraft-bedrock";
pub(super) const FILES: [&str; 4] = ["mcaddon", "mcpack", "mcworld", "mctemplate"];
const ROW: f32 = 66.0;

/// The Downloads folder while an add-on is awaited: what was there, and the size of a new file at the last look.
struct Awaited {
    dir: PathBuf,
    known: Vec<PathBuf>,
    seen: Option<(PathBuf, u64)>,
    began: Instant,
    last: Instant,
}
#[derive(Default)]
pub struct State {
    games: Option<Vec<Installed>>,
    /// The official versions; None while asking.
    versions: Option<Result<Vec<Version>, String>>,
    /// The version chosen in New instance. Empty: the one Microsoft Store has.
    wanted: String,
    asked: bool,
    /// The Preview is chosen in New instance.
    preview: bool,
    /// Worlds and packs, or why there are none yet.
    read: Option<Result<(Vec<BedrockWorld>, Vec<Pack>), String>>,
    /// Names of backed up worlds, by folder.
    names: HashMap<String, String>,
    /// The world whose packs are switched.
    world: String,
    changing: bool,
    awaited: Option<Awaited>,
}

fn preview(i: &Instance) -> bool {
    i.version == "Preview"
}
/// Never the folder of an instance: those have no spaces.
fn backups(root: &Path, preview: bool) -> PathBuf {
    root.join("backups").join(if preview { "minecraft bedrock preview" } else { "minecraft bedrock" })
}
fn add_ons(dir: &Path) -> Vec<(PathBuf, u64)> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| FILES.iter().any(|f| x.eq_ignore_ascii_case(f)))).filter_map(|p| Some((p.metadata().ok()?.len(), p))).map(|(n, p)| (p, n)).collect()
}

impl App {
    pub(super) fn bedrock_now(&self) -> Option<Instance> {
        self.current().filter(|i| i.loader == Loader::Bedrock).cloned()
    }
    fn look_for_bedrock(&mut self) {
        self.ask_bedrock_versions();
        self.bedrock.games = None;
        self.later(installed, |a, g| a.bedrock.games = Some(g));
    }

    fn ask_bedrock_versions(&mut self) {
        if matches!(self.bedrock.versions, Some(Ok(_))) {
            return;
        }
        self.bedrock.versions = None;
        let root = self.store.root.clone();
        self.later(move || overgrove_core::bedrock::versions(&root), |a, v| a.bedrock.versions = Some(v));
    }
    /// Chooses a version. Some when another one was picked; empty for the one Microsoft Store has.
    fn bedrock_version(&mut self, u: &mut Ui, key: &str, b: Rect, preview: bool, now: &str) -> Option<String> {
        let mut names: Vec<String> = match &self.bedrock.versions {
            Some(Ok(v)) => v.iter().filter(|v| v.preview == preview).map(|v| v.name.clone()).collect(),
            _ => vec![],
        };
        if !now.is_empty() && !names.iter().any(|n| n == now) {
            names.insert(0, now.into());
        }
        names.insert(0, "The one from Microsoft Store".into());
        let at = names.iter().position(|n| n == now).unwrap_or(0);
        let n = self.dropdown(u, key, b, "Minecraft version", &names, at)?;
        Some(if n == 0 { String::new() } else { names[n].clone() })
    }

    // ---- New instance ----

    pub(super) fn bedrock_new(&mut self, u: &mut Ui, x: f32, mut y: f32, iw: f32, foot: f32, fresh: bool) {
        let t = u.theme;
        if fresh {
            self.look_for_bedrock();
        }
        y += u.block("Minecraft for Windows. Overgrove gets any official version since 1.21.120 from Microsoft's servers, backs up your worlds and puts add-ons in. You sign in inside the game, not here.", x, y + 4.0, iw, 15.0, false, t.soft) + 20.0;
        let mut bx = x - 2.0;
        for (n, p) in [("Release", false), ("Preview", true)] {
            let bw = u.measure(n, 15.0, true) + 24.0;
            if self.choice(u, n, r(bx, y, bw, 38.0), self.bedrock.preview == p) {
                self.bedrock.preview = p;
                self.bedrock.wanted.clear();
            }
            bx += bw + 4.0;
        }
        y += 54.0;
        let wanted = self.bedrock.wanted.clone();
        if let Some(v) = self.bedrock_version(u, "bedrock version", r(x, y, iw, 44.0), self.bedrock.preview, &wanted) {
            self.bedrock.wanted = v;
        }
        y += 58.0;
        if let Some(Err(e)) = &self.bedrock.versions {
            y += u.block(e, x, y, iw, 14.0, false, t.bad) + 8.0;
        }
        let p = self.bedrock.preview;
        let name = if p { "Minecraft Preview" } else { "Minecraft for Windows" };
        let Some(games) = self.bedrock.games.clone() else {
            u.text("Looking for the game", x, y, iw, 15.0, false, t.soft);
            return;
        };
        let game = games.iter().find(|g| g.preview == p);
        if !wanted.is_empty() {
            y += u.block(&if game.is_some_and(|g| g.is(&wanted)) { tf!("{0} {1} is installed.", name, wanted) } else { tf!("Play downloads {0}, about 2 GB, and Windows installs it. That takes a few minutes the first time.", wanted) }, x, y, iw, 15.0, true, t.ink) + 6.0;
            u.block("Windows keeps one version at a time, so changing it means downloading again. Your worlds are backed up first. Older versions can't open worlds from newer ones. You need to own the game on the account in Microsoft Store.", x, y, iw, 14.0, false, t.soft);
            self.bedrock_create_button(u, r(x, foot, iw, 48.0), &wanted);
            return;
        }
        let Some(game) = game else {
            y += u.block(&tf!("{0} isn't installed for this Windows user.", name), x, y, iw, 15.0, true, t.ink) + 6.0;
            u.block("Get it from Microsoft Store with the account that owns it, or choose a version above.", x, y, iw, 15.0, false, t.soft);
            let half = (iw - 8.0) / 2.0;
            if u.button("bedrock again", r(x, foot, half, 48.0), Kind::Quiet, None, "Look again", "", true) {
                self.look_for_bedrock();
            }
            if u.button("bedrock store", r(x + half + 8.0, foot, half, 48.0), Kind::Primary, None, "Open Microsoft Store", "", true) {
                open_store(p);
            }
            return;
        };
        y += u.block(&tf!("{0} {1} is installed.", name, shown(&game.version)), x, y, iw, 15.0, true, t.ink) + 6.0;
        u.block("Its worlds and packs belong to the game itself, so every Bedrock instance sees the same ones.", x, y, iw, 15.0, false, t.soft);
        self.bedrock_create_button(u, r(x, foot, iw, 48.0), "");
    }
    fn bedrock_create_button(&mut self, u: &mut Ui, b: Rect, wanted: &str) {
        let p = self.bedrock.preview;
        let have = self.store.instances.iter().find(|i| i.loader == Loader::Bedrock && preview(i) == p && i.loader_version.as_deref().unwrap_or("") == wanted).map(|i| i.id.clone());
        let words = if have.is_some() { "Go to your Bedrock instance" } else if p { "Create Bedrock Preview" } else { "Create Bedrock" };
        if u.button("create", b, Kind::Primary, None, words, "", true) {
            match have {
                Some(i) => {
                    self.sheet = None;
                    self.select(&i);
                }
                None => self.create_bedrock(),
            }
        }
    }
    fn create_bedrock(&mut self) {
        let p = self.bedrock.preview;
        let typed = self.name.text.trim().to_string();
        let name = if typed.is_empty() { named(p, &self.bedrock.wanted) } else { typed };
        let wanted = Some(self.bedrock.wanted.clone()).filter(|w| !w.is_empty());
        let biome = self.free_biome();
        match self.store.create(&name, if p { "Preview" } else { "Release" }, Loader::Bedrock) {
            Ok(i) => {
                self.sheet = None;
                self.select(&i.id);
                self.record(|i| (i.biome, i.loader_version) = (biome, wanted));
            }
            Err(e) => self.say(e),
        }
    }

    // ---- Playing ----

    /// True when this is Bedrock's to start: it needs no account of Overgrove's.
    pub(super) fn bedrock_start(&mut self, id: &str, join: &Option<String>) -> bool {
        if !self.store.instances.iter().any(|i| i.id == id && i.loader == Loader::Bedrock) {
            return false;
        }
        if join.as_ref().is_some_and(|j| !j.starts_with("world:")) {
            self.say("That one is for Java Edition. Choose a Java instance, then join.");
        } else if self.bedrock_busy() {
            self.say("Overgrove is working on Bedrock's files. Play when it is done.");
        } else if let Some(wanted) = self.store.instances.iter().find(|i| i.id == id).and_then(|i| i.loader_version.clone()) {
            self.put_bedrock_in(id, wanted, join.clone());
        } else {
            self.start_confirmed(id, join.clone(), false);
            self.playing_as.clear();
        }
        true
    }
    /// Makes sure Windows has the version an instance wants, then plays. The worlds are backed up before anything changes.
    fn put_bedrock_in(&mut self, id: &str, wanted: String, join: Option<String>) {
        let Some(p) = self.store.instances.iter().find(|i| i.id == id).map(preview) else { return };
        let (root, of) = (self.store.root.clone(), id.to_string());
        self.job(&format!("bedrock version {id}"), &tf!("Getting Bedrock {0} ready", wanted), move |tick| {
            if installed().iter().any(|g| g.preview == p && g.is(&wanted)) {
                return Ok(());
            }
            let game = Bedrock::open(p);
            game.free()?;
            let v = overgrove_core::bedrock::versions(&root)?.into_iter().find(|v| v.preview == p && v.name == wanted).ok_or_else(|| tf!("Bedrock {0} isn't on Microsoft's servers any more. Choose another version in the instance's options.", wanted))?;
            let package = download(&root, &v, &|need| {
                let free = win::free_space(&root);
                if free < need { Err(tf!("Bedrock {0} needs {1} of free space while it installs, and there is {2}.", wanted, megabytes(need), megabytes(free))) } else { Ok(()) }
            }, tick)?;
            game.free()?;
            for w in game.worlds() {
                if !tick(&tf!("Backing up {0}", w.name), 0.0) {
                    return Err(crate::net::CANCELLED.into());
                }
                let dir = backups(&root, p).join(&w.id);
                let to = super::timeline::free_name(&dir, &super::timeline::stamp());
                back_up(&w.dir, &to, &|_, _| tick(&tf!("Backing up {0}", w.name), 0.0))?;
                let _ = fs::write(dir.join("levelname.txt"), &w.name);
                overgrove_core::cloud::made(&root, &to);
            }
            if !tick("Windows is installing it. This can take some minutes", 0.0) {
                return Err(crate::net::CANCELLED.into());
            }
            let done = put_in(&package, &v);
            // Kept after a failure, so trying again doesn't download it again.
            if done.is_ok() {
                let _ = fs::remove_file(&package);
            }
            done
        }, move |a, ()| {
            a.start_confirmed(&of, join, false);
            a.playing_as.clear();
        });
    }
    fn bedrock_busy(&self) -> bool {
        self.bedrock.changing || self.jobs.list.iter().any(|j| j.key.starts_with("bedrock "))
    }
    pub(super) fn bedrock_folder(&mut self, i: &Instance) {
        match Bedrock::open(preview(i)).folder() {
            Ok(d) => win::open(&d),
            Err(e) => self.say(e),
        }
    }

    // ---- Reading ----

    pub(super) fn bedrock_tab(&mut self, t: Tab, i: &Instance) {
        self.manage.tab = Some(match t {
            Tab::Worlds | Tab::Options => t,
            _ => Tab::Content,
        });
        self.manage.name.set(&i.name);
        self.manage.group.set(&i.group);
        self.read_bedrock(i);
    }
    pub(super) fn read_bedrock(&mut self, i: &Instance) {
        let (p, id) = (preview(i), i.id.clone());
        let restoring = self.busy(&format!("restore {id}"));
        let keep = backups(&self.store.root, p);
        let cloud = self.store.settings.cloud_folder.clone();
        self.later(
            move || {
                let b = Bedrock::open(p);
                let read = b.folder().map(|_| {
                    // While the game runs its folders are left alone.
                    if !restoring && b.free().is_ok() {
                        b.world_folder().iter().for_each(|w| super::timeline::recover(w));
                    }
                    (b.worlds(), b.packs())
                });
                let mut saved = read_backups(&keep);
                saved.extend(super::cloud::found(&cloud, true));
                let names = fs::read_dir(&keep).into_iter().flatten().flatten().filter_map(|e| Some((e.file_name().into_string().ok()?, fs::read_to_string(e.path().join("levelname.txt")).ok()?))).collect();
                (read, saved, names)
            },
            move |a, (read, saved, names)| {
                if a.current().is_some_and(|i| i.id == id) {
                    a.bedrock.read = Some(read);
                    a.bedrock.names = names;
                    a.manage.worlds = Some((vec![], saved));
                }
            },
        );
    }
    /// For the timeline of backups: what a world is called, where it lies, and where its backups go.
    pub(super) fn world_places(&self, i: &Instance, world: &str) -> (String, PathBuf, PathBuf) {
        if i.loader != Loader::Bedrock {
            return (world.into(), self.store.game_dir(&i.id).join("saves"), self.store.root.join("backups").join(&i.id).join(world));
        }
        let now = self.bedrock.read.as_ref().and_then(|r| r.as_ref().ok()).and_then(|r| r.0.iter().find(|w| w.id == world));
        let name = now.map(|w| w.name.clone()).or_else(|| self.bedrock.names.get(world).cloned()).unwrap_or(world.into());
        let game = Bedrock::open(preview(i));
        let saves = now.and_then(|w| w.dir.parent().map(Path::to_path_buf)).or_else(|| game.world_folder().ok()).unwrap_or_default();
        (name, saves, backups(&self.store.root, preview(i)).join(world))
    }

    // ---- Add-ons ----

    pub(super) fn add_ons(&mut self, u: &mut Ui, v: Rect, i: &Instance) {
        let t = u.theme;
        let aw = u.button_width("Add a file", true, false);
        if u.button("bedrock file", r(v.x + v.w - 8.0 - aw, v.y, aw, 42.0), Kind::Primary, Some("plus"), "Add a file", "Or drop it on this window", true) {
            if let Some(f) = win::pick(self.hwnd, "Choose an add-on or world", "Bedrock add-ons and worlds|*.mcaddon;*.mcpack;*.mcworld;*.mctemplate") {
                self.bedrock_add(f);
            }
        }
        let fw = u.button_width("Find add-ons", true, false);
        if u.button("bedrock find", r(v.x + v.w - 16.0 - aw - fw, v.y, fw, 42.0), Kind::Quiet, Some("search"), "Find add-ons", "Opens CurseForge in your browser", true) {
            self.find_add_ons();
        }
        let read = match self.bedrock.read.take() {
            None => {
                u.text("Reading your packs", v.x + 12.0, v.y + 58.0, v.w, 15.0, false, t.soft);
                return;
            }
            Some(Err(e)) => {
                u.block(&e, v.x + 12.0, v.y + 58.0, v.w - 24.0, 15.0, false, t.soft);
                self.bedrock.read = Some(Err(e));
                return;
            }
            Some(Ok(r)) => r,
        };
        let (worlds, packs) = &read;
        let at = worlds.iter().position(|w| w.id == self.bedrock.world).unwrap_or(0);
        if !worlds.is_empty() {
            let names: Vec<String> = worlds.iter().map(|w| tf!("On in {0}", w.name)).collect();
            let dw = (v.w - aw - fw - 34.0).clamp(80.0, 300.0);
            if let Some(n) = self.dropdown(u, "bedrock world", r(v.x + 8.0, v.y, dw, 42.0), "World whose packs are switched", &names, at) {
                self.bedrock.world = worlds[n].id.clone();
            }
        }
        let words = if packs.is_empty() {
            "No add-ons yet. Add an .mcaddon, .mcpack, .mcworld or .mctemplate file, or drop it on this window."
        } else if worlds.is_empty() {
            "Make a world in Minecraft first. Then you can switch packs on for it here."
        } else {
            "The switches are for the world chosen above. Some add-ons also need Experiments, in that world's settings in the game."
        };
        let head = 54.0 + u.block(words, v.x + 12.0, v.y + 54.0, v.w - 24.0, 13.0, false, t.soft) + 8.0;
        let view = r(v.x, v.y + head, v.w, v.h - head);
        let off = u.scroll("managed", view, packs.len() as f32 * ROW);
        u.clip_to(Some(view));
        for (n, p) in packs.iter().enumerate().skip((off / ROW) as usize).take((view.h / ROW) as usize + 2) {
            let b = r(view.x, view.y + n as f32 * ROW - off, view.w - 10.0, ROW);
            let icon = r(b.x + 8.0, b.y + 11.0, 44.0, 44.0);
            match &p.icon {
                Some(f) => self.picture(u, &f.to_string_lossy(), 128, icon, 10.0),
                None => {
                    u.fill(icon, 10.0, t.sunk);
                    u.icon("import", icon.x + 11.0, icon.y + 11.0, 22.0, t.soft);
                }
            }
            let sub = if p.about.is_empty() || p.about == p.name { format!("{} {}", p.kind.label(), p.version()) } else { format!("{} {}. {}", p.kind.label(), p.version(), p.about) };
            let key = p.dir.to_string_lossy();
            let row = r(b.x + 56.0, b.y + 4.0, b.w - 106.0, ROW - 8.0);
            match worlds.get(at).filter(|_| p.switches()) {
                Some(w) => {
                    let on = w.packs.contains(&p.uuid);
                    if u.switch(&format!("pack {key}"), row, &p.name, &sub, on) && !self.bedrock.changing {
                        let (dir, pack) = (w.dir.clone(), p.clone());
                        self.change_bedrock(i, move |b| b.set_pack(&dir, &pack, !on));
                    }
                }
                None => {
                    u.text(&p.name, row.x + 12.0, row.y + 10.0, row.w - 20.0, 15.0, true, t.ink);
                    u.text(&sub, row.x + 12.0, row.y + 31.0, row.w - 20.0, 13.0, false, t.soft);
                }
            }
            if u.button(&format!("bin pack {key}"), r(b.x + b.w - 48.0, b.y + 12.0, 42.0, 42.0), Kind::Ghost, Some("trash"), "", "Move pack to the Recycle Bin", !self.bedrock.changing) {
                let dir = p.dir.clone();
                self.change_bedrock(i, move |b| b.free().and_then(|()| win::recycle(&dir)));
            }
        }
        u.clip_to(None);
        self.bedrock.read.get_or_insert(Ok(read));
    }
    /// A short change to the game's folder, off this thread.
    fn change_bedrock(&mut self, i: &Instance, f: impl FnOnce(&Bedrock) -> Result<(), String> + Send + 'static) {
        if self.running(&i.id) || self.bedrock_busy() || self.busy(&format!("restore {}", i.id)) {
            self.say(if self.running(&i.id) { "Close Minecraft first." } else { "Overgrove is still working on Bedrock's files. Try again when it is done." });
            return;
        }
        let (p, of) = (preview(i), i.clone());
        self.bedrock.changing = true;
        self.later(move || f(&Bedrock::open(p)), move |a, done| {
            a.bedrock.changing = false;
            if let Err(e) = done {
                a.say(e);
            }
            if a.current().is_some_and(|i| i.id == of.id) {
                a.read_bedrock(&of);
            }
        });
    }
    /// The chosen Bedrock instance, or the first there is. Says what to do when there is none.
    fn some_bedrock(&mut self) -> Option<Instance> {
        let i = self.bedrock_now().or_else(|| self.store.instances.iter().find(|i| i.loader == Loader::Bedrock).cloned());
        if i.is_none() {
            self.say("Make a Bedrock instance first: press New, then Bedrock.");
        }
        i
    }
    pub(super) fn bedrock_add(&mut self, f: PathBuf) {
        let Some(i) = self.some_bedrock() else { return };
        if self.running(&i.id) {
            self.say("Close Minecraft first, then add it again.");
            return;
        }
        let (name, p) = (f.file_name().unwrap_or_default().to_string_lossy().into_owned(), preview(&i));
        // Its own key for each file, so several can be dropped at once.
        self.job(&format!("bedrock add {name}"), &tf!("Adding {0}", name), move |tick| Bedrock::open(p).install(&f, &win::recycle, tick), move |a, words| {
            if a.current().is_some_and(|c| c.id == i.id) {
                a.read_bedrock(&i);
            }
            a.say(words);
        });
    }
    pub(super) fn find_add_ons(&mut self) {
        let Some(i) = self.some_bedrock() else { return };
        self.select(&i.id);
        win::browse(SITE);
        let Some(dir) = win::downloads() else { return };
        self.await_add_on(dir);
        self.say("Download an add-on there. Overgrove then asks whether to put it in.");
    }
    fn await_add_on(&mut self, dir: PathBuf) {
        let known = add_ons(&dir).into_iter().map(|p| p.0).collect();
        self.bedrock.awaited = Some(Awaited { dir, known, seen: None, began: Instant::now(), last: Instant::now() });
    }
    /// Looks for the finished download, for half an hour at most.
    pub(super) fn watch_add_ons(&mut self) {
        let free = self.sheet.is_none() && self.launch.is_none();
        let Some(w) = &mut self.bedrock.awaited else { return };
        if !free || w.last.elapsed().as_millis() < 1000 {
            return;
        }
        w.last = Instant::now();
        if w.began.elapsed().as_secs() > 1800 {
            self.bedrock.awaited = None;
            return;
        }
        let new = add_ons(&w.dir).into_iter().find(|p| p.1 > 0 && !w.known.contains(&p.0));
        // The same size twice: the browser is done with it.
        if new.is_some() && new == w.seen {
            let (p, _) = new.unwrap_or_default();
            w.known.push(p.clone());
            w.seen = None;
            self.open(Sheet::AddOn(p));
        } else {
            w.seen = new;
        }
    }
    pub(super) fn add_on_sheet(&mut self, u: &mut Ui, f: &Path, x: f32, y: f32, iw: f32, foot: f32) {
        let t = u.theme;
        u.block(&tf!("\"{0}\" was just downloaded. Overgrove checks it, then puts it into Minecraft Bedrock.", f.file_name().unwrap_or_default().to_string_lossy()), x, y, iw, 15.0, false, t.soft);
        let half = (iw - 8.0) / 2.0;
        if u.button("no add-on", r(x, foot, half, 48.0), Kind::Quiet, None, "Not now", "", true) {
            self.sheet = None;
        }
        if u.button("yes add-on", r(x + half + 8.0, foot, half, 48.0), Kind::Primary, None, "Add it", "", true) {
            self.sheet = None;
            self.bedrock_add(f.into());
        }
    }

    // ---- Worlds ----

    pub(super) fn bedrock_worlds(&mut self, u: &mut Ui, v: Rect, i: &Instance) {
        let t = u.theme;
        let (Some(read), Some((none, saved))) = (self.bedrock.read.take(), self.manage.worlds.take()) else {
            u.text("Reading your worlds", v.x + 12.0, v.y + 12.0, v.w, 15.0, false, t.soft);
            return;
        };
        let worlds: &[BedrockWorld] = read.as_ref().map_or(&[], |r| &r.0);
        let words = match &read {
            Err(e) => Some(e.as_str()),
            Ok(_) if worlds.is_empty() && saved.is_empty() => Some("No worlds yet. Those you make in Minecraft appear here, and you can back them up."),
            _ => None,
        };
        let head = words.map_or(0.0, |w| u.block_height(w, v.w - 24.0, 15.0, false) + 24.0);
        let off = u.scroll("managed", v, head + worlds.len() as f32 * ROW + super::timeline::height(&saved));
        u.clip_to(Some(v));
        let mut y = v.y - off;
        if let Some(w) = words {
            u.block(w, v.x + 12.0, y + 12.0, v.w - 24.0, 15.0, false, t.soft);
        }
        y += head;
        for w in worlds {
            let b = r(v.x, y, v.w - 10.0, ROW);
            y += ROW;
            if b.y + ROW < v.y || b.y > v.y + v.h {
                continue;
            }
            let icon = r(b.x + 8.0, b.y + 13.0, 71.0, 40.0);
            match &w.icon {
                Some(f) => self.picture(u, &f.to_string_lossy(), 256, icon, 8.0),
                None => {
                    u.fill(icon, 8.0, t.sunk);
                    u.icon("image", icon.x + 25.0, icon.y + 9.0, 22.0, t.soft);
                }
            }
            let mut x = b.x + b.w - 50.0;
            if u.button(&format!("bedrock world {}", w.id), r(x, b.y + 12.0, 42.0, 42.0), Kind::Ghost, Some("folder"), "", "Open folder", true) {
                win::open(&w.dir);
            }
            let bw = u.button_width("Back up", false, false);
            x -= bw + 8.0;
            let key = format!("bedrock back up {}", w.id);
            if u.button(&key, r(x, b.y + 12.0, bw, 42.0), Kind::Quiet, None, "Back up", "", !self.busy(&key)) {
                self.back_up_bedrock(&key, w, i);
            }
            // The Preview's own link isn't documented, and a link opens the game the way that updates it.
            if !preview(i) && i.loader_version.is_none() {
                let pw = u.button_width("Play", false, false);
                x -= pw + 8.0;
                if u.button(&format!("bedrock play {}", w.id), r(x, b.y + 12.0, pw, 42.0), Kind::Quiet, None, "Play", "Go straight into this world", true) {
                    self.start(&i.id, Some(format!("world:{}", w.id)));
                }
            }
            let tx = icon.x + icon.w + 12.0;
            u.text(&w.name, tx, b.y + 13.0, x - tx - 8.0, 16.0, true, t.ink);
            u.text(&format!("{}, {}", w.played.map_or("Never saved".into(), when), megabytes(w.size)), tx, b.y + 37.0, x - tx - 8.0, 13.0, false, t.soft);
        }
        // Names and places of the worlds are asked for while the backups are drawn.
        self.bedrock.read = Some(read);
        self.timeline(u, v, y, i, &saved);
        u.clip_to(None);
        self.manage.worlds.get_or_insert((none, saved));
    }
    fn back_up_bedrock(&mut self, key: &str, w: &BedrockWorld, i: &Instance) {
        let p = preview(i);
        let (from, name, icon, of) = (w.dir.clone(), w.name.clone(), w.icon.clone(), i.clone());
        let dir = backups(&self.store.root, p).join(&w.id);
        let said = name.clone();
        let root = self.store.root.clone();
        self.job(key, &tf!("Backing up {0}", name), move |tick| {
            // The game holds its worlds open, and half a world is no backup.
            Bedrock::open(p).free()?;
            let to = super::timeline::free_name(&dir, &super::timeline::stamp());
            back_up(&from, &to, tick)?;
            let _ = fs::write(dir.join("levelname.txt"), name);
            if let Some(i) = icon.and_then(|f| fs::read(f).ok()).and_then(|b| crate::net::picture(&b, 256)) {
                let _ = fs::write(to.with_extension("png"), tex::encode(&i));
            }
            overgrove_core::cloud::made(&root, &to);
            Ok(())
        }, move |a, ()| {
            if a.current().is_some_and(|c| c.id == of.id) {
                a.read_bedrock(&of);
            }
            a.say(tf!("{0} is backed up.", said));
        });
    }

    // ---- Options ----

    pub(super) fn bedrock_options(&mut self, u: &mut Ui, v: Rect, i: &Instance) {
        let t = u.theme;
        let (x, iw) = (v.x + 10.0, v.w - 30.0);
        let half = (iw - 10.0) / 2.0;
        let mut y = v.y + 4.0;
        u.text("Name", x, y, half, 13.0, false, t.soft);
        u.text("Group", x + half + 10.0, y, half, 13.0, false, t.soft);
        u.field("option name", r(x, y + 22.0, half, 44.0), &mut self.manage.name, "Name", None);
        u.field("option group", r(x + half + 10.0, y + 22.0, half, 44.0), &mut self.manage.group, "e.g. Survival, Modpacks", None);
        let (name, group) = (self.manage.name.text.trim().to_string(), self.manage.group.text.trim().to_string());
        if !name.is_empty() && name != i.name || group != i.group {
            self.record(|i| {
                if !name.is_empty() {
                    i.name = name;
                }
                i.group = group;
            });
        }
        y += 86.0;
        if self.bedrock.versions.is_none() && !std::mem::replace(&mut self.bedrock.asked, true) {
            self.ask_bedrock_versions();
        }
        u.text("Minecraft version", x, y, iw, 13.0, false, t.soft);
        let now = i.loader_version.clone().unwrap_or_default();
        if let Some(v) = self.bedrock_version(u, "option bedrock version", r(x, y + 22.0, half, 44.0), preview(i), &now) {
            if !self.in_use(&i.id) {
                let names = [&now, &v].map(|v| named(preview(i), v));
                // A name nobody chose follows the version.
                let ours = i.name == names[0];
                if ours {
                    self.manage.name.set(&names[1]);
                }
                self.record(|i| {
                    i.loader_version = Some(v).filter(|v| !v.is_empty());
                    if ours {
                        i.name = names[1].clone();
                    }
                });
            }
        }
        y += 82.0;
        let words = if now.is_empty() {
            "Microsoft Store keeps this one up to date. Worlds and packs belong to the game itself, so every Bedrock instance sees the same ones."
        } else {
            "Play puts this version in when another one is there, after backing up your worlds. Older versions can't open worlds from newer ones. Switch off app updates in Microsoft Store, or it puts the newest one back."
        };
        y += u.block(words, x, y, iw, 14.0, false, t.soft) + 16.0;
        let mut bx = x;
        for (key, label, icon) in [("option desk", "Desktop shortcut", "play"), ("option store", "Microsoft Store page", "import"), ("option delete", "Delete", "trash")] {
            let bw = u.button_width(label, true, false);
            if bx + bw > x + iw {
                bx = x;
                y += 50.0;
            }
            if u.button(key, r(bx, y, bw, 42.0), Kind::Quiet, Some(icon), label, "", true) {
                match key {
                    "option desk" => {
                        let r = desktop::on_desktop(&i.name, &desktop::Ask { id: i.id.clone(), join: None });
                        self.say(r.map_or_else(|e| e, |()| tf!("{0} is on your desktop. It goes straight into the game.", i.name)));
                    }
                    "option store" => open_store(preview(i)),
                    _ if self.in_use(&i.id) => {}
                    _ => self.open(Sheet::Remove(i.id.clone())),
                }
            }
            bx += bw + 8.0;
        }
    }

    /// Browse with a Bedrock instance chosen: Modrinth has nothing for it.
    pub(super) fn bedrock_browse(&mut self, u: &mut Ui, v: Rect) {
        let t = u.theme;
        let h = u.block("Modrinth has no add-ons for Bedrock. CurseForge does: download one there and Overgrove puts it in.", v.x + 12.0, v.y + 14.0, v.w - 24.0, 15.0, false, t.soft);
        let bw = u.button_width("Find add-ons", true, false);
        if u.button("bedrock find", r(v.x + 10.0, v.y + 30.0 + h, bw, 42.0), Kind::Primary, Some("search"), "Find add-ons", "Opens CurseForge in your browser", true) {
            self.find_add_ons();
        }
    }
    /// From the search box: the add-ons of the Bedrock instance, or making one.
    pub(super) fn bedrock_go(&mut self) {
        match self.bedrock_now().or_else(|| self.store.instances.iter().find(|i| i.loader == Loader::Bedrock).cloned()) {
            Some(i) => {
                self.select(&i.id);
                self.go(Page::Instances);
                self.tab(Tab::Content);
            }
            None => {
                self.open(Sheet::New);
                self.loader = Loader::Bedrock;
            }
        }
    }
    /// Test steps: "bedrock new|preview|create|add <file>|await <folder>|back|switch|yes".
    pub(super) fn bedrock_step(&mut self, step: &str) {
        let (a, b) = step.split_once(' ').unwrap_or((step, ""));
        match a {
            "new" => {
                self.open(Sheet::New);
                self.loader = Loader::Bedrock;
            }
            "preview" => self.bedrock.preview = b != "off",
            "version" => self.bedrock.wanted = b.into(),
            "create" => self.create_bedrock(),
            "add" => self.bedrock_add(b.into()),
            "await" => self.await_add_on(b.into()),
            "yes" => if let Some(Sheet::AddOn(f)) = self.sheet.take() { self.bedrock_add(f) },
            "back" | "switch" => {
                let (Some(i), Some(Ok((worlds, packs)))) = (self.bedrock_now(), &self.bedrock.read) else { return };
                let Some(w) = worlds.first().cloned() else { return };
                if a == "back" {
                    self.back_up_bedrock(&format!("bedrock back up {}", w.id), &w, &i);
                } else if let Some(p) = packs.iter().find(|p| p.name == b).cloned() {
                    let on = w.packs.contains(&p.uuid);
                    self.change_bedrock(&i, move |g| g.set_pack(&w.dir, &p, !on));
                }
            }
            _ => {}
        }
    }
}

fn named(preview: bool, version: &str) -> String {
    format!("{} {version}", if preview { "Bedrock Preview" } else { "Bedrock" }).trim_end().into()
}
/// Which entries of the search box make sense for Bedrock: its two tabs, its name and its group.
pub(super) fn has_tab(t: Tab) -> bool {
    matches!(t, Tab::Content | Tab::Worlds)
}

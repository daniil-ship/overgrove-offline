//! The public server list and the island gallery (`src/lists.rs` reads them). Nothing here runs unless its page is open.
use super::*;
use crate::lang::tf;
use crate::lists::{self, Island, MOST_ISLAND, MOST_LIST, MOST_PREVIEW};
use crate::world::IslandFile;

/// Pictures of the gallery are named with this, so closing the page can free them.
const PICTURE: &str = "gallery ";

#[derive(Default)]
pub(super) struct Open {
    servers: Vec<lists::Server>,
    islands: Vec<Island>,
    loading: bool,
    failed: bool,
    search: Field,
    tag: String,
    pings: HashMap<String, Ping>,
    asking: usize,
    /// None while on its way, or when it could not be had.
    pictures: HashMap<String, Option<tex::Image>>,
}

impl Open {
    fn take(&mut self, data: &[u8], islands: bool) -> bool {
        if islands {
            lists::islands(data).map(|l| self.islands = l).is_some()
        } else {
            lists::servers(data).map(|l| self.servers = l).is_some()
        }
    }
}

fn issue(template: &str) -> String {
    format!("https://github.com/{}/issues/new?template={template}", crate::config::REPOSITORY)
}

impl App {
    /// Runs `f` on the page if it is still open when the work is done.
    fn for_the_page<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static, f: impl FnOnce(&mut App, T) + Send + 'static) {
        self.background(move || {
            let got = work();
            News::Do(Box::new(move |a| f(a, got)))
        });
    }

    pub(super) fn open_list(&mut self, islands: bool) {
        let file = if islands { "islands.json" } else { "servers.json" };
        let kept = lists::kept(&self.store.root, file);
        let mut o = Open { loading: true, ..Default::default() };
        if let Some(d) = lists::read(&kept, MOST_LIST) {
            o.take(&d, islands);
        }
        self.listing = Some(Box::new(o));
        let got = move || lists::url(file).and_then(|url| crate::net::bytes(&url, MOST_LIST).ok());
        self.for_the_page(got, move |a, data| {
            let Some(o) = &mut a.listing else { return };
            o.loading = false;
            match data {
                Some(d) if o.take(&d, islands) => lists::keep(&kept, &d),
                _ => o.failed = true,
            }
        });
    }

    /// The top of both pages when there is nothing to show, and the way to propose something.
    fn nothing_listed(&self, u: &mut Ui, o: &Open, x: f32, y: f32, w: f32, islands: bool) {
        let t = u.theme;
        let (title, more) = if islands {
            ("No islands are shared yet", "Build an island, choose Share my island, and send it in on GitHub. It appears here once the owner adds it.")
        } else {
            ("No servers are listed yet", "Run a server? Propose it on GitHub. It appears here once the owner adds it.")
        };
        let title = if o.loading { "Getting the list..." } else { title };
        u.text(title, x, y + 30.0, w, 18.0, true, t.ink);
        let h = u.block(more, x, y + 62.0, w, 14.0, false, t.soft);
        if o.failed {
            u.block("The list couldn't be downloaded just now.", x, y + 72.0 + h, w, 13.0, false, t.bad);
        }
    }

    pub(super) fn servers_sheet(&mut self, u: &mut Ui, x: f32, y: f32, iw: f32, bottom: f32) {
        // Closed, and only fading out: nothing is asked any more.
        if self.sheet.is_none() {
            return;
        }
        let Some(mut o) = self.listing.take() else { return };
        let t = u.theme;
        let foot = bottom - 44.0;
        let propose = u.button_width("Propose a server", false, false);
        if u.button("propose server", r(x, foot, propose, 42.0), Kind::Quiet, None, "Propose a server", "", !crate::config::REPOSITORY.is_empty()) {
            win::browse(&issue("server.yml"));
        }
        if o.servers.is_empty() {
            self.nothing_listed(u, &o, x, y, iw, false);
            self.listing = Some(o);
            return;
        }
        if o.failed {
            u.text("Showing the list from last time.", x + propose + 12.0, foot + 13.0, iw - propose - 12.0, 13.0, false, t.soft);
        }
        u.field("public search", r(x, y, iw, 40.0), &mut o.search, "Search servers", Some("search"));
        let mut tags: Vec<&str> = o.servers.iter().flat_map(|s| s.tags.iter().map(String::as_str)).collect();
        tags.sort_unstable();
        tags.dedup();
        // One row of tags; the search finds the rest.
        let (mut tx, ty) = (x, y + 48.0);
        let mut chosen_tag = None;
        for tag in std::iter::once("").chain(tags) {
            let words = if tag.is_empty() { crate::lang::t("All").to_string() } else { tag.to_string() };
            let bw = u.measure(&words, 13.0, true) + 22.0;
            if tx + bw > x + iw {
                break;
            }
            let b = r(tx, ty, bw, 30.0);
            let k = id(&format!("public tag {tag}"));
            let (hover, _, chosen) = u.hit(k, b);
            let on = o.tag == tag;
            u.named(k, &words);
            u.state(k, on);
            if on || hover {
                u.fill(b, 11.0, if on { t.ink } else { t.sunk });
            }
            u.text_as(&words, tx + 11.0, ty + 6.0, bw - 18.0, 13.0, true, if on { t.panel } else { t.soft });
            u.focus_ring(k, b, 11.0);
            if chosen {
                chosen_tag = Some(tag.to_string());
            }
            tx += bw + 4.0;
        }
        if let Some(tag) = chosen_tag {
            o.tag = tag;
            u.scroll_to("public servers", 0.0);
        }
        let q = o.search.text.trim().to_lowercase();
        let found: Vec<lists::Server> = o
            .servers
            .iter()
            .filter(|s| o.tag.is_empty() || s.tags.contains(&o.tag))
            .filter(|s| q.is_empty() || [&s.name, &s.address, &s.description, &s.language, &s.versions].into_iter().chain(&s.tags).any(|w| w.to_lowercase().contains(&q)))
            .cloned()
            .collect();
        const ROW: f32 = 82.0;
        let view = r(x - 4.0, y + 88.0, iw + 8.0, foot - y - 96.0);
        let off = u.scroll("public servers", view, found.len() as f32 * ROW);
        u.clip_to(Some(view));
        if found.is_empty() {
            u.text("No server matches that.", x, view.y + 12.0, iw, 14.0, false, t.soft);
        }
        for (n, s) in found.iter().enumerate() {
            let ry = view.y + n as f32 * ROW - off;
            if ry + ROW < view.y || ry > view.y + view.h {
                continue;
            }
            // Only rows on screen are asked, four at a time.
            if !o.pings.contains_key(&s.address) && o.asking < 4 {
                o.asking += 1;
                o.pings.insert(s.address.clone(), Ping::Checking);
                let (ask, answer) = (s.address.clone(), s.address.clone());
                self.for_the_page(move || ping(&ask), move |a, p| {
                    if let Some(o) = &mut a.listing {
                        o.asking = o.asking.saturating_sub(1);
                        o.pings.insert(answer, p);
                    }
                });
            }
            let (state, colour) = match o.pings.get(&s.address) {
                Some(Ping::Online { players, latency_ms, .. }) => (tf!("{0} playing · {1}ms", thousands(*players), latency_ms), t.soft),
                Some(Ping::Offline) => (crate::lang::t("Not answering").to_string(), t.bad),
                _ => (crate::lang::t("Checking").to_string(), t.soft),
            };
            let tw = iw - 206.0 - if s.website.is_some() { 44.0 } else { 0.0 };
            let sw = u.measure(&state, 12.0, false).min(tw * 0.55);
            let nw = u.measure(&s.name, 15.0, true).min(tw - sw - 10.0);
            u.text_as(&s.name, x, ry + 8.0, nw + 2.0, 15.0, true, t.ink);
            u.text_as(&state, x + nw + 10.0, ry + 10.0, tw - nw - 10.0, 12.0, false, colour);
            u.text_as(&s.description, x, ry + 31.0, tw, 13.0, false, t.ink);
            let about = [s.versions.as_str(), s.language.as_str()].into_iter().chain(s.tags.iter().map(String::as_str)).collect::<Vec<_>>().join(" · ");
            u.text_as(&about, x, ry + 52.0, tw, 12.0, false, t.soft);

            let mut bx = x + iw - 72.0;
            let key = format!("public play {n}");
            let can = self.textures && self.current().is_some();
            if u.button(&key, r(bx, ry + 18.0, 64.0, 40.0), Kind::Quiet, None, "Play", "", can) {
                let chosen = self.store.settings.selected.clone();
                self.sheet = None;
                self.start(&chosen, Some(s.address.clone()));
            }
            u.named(id(&key), &tf!("Join {0}", s.name));
            bx -= 44.0;
            let saved = self.store.settings.servers.iter().any(|m| m.address == s.address);
            let (icon, tip) = if saved { ("check", "Already in my servers") } else { ("plus", "Add to my servers") };
            if u.button(&format!("public add {n}"), r(bx, ry + 18.0, 40.0, 40.0), Kind::Ghost, Some(icon), "", tip, !saved) {
                let mine = Server { name: s.name.clone(), address: s.address.clone(), instance: self.store.settings.selected.clone() };
                self.store.settings.servers.push(mine);
                self.pinged = None;
                self.save();
            }
            bx -= 44.0;
            if u.button(&format!("public copy {n}"), r(bx, ry + 18.0, 40.0, 40.0), Kind::Ghost, Some("copy"), "", "Copy address", true) {
                if win::copy(&s.address) {
                    self.say("Address copied.");
                }
            }
            if let Some(site) = &s.website {
                bx -= 44.0;
                if u.button(&format!("public site {n}"), r(bx, ry + 18.0, 40.0, 40.0), Kind::Ghost, Some("news"), "", "Website", true) {
                    win::browse(site);
                }
            }
        }
        u.clip_to(None);
        self.listing = Some(o);
    }

    pub(super) fn islands_sheet(&mut self, u: &mut Ui, x: f32, y: f32, iw: f32, bottom: f32) {
        if self.sheet.is_none() {
            u.forget_photos(PICTURE);
            return;
        }
        let Some(mut o) = self.listing.take() else { return };
        let t = u.theme;
        if o.islands.is_empty() {
            self.nothing_listed(u, &o, x, y, iw, true);
            self.listing = Some(o);
            return;
        }
        let cw = (iw - 24.0) / 3.0;
        let ph = cw * 0.625;
        let card = ph + 104.0;
        let view = r(x - 4.0, y, iw + 8.0, bottom - y);
        let off = u.scroll("island gallery", view, o.islands.len().div_ceil(3) as f32 * card);
        u.clip_to(Some(view));
        for (n, i) in o.islands.clone().iter().enumerate() {
            let b = r(x + (n % 3) as f32 * (cw + 12.0), view.y + (n / 3) as f32 * card - off, cw, ph);
            if b.y + card < view.y || b.y > view.y + view.h {
                continue;
            }
            u.fill(b, 12.0, t.sunk);
            let key = format!("{PICTURE}{}", i.preview);
            if let Some(Some(image)) = o.pictures.get(&i.preview) {
                u.add_photo(&key, image);
                o.pictures.remove(&i.preview);
            }
            if u.has_photo(&key) {
                u.photo(&key, b, 12.0, false);
            } else if !o.pictures.contains_key(&i.preview) {
                o.pictures.insert(i.preview.clone(), None);
                let name = i.preview.clone();
                let kept = lists::kept(&self.store.root, "previews").join(&name);
                let url = lists::url(&format!("islands/{name}"));
                let get = move || {
                    let data = lists::read(&kept, MOST_PREVIEW).or_else(|| {
                        let d = crate::net::bytes(&url?, MOST_PREVIEW).ok()?;
                        lists::keep(&kept, &d);
                        Some(d)
                    })?;
                    crate::net::picture(&data, 320)
                };
                self.for_the_page(get, move |a, image| {
                    if let Some(o) = &mut a.listing {
                        o.pictures.insert(name, image);
                    }
                });
            }
            u.text_as(&i.name, b.x, b.y + ph + 7.0, cw, 14.0, true, t.ink);
            u.text_as(&tf!("by {0}", i.maker), b.x, b.y + ph + 28.0, cw, 12.0, false, t.soft);
            let k = format!("use island {n}");
            if u.button(&k, r(b.x, b.y + ph + 50.0, cw, 36.0), Kind::Quiet, None, "Use this island", "", true) {
                self.get_island(i.clone());
            }
            u.named(id(&k), &tf!("Use {0}", i.name));
        }
        u.clip_to(None);
        self.listing = Some(o);
    }

    /// For test scripts: the island downloaded before, without asking the network.
    pub(super) fn use_listed(&mut self, n: usize) {
        let Some(of) = self.listing.as_ref().and_then(|o| o.islands.get(n)).cloned() else { return };
        let got = lists::read(&lists::kept(&self.store.root, "islands").join(&of.file), MOST_ISLAND).map(|d| lists::island(&d, &of));
        match got {
            Some(Ok(f)) => self.new_island(f, &of.name),
            Some(Err(e)) => self.say(e),
            None => self.get_island(of),
        }
    }

    fn get_island(&mut self, of: Island) {
        let url = lists::url(&format!("islands/{}", of.file));
        self.say("Getting the island...");
        let work = move || {
            let data = crate::net::bytes(&url.ok_or("Island downloads are off in this build.")?, MOST_ISLAND).map_err(|_| "The island couldn't be downloaded.".to_string())?;
            lists::island(&data, &of).map(|f| (f, of.name))
        };
        // The page may be gone by then: the island was asked for, so it still arrives.
        self.for_the_page(work, |a, got: Result<(IslandFile, String), String>| match got {
            Ok((file, name)) => a.new_island(file, &name),
            Err(e) => a.say(e),
        });
    }

    /// Never over an island the player built: one that has its own gets a new instance beside it.
    pub(super) fn new_island(&mut self, mut file: IslandFile, name: &str) {
        let Some(mut i) = self.current().cloned() else {
            self.say("Create an instance first.");
            return;
        };
        let path = island::island_path(&self.store.root, &i.id);
        let own = path.exists() && island::load_island(&self.store.root, &i.id).is_none_or(|f| !f.edits.is_empty() || f.replace || f.spawn.is_some());
        if own {
            if i.loader == Loader::Bedrock {
                self.say("Choose a Java instance first, so your own island stays as it is.");
                return;
            }
            let loader_version = i.loader_version.take();
            i = match self.store.create(name, &i.version, i.loader) {
                Ok(mut new) => {
                    (new.loader_version, new.biome) = (loader_version, i.biome);
                    new
                }
                Err(e) => return self.say(e),
            };
        }
        if !file.biome.is_empty() {
            i.biome = file.biome.clone();
        } else {
            file.biome = i.biome.clone();
        }
        if let Err(e) = self.store.save_instance(&i).and_then(|()| island::save_island(&self.store.root, &i.id, &file)) {
            return self.say(e);
        }
        if let Some(old) = self.store.instances.iter_mut().find(|o| o.id == i.id) {
            *old = i.clone();
        }
        self.custom_islands.remove(&i.id);
        self.island_seen.0.clear();
        self.select(&i.id);
        self.go(Page::Home);
        self.say(if own { tf!("{0} is on a new instance. Your own island is unchanged.", name) } else { tf!("{0} is your island now.", name) });
    }

    /// Writes the island and its picture to a folder and opens the form. Nothing is sent from here.
    pub(super) fn share_island(&mut self, file: &IslandFile) {
        if file.edits.is_empty() && !file.replace {
            return self.say("Change something on your island first.");
        }
        let dir = self.store.root.join("shared islands").join(now().to_string());
        let written = serde_json::to_vec(file)
            .map_err(std::io::Error::other)
            .and_then(|data| {
                if data.len() as u64 > MOST_ISLAND {
                    return Err(std::io::Error::other("too large to share"));
                }
                std::fs::create_dir_all(&dir)?;
                std::fs::write(dir.join("island.json"), data)?;
                std::fs::write(dir.join("preview.png"), tex::encode(&lists::preview(file, &self.tex_dir)))
            });
        match written {
            Ok(()) => {
                // A test script leaves the desktop alone.
                if std::env::var_os("OVERGROVE_SCRIPT").is_none() {
                    win::open(&dir);
                    if !crate::config::REPOSITORY.is_empty() {
                        win::browse(&issue("island.yml"));
                    }
                }
                self.say(tf!("Saved to {0}. Attach both files to the form.", dir.display()));
            }
            Err(e) => self.say(tf!("Could not save island: {0}", e)),
        }
    }
}

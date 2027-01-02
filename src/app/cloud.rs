//! World backups copied to a folder of the player's own: the settings, and those found there.
use crate::lang::tf;
use super::manage::Backup;
use super::*;
use overgrove_core::cloud::{self, Problem};

fn why(p: Problem) -> String {
    match p {
        Problem::Missing => "Your cloud folder is missing, so the backup was not copied there. The one on this PC is fine.".into(),
        Problem::Failed(e) => tf!("The backup was not copied to your cloud folder: {0}. Is it full? The one on this PC is fine.", e),
    }
}

/// The backups in the chosen folder that fit this kind of instance. Reads the disk: not for the window's thread.
pub(super) fn found(folder: &str, bedrock: bool) -> Vec<Backup> {
    if folder.is_empty() {
        return vec![];
    }
    let mut out: Vec<Backup> = cloud::list(Path::new(folder)).into_iter().filter(|f| f.0.starts_with("minecraft bedrock") == bedrock).filter_map(|(owner, world, file)| {
        let m = file.metadata().ok()?;
        Some(Backup { pictured: file.with_extension("png").is_file(), made: m.modified().ok()?, size: m.len(), file, world, from: Some(owner) })
    }).collect();
    out.sort_by_key(|b| std::cmp::Reverse(b.made));
    out
}

impl App {
    /// A copy made on the side did not arrive.
    pub(super) fn watch_cloud(&mut self) {
        if let Some(p) = cloud::take_problem() {
            let words = why(p);
            self.cloud_problem = Some(words.clone());
            self.say(words);
        }
    }

    fn set_cloud_folder(&mut self, to: String) {
        self.store.settings.cloud_folder = to;
        self.cloud_problem = None;
        self.save();
    }

    /// The part of Settings about it. Returns where the next part starts.
    pub(super) fn cloud_settings(&mut self, u: &mut Ui, x: f32, mut y: f32, iw: f32) -> f32 {
        let t = u.theme;
        // Looked for once, not in every frame.
        if self.cloud_places.is_none() {
            self.cloud_places = Some(vec![]);
            self.later(cloud::suggestions, |a, p| a.cloud_places = Some(p));
        }
        u.text("Copy world backups to a cloud folder", x, y + 10.0, iw, 15.0, true, t.ink);
        y += 34.0;
        let folder = self.store.settings.cloud_folder.clone();
        let about = if folder.is_empty() { "Choose a folder that your cloud program keeps in step. Each new backup is copied there.".into() } else { tf!("Copies go to {0}", Path::new(&folder).join(cloud::OWN).display()) };
        y += u.block(&about, x, y, iw, 13.0, false, t.soft) + 10.0;
        let mut bx = x;
        let mut wrap = |bw: f32, y: &mut f32| {
            if bx + bw > x + iw {
                bx = x;
                *y += 46.0;
            }
            bx += bw + 8.0;
            r(bx - bw - 8.0, *y, bw, 40.0)
        };
        let label = if folder.is_empty() { "Choose folder" } else { "Change folder" };
        let b = wrap(u.button_width(label, true, false), &mut y);
        if u.button("cloud choose", b, Kind::Quiet, Some("folder"), label, "", true) {
            if let Some(p) = win::pick_folder(self.hwnd, "Choose a folder for copies of your backups") {
                self.set_cloud_folder(p.to_string_lossy().into_owned());
            }
        }
        if folder.is_empty() {
            for (name, path) in self.cloud_places.clone().unwrap_or_default() {
                let label = tf!("Use {0}", name);
                let b = wrap(u.button_width(&label, false, false), &mut y);
                if u.button(&format!("cloud {name}"), b, Kind::Quiet, None, &label, "", true) {
                    self.set_cloud_folder(path.to_string_lossy().into_owned());
                }
            }
        } else {
            let b = wrap(u.button_width("Copy now", false, false), &mut y);
            if u.button("cloud now", b, Kind::Quiet, None, "Copy now", "The newest backup of every world", !self.busy("cloud now")) {
                let (root, keep, to) = (self.store.root.clone(), self.store.settings.cloud_keep, folder.clone());
                self.job("cloud now", "Copying backups to your cloud folder", move |_| Ok(cloud::copy_newest(&root, Path::new(&to), keep)), |a, done| match done {
                    Ok(n) => {
                        a.cloud_problem = None;
                        a.say(if n == 0 { "Your cloud folder already has the newest backups.".into() } else { tf!("Backups copied to your cloud folder: {0}", n) });
                    }
                    Err(p) => {
                        let words = why(p);
                        a.cloud_problem = Some(words.clone());
                        a.say(words);
                    }
                });
            }
            let b = wrap(u.button_width("Turn off", false, false), &mut y);
            if u.button("cloud off", b, Kind::Ghost, None, "Turn off", "Copies already there stay", true) {
                self.set_cloud_folder(String::new());
            }
        }
        y += 48.0;
        if !folder.is_empty() {
            u.text("Copies kept of each world", x, y + 11.0, iw, 13.0, false, t.soft);
            let mut bx = x + iw - 4.0 * 48.0;
            for (n, label) in [(3, "3"), (5, "5"), (10, "10"), (20, "20")] {
                if self.choice(u, label, r(bx, y, 44.0, 38.0), self.store.settings.cloud_keep == n) {
                    self.store.settings.cloud_keep = n;
                    self.save();
                }
                bx += 48.0;
            }
            y += 46.0;
        }
        if let Some(words) = &self.cloud_problem {
            y += u.block(words, x, y, iw, 13.0, false, t.ink) + 10.0;
        }
        y
    }
}

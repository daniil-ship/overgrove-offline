//! The world doctor on screen: a check that changes nothing, then a repair if there is something to repair.
use super::*;
use crate::doctor::{check, repair, Spot};
use crate::lang::tf;
use std::collections::BTreeSet;

/// The world that was checked, and what is wrong with it.
#[derive(Clone)]
pub struct Patient {
    instance: String,
    world: String,
    bad: Vec<Spot>,
    backups: usize,
    /// The repair is done and these could not be helped.
    after: bool,
}

/// The same place counts once, however many of its files are damaged.
fn places(bad: &[Spot]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    bad.iter().map(Spot::place).filter(|p| seen.insert(p.clone())).collect()
}

impl App {
    pub(super) fn check_world(&mut self, i: &Instance, world: &str) {
        if self.in_use(&i.id) {
            return;
        }
        let (_, saves, keep) = self.world_places(i, world);
        let (id, name) = (i.id.clone(), world.to_string());
        let (at, title) = (saves.join(world), tf!("Checking {0}", world));
        self.job(&format!("doctor {world}"), &title, move |tick| {
            let zips = manage::backups_of(&keep);
            check(&at, &zips, tick).map(|f| (f, zips.len()))
        }, move |a, (f, backups)| {
            if f.bad.is_empty() {
                return a.say(tf!("{0} is healthy. {1} places were checked.", name, f.checked));
            }
            a.manage.patient = Some(Patient { instance: id, world: name, bad: f.bad, backups, after: false });
            a.open(Sheet::Doctor);
        });
    }

    pub(super) fn doctor_sheet(&mut self, u: &mut Ui, x: f32, y: f32, iw: f32, foot: f32) {
        let t = u.theme;
        let Some(p) = self.manage.patient.clone() else {
            self.sheet = None;
            return;
        };
        let list = places(&p.bad);
        let words = if p.after {
            tf!("No backup of {0} has these places. Minecraft makes them new when you go there, and what was built there is gone. If you have a copy of this world somewhere else, keep it.", p.world)
        } else if p.backups == 0 {
            tf!("Parts of {0} are damaged, and there is no backup to take them from. Minecraft makes them new when you go there, and what was built there is gone.", p.world)
        } else {
            tf!("Parts of {0} are damaged. Overgrove can take only these from your backups, the newest first. They will look as they did then. The rest stays as it is, and the whole world is backed up before.", p.world)
        };
        let mut at = y + u.block(&words, x, y, iw, 15.0, false, t.ink) + 14.0;
        let room = (((foot - 12.0 - at) / 24.0) as usize).max(1);
        let shown = if list.len() > room { room - 1 } else { list.len() };
        for l in &list[..shown] {
            u.fill(r(x + 2.0, at + 7.0, 6.0, 6.0), 3.0, t.soft);
            u.text(l, x + 18.0, at, iw - 18.0, 14.0, false, t.soft);
            at += 24.0;
        }
        if shown < list.len() {
            u.text(&tf!("and {0} more", list.len() - shown), x + 18.0, at, iw - 18.0, 14.0, false, t.soft);
        }
        if p.after || p.backups == 0 {
            if u.button("doctor ok", r(x, foot, iw, 48.0), Kind::Primary, None, "OK", "", true) {
                self.sheet = None;
            }
            return;
        }
        let half = (iw - 8.0) / 2.0;
        if u.button("doctor no", r(x, foot, half, 48.0), Kind::Quiet, None, "Not now", "", true) {
            self.sheet = None;
        }
        if u.button("doctor yes", r(x + half + 8.0, foot, half, 48.0), Kind::Primary, None, "Repair", "", true) {
            self.sheet = None;
            self.repair_world(p);
        }
    }

    fn repair_world(&mut self, p: Patient) {
        let Some(i) = self.store.instances.iter().find(|i| i.id == p.instance).cloned() else { return };
        if self.in_use(&i.id) {
            return;
        }
        let (_, saves, keep) = self.world_places(&i, &p.world);
        let (at, bad) = (saves.join(&p.world), p.bad.clone());
        let work = self.store.root.join("cache").join("doctor");
        self.job(&format!("doctor {}", p.world), &tf!("Repairing {0}", p.world), move |tick| {
            // Listed first: the backup made now holds the damage too.
            let zips = manage::backups_of(&keep);
            manage::back_up(&at, &timeline::free_name(&keep, &format!("{} before repair", timeline::stamp())), tick)?;
            let left = repair(&at, &bad, &zips, &work, tick);
            let _ = std::fs::remove_dir_all(&work);
            left
        }, move |a, left| {
            a.read_worlds();
            let (all, still) = (places(&p.bad).len(), places(&left).len());
            a.say(tf!("{0} of {1} damaged places in {2} are repaired.", all - still, all, p.world));
            if still > 0 {
                a.manage.patient = Some(Patient { bad: left, after: true, ..p });
                a.open(Sheet::Doctor);
            }
        });
    }
}

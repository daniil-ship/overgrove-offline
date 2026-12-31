//! Keeps the current instance's trophies, read in the background when it is chosen and after its game ends.
use super::*;

#[derive(Default)]
pub struct Case {
    /// The instance, and whether its game was on.
    of: (String, bool),
    earned: u16,
}
impl App {
    pub(super) fn forget_trophies(&mut self) {
        self.case.of = Default::default();
    }
    pub(super) fn keep_trophies(&mut self) {
        let shown = self.store.settings.trophies;
        let id = self.current().filter(|_| shown).map(|i| i.id.clone()).unwrap_or_default();
        let on = !id.is_empty() && self.running(&id);
        if self.case.of.0 != id || self.case.of.1 != on {
            let other = self.case.of.0 != id;
            if other {
                self.case.earned = 0;
            }
            self.case.of = (id.clone(), on);
            if !id.is_empty() && (other || !on) {
                let saves = self.store.game_dir(&id).join("saves");
                self.later(move || crate::trophies::read(&saves), move |a, earned| {
                    if a.case.of.0 == id {
                        a.case.earned = earned;
                    }
                });
            }
        }
        self.scene.trophies = self.case.earned;
    }
    /// Says what a trophy is for when the pointer or the keyboard is on it.
    pub(super) fn trophy_tips(&mut self, u: &mut Ui, g: &Gfx) {
        if self.scene.trophies == 0 {
            return;
        }
        for &(n, p) in g.trophy_spots(&self.scene.biome) {
            let Some([x, y]) = self.scene.project([p[0] as f32 + 0.5, p[1] as f32 + 0.35, p[2] as f32 + 0.5], u.size) else { continue };
            let (a, words) = (r(x - 15.0, y - 15.0, 30.0, 30.0), crate::trophies::ALL[n].words);
            let k = id(words);
            let (hover, ..) = u.hit(k, a);
            u.named(k, words);
            u.focus_ring(k, a, 8.0);
            if hover {
                u.tip(a, words);
            }
        }
    }
}

//! One progress bar for everything that takes a while: percent, MB, speed and time left where known, steps where not.
use crate::lang::tf;
use super::*;
use std::time::Instant;

/// How often the numbers change, so they can be read.
const PACE: f64 = 0.5;

/// ", 3.4 of 40.0 MB" at the end of a status line, as the engine writes it.
fn split(text: &str) -> (&str, Option<(f64, f64)>) {
    let found = || {
        let (words, amount) = text.strip_suffix(" MB")?.rsplit_once(", ")?;
        let (done, total) = amount.split_once(" of ")?;
        Some((words, (done.parse().ok()?, total.parse().ok()?)))
    };
    found().map_or((text, None), |(w, a)| (w, Some(a)))
}
/// The status line without its numbers: the bar shows them.
pub(super) fn words(text: &str) -> &str {
    split(text).0
}

#[derive(Default)]
pub(super) struct Meter {
    /// Never goes back.
    pub frac: f32,
    /// When and how much, at the last reading.
    last: Option<(Instant, f64)>,
    /// MB a second, smoothed.
    speed: f64,
    readings: u32,
    total: f64,
    /// Left and right under the bar.
    pub left: String,
    pub right: String,
}

impl Meter {
    pub(super) fn feed(&mut self, frac: f32, text: &str, now: Instant) {
        self.frac = self.frac.max(frac.clamp(0.0, 1.0));
        let amount = split(text).1;
        let due = self.last.is_none_or(|(at, _)| now.duration_since(at).as_secs_f64() >= PACE);
        let fresh = amount.is_some_and(|a| a.1 != self.total);
        if !due && !fresh {
            return;
        }
        self.left = format!("{}%", (self.frac * 100.0) as u32);
        let Some((done, total)) = amount else {
            (self.last, self.right, self.total) = (Some((now, 0.0)), String::new(), 0.0);
            return;
        };
        let done = done.min(total);
        match self.last {
            // A new file, or a retry that starts over: measure afresh and keep the speed.
            Some((at, before)) if !fresh && done >= before => {
                let new = (done - before) / now.duration_since(at).as_secs_f64().max(0.001);
                self.speed = if self.readings == 0 { new } else { self.speed * 0.75 + new * 0.25 };
                self.readings += 1;
            }
            _ => {}
        }
        (self.last, self.total) = (Some((now, done)), total);
        let whole = |v: f64| if total < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") };
        self.left = tf!("{0} · {1} of {2} MB", self.left, whole(done), whole(total));
        self.right = String::new();
        if self.readings >= 3 && self.speed > 0.01 {
            self.right = if self.speed < 1.0 { format!("{:.0} KB/s", self.speed * 1024.0) } else { format!("{:.1} MB/s", self.speed) };
            if done < total {
                self.right = format!("{} · {}", self.right, time_left((total - done) / self.speed));
            }
        }
    }
}

/// Rounded, so it doesn't count like a clock.
fn time_left(seconds: f64) -> String {
    match seconds as u64 {
        0..10 => "a few seconds left".into(),
        s @ 10..60 => tf!("about {0} s left", (s + 4) / 5 * 5),
        s @ 60..5400 => tf!("about {0} min left", (s + 30) / 60),
        s => tf!("about {0} h left", (s + 1800) / 3600),
    }
}

/// What the bar can say about where things stand.
pub(super) enum How {
    /// The share done is known.
    Share(f32),
    /// Step `.0` of `.1`, counted from 0, with no share to show.
    Step(usize, usize),
}

/// Everything the bars remember between pictures.
#[derive(Default)]
pub(super) struct Bars {
    meters: HashMap<u64, Meter>,
    /// Something failed and its message is still up: the taskbar stays red.
    pub failed: bool,
    taskbar: Option<(u32, u8)>,
}

/// How tall the bar is with its line of numbers.
pub(super) const HEIGHT: f32 = 28.0;

impl App {
    /// The bar at `x`, `y`, `w` wide. `task` tells one piece of work from the next; `name` is what a screen reader calls it.
    pub(super) fn progress_bar(&mut self, u: &mut Ui, task: &str, name: &str, how: How, text: &str, x: f32, y: f32, w: f32) {
        let t = u.theme;
        let key = id(task);
        let at = r(x, y, w, 6.0);
        let value = match how {
            How::Share(share) => {
                let m = self.bars.meters.entry(key).or_default();
                m.feed(share, text, Instant::now());
                let (frac, left, right) = (m.frac, m.left.clone(), m.right.clone());
                u.fill(at, 3.0, t.sunk);
                let p = u.ease(key ^ 0x70, frac).clamp(0.0, 1.0);
                if p > 0.005 {
                    u.fill(r(x, y, (w * p).max(6.0), 6.0), 3.0, t.leaf);
                }
                let value = if right.is_empty() { left.clone() } else { format!("{left}, {right}") };
                let lw = u.measure(&left, 12.5, false).min(w) + 2.0;
                u.text(&left, x, y + 12.0, lw, 12.5, false, t.soft);
                if !right.is_empty() {
                    let rw = u.measure(&right, 12.5, false) + 1.0;
                    if lw + rw + 8.0 <= w {
                        u.text(&right, x + w - rw, y + 12.0, rw + 1.0, 12.5, false, t.soft);
                    }
                }
                value
            }
            How::Step(now, of) => {
                let pulse = if self.scene.motion { 0.45 + 0.4 * (u.time * 3.0).sin().abs() } else { 0.65 };
                let sw = (w - 4.0 * (of - 1) as f32) / of as f32;
                for n in 0..of {
                    let s = r(x + n as f32 * (sw + 4.0), y, sw, 6.0);
                    u.fill(s, 3.0, t.sunk);
                    if n <= now {
                        let was = u.alpha;
                        u.alpha = was * if n == now { pulse } else { 1.0 };
                        u.fill(s, 3.0, t.leaf);
                        u.alpha = was;
                    }
                }
                u.moving |= self.scene.motion;
                if of > 1 {
                    let words = tf!("Step {0} of {1}", now + 1, of);
                    u.text(&words, x, y + 12.0, w, 12.5, false, t.soft);
                    words
                } else {
                    "Working".into()
                }
            }
        };
        if u.live && u.alpha > 0.5 {
            // Only the bar itself, so the words under it aren't taken for its name.
            u.nodes.push(Node { key, role: Role::Progress, name: name.into(), value, on: None, at });
        }
    }

    /// The share done of the instance's own work, if any is going on: launching it, or a job for it.
    fn instance_share(&self, instance: &str) -> Option<f32> {
        let launch = self.launch.as_ref().filter(|_| self.playing_id == instance);
        let behind = self.background_runs.iter().find(|r| r.id == instance).map(|r| &r.launch);
        if let Some(s) = launch.or(behind).map(|l| l.status()) {
            match s.phase {
                Phase::Preparing => return Some(0.0),
                Phase::Installing => return Some(s.progress / 0.9),
                Phase::Starting => return Some(1.0),
                _ => {}
            }
        }
        self.jobs.list.first().filter(|j| j.on.as_deref() == Some(instance)).map(|j| j.now().1)
    }
    /// A thin line at the foot of the instance's row in the list.
    pub(super) fn row_progress(&self, u: &mut Ui, instance: &str, row: Rect) {
        let Some(share) = self.instance_share(instance) else { return };
        let at = r(row.x + 14.0, row.y + row.h - 6.0, row.w - 28.0, 3.0);
        u.fill(at, 1.5, u.theme.sunk);
        u.fill(r(at.x, at.y, (at.w * share.clamp(0.0, 1.0)).max(10.0), 3.0), 1.5, u.theme.leaf);
    }

    /// The Windows taskbar button shows the same: filling, pulsing when unknown, red after a failure.
    pub(super) fn taskbar_progress(&mut self) {
        self.bars.failed &= self.note.is_some();
        let launch = self.launch.as_ref().map(|l| l.status()).filter(|s| matches!(s.phase, Phase::Preparing | Phase::Installing | Phase::Starting));
        let share = match &launch {
            Some(s) => Some((s.phase == Phase::Installing).then(|| s.progress / 0.9)),
            None if !self.jobs.list.is_empty() => Some(self.jobs.list.first().map(|j| j.now().1).filter(|p| *p > 0.0)),
            None if self.fetching => Some(Some(self.fetched).filter(|p| *p > 0.0)),
            None => None,
        };
        let state = match share {
            _ if self.bars.failed => (100, desktop::RED),
            Some(Some(p)) => ((p.clamp(0.0, 1.0) * 100.0) as u32, desktop::FILLING),
            Some(None) => (0, desktop::UNKNOWN),
            None => (0, desktop::CLEAR),
        };
        if share.is_none() {
            self.bars.meters.clear();
        }
        if self.bars.taskbar != Some(state) {
            // Nothing to clear on a window that never showed any.
            if self.bars.taskbar.is_some() || state.1 != desktop::CLEAR {
                desktop::progress(self.hwnd, state.0, state.1);
            }
            self.bars.taskbar = Some(state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_numbers_come_out_of_the_status_line() {
        assert_eq!(split("Downloading Java, 3.5 of 40.0 MB"), ("Downloading Java", Some((3.5, 40.0))));
        assert_eq!(words("Checking files"), "Checking files");
        assert_eq!(words("Setting up Forge, step 1 of 4"), "Setting up Forge, step 1 of 4");
    }
    #[test]
    fn the_bar_never_goes_back_and_speed_is_smooth() {
        let (mut m, start) = (Meter::default(), Instant::now());
        for n in 0..10u64 {
            m.feed(n as f32 / 20.0, &format!("Downloading, {}.0 of 100.0 MB", n * 2), start + Duration::from_secs(n));
        }
        assert_eq!(m.left, "45% · 18 of 100 MB");
        assert_eq!(m.right, "2.0 MB/s · about 45 s left");
        // A retry takes bytes back: the share stays and no negative speed shows.
        m.feed(0.1, "Downloading, 4.0 of 100.0 MB", start + Duration::from_secs(11));
        assert!(m.frac >= 0.45 && m.right.starts_with("2.0 MB/s"));
    }
}

//! How much was played, and on which days. Only ever kept on this PC.
use crate::{Instance, SessionRecord};
use std::collections::BTreeMap;

const DAY: u64 = 86_400;
/// Days are counted from 1970 on the player's own clock, which is `offset` seconds ahead of UTC.
pub fn day_of(unix: u64, offset: i64) -> u32 {
    (unix.saturating_add_signed(offset) / DAY) as u32
}
/// Month and day of a day counted from 1970.
pub fn month_day(day: u32) -> (u32, u32) {
    let (_, m, d) = date(day);
    (m, d)
}
/// Year, month and day.
fn date(day: u32) -> (u32, u32, u32) {
    // Years that start in March put the odd month last. From Howard Hinnant's date algorithms.
    let z = day + 719_468;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let m = (5 * doy + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    (z / 146_097 * 400 + yoe + (month <= 2) as u32, month, doy - (153 * m + 2) / 5 + 1)
}

impl Instance {
    /// Adds a finished game. Days from before Overgrove counted them come from the last few games.
    pub fn played(&mut self, s: SessionRecord, offset: i64) {
        if self.days.is_empty() {
            for old in std::mem::take(&mut self.sessions).iter().rev() {
                self.spread(old, offset);
                self.sessions.insert(0, old.clone());
            }
        }
        self.spread(&s, offset);
        self.total_seconds += s.seconds;
        self.sessions.insert(0, s);
        self.sessions.truncate(20);
    }
    /// A game past midnight belongs to both days.
    fn spread(&mut self, s: &SessionRecord, offset: i64) {
        let (mut at, end) = (s.started, s.started + s.seconds);
        while at < end {
            let day = day_of(at, offset);
            let local = at.saturating_add_signed(offset);
            let next = (at + 3600 - local % 3600).min(end);
            *self.days.entry(day).or_default() += (next - at) as u32;
            self.parts.entry(date(day).0).or_default()[(local % DAY / 21_600) as usize] += next - at;
            at = next;
        }
    }
}

#[derive(Default, Debug, PartialEq)]
pub struct Recap {
    pub seconds: u64,
    /// Id and seconds.
    pub favourite: Option<(String, u64)>,
    pub days: BTreeMap<u32, u32>,
    pub longest_streak: u32,
    /// Still going: played today or yesterday.
    pub streak: u32,
    pub best: Option<(u32, u32)>,
}
pub fn recap(instances: &[Instance], today: u32, offset: i64) -> Recap {
    let mut r = Recap::default();
    for i in instances {
        r.seconds += i.total_seconds;
        if i.total_seconds > r.favourite.as_ref().map_or(0, |f| f.1) {
            r.favourite = Some((i.id.clone(), i.total_seconds));
        }
        let mut i = i.clone();
        if i.days.is_empty() {
            std::mem::take(&mut i.sessions).iter().for_each(|s| i.spread(s, offset));
        }
        i.days.iter().for_each(|(d, s)| *r.days.entry(*d).or_default() += s);
    }
    // A game that closed at once is no day of playing.
    r.days.retain(|_, s| *s >= 60);
    let (mut run, mut last) = (0, 0);
    for (&d, &s) in &r.days {
        run = if d == last + 1 { run + 1 } else { 1 };
        last = d;
        r.longest_streak = r.longest_streak.max(run);
        if s > r.best.map_or(0, |b| b.1) {
            r.best = Some((d, s));
        }
    }
    r.streak = if last + 1 >= today { run } else { 0 };
    r
}

/// One year of playing, from what was written down. What is not known stays empty.
#[derive(Default, Debug)]
pub struct Year {
    pub sum: Recap,
    /// Id and seconds, the most played first, three at most.
    pub top: Vec<(String, u64)>,
    pub months: [u64; 12],
    /// Night, morning, afternoon or evening. None unless the times of all that year's playing are known.
    pub favourite_part: Option<usize>,
}
/// The years with any playing in them, the newest first.
pub fn years(instances: &[Instance], offset: i64) -> Vec<u32> {
    let mut y: Vec<u32> = recap(instances, 0, offset).days.keys().map(|d| date(*d).0).collect();
    y.dedup();
    y.reverse();
    y
}
pub fn year_recap(instances: &[Instance], year: u32, offset: i64) -> Year {
    let mut out = Year::default();
    let (mut parts, mut known) = ([0; 4], true);
    let mut of_year = vec![];
    for i in instances {
        let mut i = i.clone();
        // What the last games say about the time of day.
        let mut recent = Instance { days: Default::default(), parts: Default::default(), ..i.clone() };
        std::mem::take(&mut recent.sessions).iter().for_each(|s| recent.spread(s, offset));
        if i.days.is_empty() {
            (i.days, i.parts) = (recent.days.clone(), recent.parts.clone());
        }
        i.days.retain(|d, _| date(*d).0 == year);
        i.total_seconds = i.days.values().map(|s| *s as u64).sum();
        if i.total_seconds == 0 {
            continue;
        }
        match [&i.parts, &recent.parts].iter().filter_map(|p| p.get(&year)).find(|p| p.iter().sum::<u64>() >= i.total_seconds) {
            Some(p) => (0..4).for_each(|n| parts[n] += p[n]),
            None => known = false,
        }
        i.days.iter().for_each(|(d, s)| out.months[date(*d).1 as usize - 1] += *s as u64);
        out.top.push((i.id.clone(), i.total_seconds));
        of_year.push(i);
    }
    out.sum = recap(&of_year, u32::MAX - 1, offset);
    out.top.sort_by_key(|t| std::cmp::Reverse(t.1));
    out.top.truncate(3);
    out.favourite_part = (known && parts != [0; 4]).then(|| (0..4).max_by_key(|n| parts[*n]).unwrap_or(0));
    out
}
/// The year to offer by itself: from 1 December to 31 January, once.
pub fn year_offer(year: u32, month: u32, seen: u32) -> Option<u32> {
    let y = match month {
        12 => year,
        1 => year - 1,
        _ => return None,
    };
    (seen < y).then_some(y)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn days_streaks_and_favourites() {
        assert_eq!((month_day(0), month_day(20_816), month_day(19_782)), ((1, 1), (12, 29), (2, 29)));
        let new = |id: &str| serde_json::from_str::<Instance>(&format!(r#"{{"id":"{id}","name":"{id}","version":"1.21","loader":"Vanilla","loader_version":null,"biome":"forest"}}"#)).unwrap();
        let game = |day: u64, hour: u64, seconds| SessionRecord { started: day * DAY + hour * 3600, seconds, crashed: false, summary: String::new() };
        let (mut a, mut b) = (new("a"), new("b"));
        // From an older Overgrove: no days yet.
        (a.sessions, a.total_seconds) = (vec![game(100, 5, 3600)], 50_000);
        a.played(game(101, 23, 7200), 0); // past midnight
        b.played(game(103, 5, 600), 0);
        b.played(game(110, 5, 20), 0);
        let r = recap(&[a.clone(), b], 104, 0);
        assert_eq!(r.days, BTreeMap::from([(100, 3600), (101, 3600), (102, 3600), (103, 600)]));
        assert_eq!((r.longest_streak, r.streak, r.best), (4, 4, Some((100, 3600))));
        assert_eq!((r.seconds, r.favourite), (57_820, Some(("a".into(), 57_200))));
        assert_eq!(recap(&[a], 105, 0).streak, 0);
        // Day 364 is the last of 1970: a game over midnight is split between the years.
        let mut c = new("c");
        c.played(game(364, 23, 7200), 0);
        assert_eq!(years(&[c.clone()], 0), [1971, 1970]);
        let y = year_recap(&[c.clone()], 1970, 0);
        assert_eq!((y.sum.seconds, y.sum.days.len(), y.months[11], y.favourite_part), (3600, 1, 3600, Some(3)));
        assert_eq!(year_recap(&[c.clone()], 1971, 0).favourite_part, Some(0));
        // Playing that no time of day is known for: say nothing about it.
        c.days.insert(10, 500);
        assert_eq!(year_recap(&[c], 1970, 0).favourite_part, None);
        assert_eq!((year_offer(2026, 12, 0), year_offer(2027, 1, 0), year_offer(2027, 1, 2026), year_offer(2027, 2, 0)), (Some(2026), Some(2026), None, None));
        // Seven hours ahead, 23:00 is already the next day.
        assert_eq!(day_of(23 * 3600, 7 * 3600), 1);
    }
}

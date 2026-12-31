//! Choosing a colour: a square of strengths, a bar of hues and a box for its code.
use super::*;
use crate::tex::Image;

pub struct Picker {
    pub hsv: [f32; 3],
    hex: Field,
    held: u8, // 1 the colour square, 2 the hue bar
}
pub fn rgb([h, s, v]: [f32; 3]) -> [u8; 3] {
    let f = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
    };
    [f(5.0), f(3.0), f(1.0)]
}
fn hsv(c: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = c.map(|c| c as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0.0 { 0.0 } else if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    [h / 6.0, if max == 0.0 { 0.0 } else { d / max }, max]
}
impl Picker {
    pub fn new(hsv: [f32; 3]) -> Picker {
        let mut p = Picker { hsv, hex: Field::default(), held: 0 };
        p.write_hex();
        p
    }
    pub fn set(&mut self, c: [u8; 3]) {
        self.hsv = hsv(c);
        self.write_hex();
    }
    pub fn rgb(&self) -> [u8; 3] {
        rgb(self.hsv)
    }
    pub fn code(&self) -> String {
        let [r, g, b] = self.rgb();
        format!("{r:02X}{g:02X}{b:02X}")
    }
    fn write_hex(&mut self) {
        self.hex.set(&self.code());
    }
    pub fn held(&self) -> bool {
        self.held > 0
    }
    /// True when the picker's current colour matches the accent string the
    /// settings hold. Named presets and custom "#RRGGBB" codes both compare
    /// against the rendered colour, so the picker can tell if it's in sync.
    pub fn matches(&self, accent: &str) -> bool {
        let own = format!("#{}", self.code());
        if own.eq_ignore_ascii_case(accent) {
            return true;
        }
        crate::ui::accent_colour(accent).is_some_and(|c| c == self.rgb())
    }
    /// Draws the square, with the bar and the box in the 104 below it. True when the colour changed.
    pub fn show(&mut self, u: &mut Ui, sq: Rect) -> bool {
        let was = self.rgb();
        let hue = (self.hsv[0] * 90.0).round() / 90.0;
        let name = format!("shades {hue}");
        if !u.has_photo(&name) {
            let mut i = Image { w: 24, h: 24, px: vec![] };
            for v in 0..24 {
                for s in 0..24 {
                    let c = rgb([hue, s as f32 / 23.0, 1.0 - v as f32 / 23.0]);
                    i.px.extend([c[0], c[1], c[2], 255]);
                }
            }
            u.add_photo(&name, &i);
        }
        u.photo(&name, sq, 10.0, true);
        if !u.has_photo("hues") {
            let px = (0..96).flat_map(|h| { let c = rgb([h as f32 / 96.0, 0.85, 0.95]); [c[0], c[1], c[2], 255] }).collect::<Vec<u8>>();
            u.add_photo("hues", &Image { w: 96, h: 1, px });
        }
        let bar = r(sq.x, sq.y + sq.h + 10.0, sq.w, 22.0);
        u.photo("hues", bar, 8.0, true);
        if u.live && u.press.is_some() {
            self.held = if u.pointed(sq) { 1 } else if u.pointed(bar) { 2 } else { 0 };
        }
        if !u.down {
            self.held = 0;
        }
        if u.pointed(sq) || u.pointed(bar) {
            u.over = true;
            u.hand = true;
        }
        let unit = |v: f32, a: f32, n: f32| ((v - a) / n).clamp(0.0, 1.0);
        match self.held {
            1 => (self.hsv[1], self.hsv[2]) = (unit(u.mouse[0], sq.x, sq.w), 1.0 - unit(u.mouse[1], sq.y, sq.h)),
            2 => self.hsv[0] = unit(u.mouse[0], bar.x, bar.w).min(0.999),
            _ => {}
        }
        let knob = |u: &mut Ui, x: f32, y: f32, [cr, cg, cb]: [u8; 3]| {
            u.fill(r(x - 9.0, y - 9.0, 18.0, 18.0), 9.0, hex(0xffffff));
            u.fill(r(x - 6.5, y - 6.5, 13.0, 13.0), 6.5, [cr as f32 / 255.0, cg as f32 / 255.0, cb as f32 / 255.0, 1.0]);
        };
        knob(u, sq.x + self.hsv[1] * sq.w, sq.y + (1.0 - self.hsv[2]) * sq.h, self.rgb());
        knob(u, bar.x + self.hsv[0] * bar.w, bar.y + 11.0, rgb([self.hsv[0], 0.85, 0.95]));
        let at = r(sq.x, bar.y + 32.0, sq.w, 40.0);
        if self.held() {
            self.write_hex();
            u.field("hex", at, &mut self.hex, "Colour code", None);
        } else {
            let before = self.hex.text.clone();
            u.field("hex", at, &mut self.hex, "Colour code", None);
            if self.hex.text != before {
                if let Some(c) = crate::ui::colour(&self.hex.text) {
                    self.hsv = hsv(c);
                }
            }
        }
        self.rgb() != was
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colours_survive() {
        for c in [[0, 0, 0], [255, 255, 255], [18, 200, 77], [250, 3, 129]] {
            assert_eq!(rgb(hsv(c)), c);
        }
    }
}

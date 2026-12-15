//! Subcell raster for terminal charts. Each character carries two by four dots.
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::Frame;

#[derive(Clone, Copy)]
pub(super) struct Scale {
    pub low: f64,
    pub high: f64,
}

impl Scale {
    // Pad the observations and round outward. An upper limit outside the
    // observations is a caption only. It must never change the axis.
    pub fn new(values: &[Option<f64>], target: Option<f64>, zero: bool) -> Option<Self> {
        let mut iter = values.iter().flatten().copied();
        let first = iter.next()?;
        let (mut lo, mut hi) = iter
            .chain(target)
            .fold((first, first), |(a, b), v| (a.min(v), b.max(v)));
        if zero {
            lo = 0.;
        }
        let span = (hi - lo).max(hi.abs() * 0.01);
        if span == 0. {
            return Some(Self { low: 0., high: 1. });
        }
        let magnitude = 10f64.powf((span / 8.).log10().floor());
        let step = [1., 2., 5., 10.]
            .into_iter()
            .map(|s| s * magnitude)
            .find(|s| *s >= span / 8.)
            .unwrap_or(magnitude);
        hi = ((hi + span * 0.015) / step).ceil() * step;
        lo = ((lo - span * 0.015) / step).floor().max(0.) * step;
        Some(Self { low: lo, high: hi })
    }

    pub fn y(&self, value: f64, height: usize) -> usize {
        (((self.high - value) / (self.high - self.low)).clamp(0., 1.) * (height - 1) as f64).round()
            as usize
    }
}

// A date belongs to the same horizontal position on every series,
// including when multiple days share a terminal column.
pub(super) fn x(i: usize, count: usize, width: usize) -> usize {
    (i * (width - 1) + (count - 1) / 2) / (count - 1)
}

pub(super) struct Dots {
    cells: Vec<u8>,
    width: usize,
    height: usize,
}

impl Dots {
    pub fn new(area: Rect) -> Self {
        Self {
            cells: vec![0; area.width as usize * area.height as usize],
            width: area.width as usize,
            height: area.height as usize,
        }
    }

    fn point(&mut self, x: usize, y: usize) {
        const MASK: [[u8; 4]; 2] = [[1, 2, 4, 64], [8, 16, 32, 128]];
        self.cells[y / 4 * self.width + x / 2] |= MASK[x % 2][y % 4];
    }

    pub fn plot(&mut self, values: &[Option<f64>], scale: Scale) {
        let mut prev: Option<(usize, usize)> = None;
        for (i, value) in values.iter().enumerate() {
            let Some(v) = value else {
                prev = None;
                continue;
            };
            let (u, v) = (
                x(i, values.len(), 2 * self.width),
                scale.y(*v, 4 * self.height),
            );
            self.point(u, v);
            if let Some((a, b)) = prev {
                let steps = (u - a).max(v.abs_diff(b));
                for k in 1..steps {
                    self.point(
                        a + ((u - a) * k + steps / 2) / steps,
                        (b * (steps - k) + v * k + steps / 2) / steps,
                    );
                }
            }
            prev = Some((u, v));
        }
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, color: Color) {
        for (idx, bits) in self.cells.iter().enumerate() {
            if *bits == 0 {
                continue;
            }
            let pos = (
                area.x + (idx % self.width) as u16,
                area.y + (idx / self.width) as u16,
            );
            f.buffer_mut()[pos]
                .set_char(char::from_u32(0x2800 + *bits as u32).unwrap())
                .set_style(
                    Style::new()
                        .fg(color)
                        .remove_modifier(Modifier::DIM)
                        .add_modifier(Modifier::BOLD),
                );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_zero_and_absent_day_are_distinct() {
        let values = [Some(0.), None, Some(2.)];
        let mut d = Dots::new(Rect::new(0, 0, 4, 1));
        d.plot(&values, Scale { low: 0., high: 2. });
        assert_eq!(d.cells, [64, 0, 0, 8]);
        assert!(Scale::new(&[None; 3], Some(40.), false).is_none());
        let s = Scale::new(&[Some(0.)], None, false).unwrap();
        assert!(s.high > s.low);
    }

    #[test]
    fn series_with_more_days_than_pixels_stays_in_bounds() {
        let values: Vec<_> = (0..90).map(|i| Some((i % 3) as f64)).collect();
        let mut d = Dots::new(Rect::new(0, 0, 7, 4));
        d.plot(&values, Scale::new(&values, None, false).unwrap());
        assert!(d.cells.iter().all(|b| *b != 0));
    }
}

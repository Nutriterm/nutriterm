//! Subcell raster for terminal charts. Each character carries two by four dots.
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::Frame;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fill {
    Line,
    Tint,
    Fade,
    Bars,
}

impl Fill {
    pub(crate) fn from_setting(value: Option<&str>) -> Self {
        match value {
            Some("line") => Self::Line,
            Some("tint") => Self::Tint,
            Some("fade") => Self::Fade,
            _ => Self::Bars,
        }
    }

    pub(crate) fn setting(self) -> &'static str {
        match self {
            Self::Bars => "bars",
            Self::Line => "line",
            Self::Tint => "tint",
            Self::Fade => "fade",
        }
    }

    pub(crate) fn next(self) -> Self {
        match self {
            Self::Line => Self::Tint,
            Self::Tint => Self::Fade,
            Self::Fade => Self::Bars,
            Self::Bars => Self::Line,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Line => "Line",
            Self::Tint => "Tint",
            Self::Fade => "Fade",
            Self::Bars => "Bars",
        }
    }
}

// Keep the terminal's own background when its color is unknown.
fn mix(bg: Color, ink: Color, percent: usize) -> Option<Color> {
    let (Color::Rgb(r, g, b), Color::Rgb(ir, ig, ib)) = (bg, ink) else {
        return None;
    };
    let channel =
        |a: u8, b: u8| ((a as usize * (100 - percent) + b as usize * percent + 50) / 100) as u8;
    Some(Color::Rgb(channel(r, ir), channel(g, ig), channel(b, ib)))
}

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

struct Column {
    top: usize,
    bottom: usize,
    sample: Option<usize>,
}

pub(super) struct Dots {
    cells: Vec<u8>,
    columns: Vec<Option<Column>>,
    width: usize,
    height: usize,
}

impl Dots {
    pub fn new(area: Rect) -> Self {
        Self {
            cells: vec![0; area.width as usize * area.height as usize],
            columns: (0..area.width).map(|_| None).collect(),
            width: area.width as usize,
            height: area.height as usize,
        }
    }

    fn point(&mut self, x: usize, y: usize) -> &mut Column {
        const MASK: [[u8; 4]; 2] = [[1, 2, 4, 64], [8, 16, 32, 128]];
        self.cells[y / 4 * self.width + x / 2] |= MASK[x % 2][y % 4];
        let col = self.columns[x / 2].get_or_insert(Column {
            top: y,
            bottom: y,
            sample: None,
        });
        col.top = col.top.min(y);
        col.bottom = col.bottom.max(y);
        col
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
            // When multiple days share a cell, keep the tallest measured bar.
            let col = self.point(u, v);
            col.sample = Some(v.min(col.sample.unwrap_or(v)));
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

    // Draw before the guides, targets, trace and label. Gaps in the raster
    // stay empty instead of being interpolated down to zero.
    pub fn fill(&self, f: &mut Frame, area: Rect, fill: Fill, color: Color, bg: Color) {
        if fill == Fill::Line {
            return;
        }
        if fill == Fill::Bars {
            let style = match mix(bg, color, 35) {
                Some(c) => Style::new().fg(c),
                None => Style::new().fg(color).add_modifier(Modifier::DIM),
            };
            for (col, column) in self.columns.iter().enumerate() {
                if let Some(top) = column.as_ref().and_then(|c| c.sample) {
                    for y in top / 4 + 1..self.height {
                        f.buffer_mut()[(area.x + col as u16, area.y + y as u16)]
                            .set_char('│')
                            .set_style(style);
                    }
                }
            }
            return;
        }
        for (col, column) in self.columns.iter().enumerate() {
            let Some(column) = column else { continue };
            // At the boundary, tint only the fraction below the trace.
            let mid = (column.top + column.bottom) / 2;
            let start = mid / 4;
            let depth = (self.height - start - 1).max(1);
            for row in start..self.height {
                let mut alpha = if fill == Fill::Fade {
                    32 - 28 * (row - start) / depth
                } else {
                    18
                };
                if row == start {
                    alpha = alpha * (3 - mid % 4) / 3;
                }
                if alpha == 0 {
                    continue;
                }
                let cell = &mut f.buffer_mut()[(area.x + col as u16, area.y + row as u16)];
                if let Some(c) = mix(bg, color, alpha) {
                    cell.set_bg(c);
                } else if alpha >= 9 {
                    cell.set_char(if alpha > 20 { '▒' } else { '░' })
                        .set_style(Style::new().fg(color).add_modifier(Modifier::DIM));
                }
            }
        }
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, color: Color) {
        self.draw_with_target(f, area, color, None);
    }

    // A terminal cell has one foreground but eight independently addressable
    // dots. Preserve both paths in a shared cell and brighten the crossing.
    pub fn draw_with_target(
        &self,
        f: &mut Frame,
        area: Rect,
        color: Color,
        target: Option<(&Self, Color)>,
    ) {
        let reading = Style::new()
            .fg(color)
            .remove_modifier(Modifier::DIM)
            .add_modifier(Modifier::BOLD);
        for (idx, &bits) in self.cells.iter().enumerate() {
            let (mask, style) = match target {
                Some((goal, gold)) if goal.cells[idx] != 0 => {
                    let style = if bits == 0 {
                        Style::new().fg(gold).add_modifier(Modifier::DIM)
                    } else {
                        reading.fg(gold)
                    };
                    (bits | goal.cells[idx], style)
                }
                _ => (bits, reading),
            };
            if mask == 0 {
                continue;
            }
            let pos = (
                area.x + (idx % self.width) as u16,
                area.y + (idx / self.width) as u16,
            );
            f.buffer_mut()[pos]
                .set_char(char::from_u32(0x2800 + u32::from(mask)).unwrap())
                .set_style(style);
        }
    }

    pub fn covers(&self, col: u16, row: u16) -> bool {
        self.cells[row as usize * self.width + col as usize] != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    #[test]
    fn zero_axis_keeps_high_readings_and_targets_visible() {
        let readings = [Some(69.1), None, Some(70.2)];
        let auto = Scale::new(&readings, None, false).unwrap();
        let zero = Scale::new(&readings, Some(77.), true).unwrap();
        assert!(auto.low > 60.);
        assert_eq!(zero.low, 0.);
        assert!(zero.high >= 77.);
        assert_eq!(zero.y(0., 32), 31);
        assert!(Scale::new(&[None, None], Some(72.), true).is_none());
    }

    #[test]
    fn tint_fade_and_daily_bars_keep_the_same_line_and_leave_gaps_empty() {
        let bounds = Rect::new(0, 0, 13, 8);
        let mut dots = Dots::new(bounds);
        dots.plot(
            &[Some(7.), Some(7.), None, Some(0.)],
            Scale { low: 0., high: 10. },
        );
        let ink = Color::Rgb(200, 100, 50);
        let bg = Color::Rgb(0, 0, 0);
        let mut term = Terminal::new(TestBackend::new(13, 8)).unwrap();
        for fill in [Fill::Line, Fill::Tint, Fill::Fade, Fill::Bars] {
            term.draw(|f| {
                f.buffer_mut().set_style(bounds, Style::new().bg(bg));
                dots.fill(f, bounds, fill, ink, bg);
                dots.draw(f, bounds, ink);
            })
            .unwrap();
            let buf = term.backend().buffer();
            assert_eq!(buf[(0, 2)].fg, ink);
            assert_eq!(buf[(0, 0)].bg, bg);
            assert_eq!(buf[(12, 7)].bg, bg);
            for y in 0..8 {
                assert_eq!(buf[(8, y)].symbol(), " ");
                assert_eq!(buf[(8, y)].bg, bg);
            }
            match fill {
                Fill::Line => assert_eq!(buf[(0, 7)].bg, bg),
                Fill::Tint => {
                    assert_eq!(buf[(0, 3)].bg, Color::Rgb(36, 18, 9));
                    assert_eq!(buf[(2, 7)].bg, buf[(0, 3)].bg);
                }
                Fill::Fade => {
                    assert_eq!(buf[(2, 7)].bg, Color::Rgb(8, 4, 2));
                    assert_ne!(buf[(2, 3)].bg, buf[(2, 7)].bg);
                }
                Fill::Bars => {
                    assert_eq!(buf[(0, 7)].symbol(), "│");
                    assert_eq!(buf[(2, 7)].symbol(), " ");
                    assert_eq!(buf[(4, 7)].symbol(), "│");
                }
            }
        }
    }

    #[test]
    fn crossing_keeps_every_dot_of_both_lines_and_skips_unknown_goals() {
        use ratatui::{backend::TestBackend, Terminal};
        let area = Rect::new(0, 0, 95, 14);
        let mut term = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
        let scale = Scale {
            low: 0.,
            high: 3000.,
        };
        let mut data = Dots::new(area);
        let mut goals = Dots::new(area);
        data.plot(
            &[
                Some(2100.),
                Some(2400.),
                Some(2100.),
                Some(2400.),
                Some(2100.),
            ],
            scale,
        );
        goals.plot(
            &[Some(2400.), Some(2100.), Some(2400.), None, Some(2100.)],
            scale,
        );
        term.draw(|f| {
            data.draw_with_target(f, area, Color::Magenta, Some((&goals, Color::Yellow)));
        })
        .unwrap();
        let buf = term.backend().buffer();
        let mut shared = 0;
        for (i, (&a, &b)) in data.cells.iter().zip(&goals.cells).enumerate() {
            if a | b == 0 {
                continue;
            }
            let cell = &buf.content[i];
            assert_eq!(
                cell.symbol().chars().next().unwrap() as u32,
                0x2800 + u32::from(a | b)
            );
            assert_eq!(
                cell.fg,
                if b == 0 {
                    Color::Magenta
                } else {
                    Color::Yellow
                }
            );
            if a != 0 && b != 0 && a != b {
                shared += 1;
            }
        }
        assert!(shared > 0);
        for x in 0..area.width {
            assert_eq!(
                (0..area.height).any(|y| goals.covers(x, y)),
                x <= 47 || x == 94
            );
        }
    }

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

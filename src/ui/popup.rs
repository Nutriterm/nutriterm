//! The frame of Options, the target list, Add Food, sync, updates and the first
//! launch: a title and a short status in the border, the body, then a ruled
//! footer that keeps its keys in view in every window.
use super::*;
use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Alignment, Position};
use ratatui::style::Color;
use ratatui::widgets::BorderType;
use std::cell::Cell;
use std::ops::Range;

/// A key and what it does. Without a key it is a note.
pub(super) type Key<'a> = (&'a str, &'a str);

/// What is under the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    /// A row of the open list, or a field of the open form.
    Row(usize),
    /// ` kg ▾ `, which opens the list of units.
    Unit,
    /// `‹` or `›` around the value in a row: false for the one before.
    Step(usize, bool),
    /// A button, or a hint that names its key: the same as pressing it.
    Key(KeyEvent),
    /// A hint that names two keys, to press one after the other.
    Keys(KeyEvent, KeyEvent),
}

impl From<KeyCode> for Hit {
    fn from(code: KeyCode) -> Self {
        Self::Key(code.into())
    }
}

pub(crate) type Open = (InputMode, View, bool);

/// What the last frame drew for the mouse: the popup on top, if there is one,
/// and everything that answers a click. Drawing it is what makes it clickable,
/// so a click always lands on what is seen.
#[derive(Default)]
pub(crate) struct Drawn {
    pub outer: Rect,
    pub hits: Vec<(Rect, Hit)>,
    /// The line at the bottom of the window.
    pub status: Rect,
    /// What was open. A click that comes before the next frame was meant for
    /// this one, so it is only taken while that is still open,
    pub open: Option<Open>,
    /// and while nothing here was pressed since.
    pub pressed: bool,
}

impl Drawn {
    /// A popup opens over `area`. What is behind it waits until it closes.
    /// Only the bottom line goes on, since its keys are those of the popup.
    pub fn cover(&mut self, area: Rect) {
        self.outer = area;
        let status = self.status;
        self.hits
            .retain(|(hit, _)| hit.intersects(status) && !hit.intersects(area));
    }

    pub fn add(&mut self, area: Rect, hit: impl Into<Hit>) {
        self.hits.push((area, hit.into()));
    }

    pub fn contains(&self, x: u16, y: u16) -> bool {
        self.outer.contains(Position::new(x, y))
    }

    pub fn hit(&self, x: u16, y: u16) -> Option<Hit> {
        let at = Position::new(x, y);
        let (_, hit) = self.hits.iter().find(|(area, _)| area.contains(at))?;
        Some(*hit)
    }
}

/// The key a hint starts with, and how much of the hint it takes.
pub(super) fn key(hint: &str) -> Option<(KeyEvent, usize)> {
    const NAMES: [(&str, KeyCode); 20] = [
        ("Enter", KeyCode::Enter),
        ("Esc", KeyCode::Esc),
        // Whatever isn't yes is no.
        ("any other key", KeyCode::Esc),
        ("any key", KeyCode::Esc),
        ("Tab", KeyCode::Tab),
        ("Shift+Tab", KeyCode::BackTab),
        ("PgUp", KeyCode::PageUp),
        ("PgDn", KeyCode::PageDown),
        ("Del", KeyCode::Delete),
        ("Backspace", KeyCode::Backspace),
        ("F8", KeyCode::F(8)),
        ("F10", KeyCode::F(10)),
        ("↑", KeyCode::Up),
        ("↓", KeyCode::Down),
        ("←", KeyCode::Left),
        ("→", KeyCode::Right),
        ("Space", KeyCode::Char(' ')),
        ("Ctrl+C", KeyCode::Char('c')),
        ("Ctrl+V", KeyCode::Char('v')),
        ("Ctrl+Z", KeyCode::Char('z')),
    ];
    let (name, code) = match NAMES.iter().find(|(name, _)| hint.starts_with(name)) {
        Some(&(name, code)) => (name.len(), code),
        None => {
            let c = hint.chars().next()?;
            (c.len_utf8(), KeyCode::Char(c))
        }
    };
    let arrow = |c| ('←'..='↓').contains(&c);
    let ends = match hint[name..].chars().next() {
        None | Some(' ' | ':' | '/') => true,
        // `↑↓`
        Some(c) => arrow(c) && hint.starts_with(arrow),
    };
    let modifiers = if hint.starts_with("Ctrl+") {
        KeyModifiers::CONTROL
    } else {
        KeyModifiers::NONE
    };
    ends.then(|| (KeyEvent::new(code, modifiers), name))
}

/// What the keys at the start of a hint do: `o s Sync` presses the one, then the
/// other.
pub(super) fn press(hint: &str) -> Option<Hit> {
    let (first, name) = key(hint)?;
    let second = hint[name..].strip_prefix(' ').and_then(key);
    let letter = |event: KeyEvent| matches!(event.code, KeyCode::Char('a'..='z'));
    Some(match second {
        Some((second, _)) if letter(first) && letter(second) => Hit::Keys(first, second),
        _ => Hit::Key(first),
    })
}

/// Two keys that do different things, so the words after them stand for neither.
pub(super) fn opposite(a: KeyEvent, b: KeyEvent) -> bool {
    use KeyCode::*;
    matches!(
        (a.code, b.code),
        (Up, Down) | (Left, Right) | (PageUp, PageDown)
    ) || matches!(
        (a.code, b.code),
        (Char('+'), Char('-')) | (Char('['), Char(']')) | (Char('L'), Char('R'))
    )
}

/// Makes the hints on a drawn line answer the mouse: `Enter:save  Esc:cancel`,
/// `y/Enter = confirm, any key = cancel` or `Enter Save   Esc Cancel`. A hint
/// that names no key, as `Type:kcal` or `1-4:view`, stays a note.
pub(super) fn hints(app: &App, area: Rect, line: &Line) {
    let text: String = line.spans.iter().map(|span| &*span.content).collect();
    let spare = usize::from(area.width).saturating_sub(text.width());
    let left = match line.alignment {
        Some(Alignment::Center) => spare / 2,
        Some(Alignment::Right) => spare,
        _ => 0,
    };
    let mut drawn = app.popup.borrow_mut();
    let mut add = |from: usize, to: usize, hit: Hit| {
        let [x, end] = [from, to].map(|at| area.x + (left + text[..at].width()) as u16);
        let hint = Rect::new(x, area.y, end - x, 1).intersection(area);
        if !hint.is_empty() {
            drawn.add(hint, hit);
        }
    };
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if rest.starts_with(' ') {
            at += 1;
            continue;
        }
        let gaps = ["  ", " · ", ", "];
        let end = gaps.iter().filter_map(|gap| rest.find(gap)).min();
        let end = at + end.unwrap_or(rest.trim_end().len());
        let mut keys = vec![];
        let mut next = at;
        while let Some((event, len)) = key(&text[next..end]) {
            keys.push((next, next + len, event));
            next += len;
            let after = &text[next..end];
            if let Some(more) = after.strip_prefix(" / ").or(after.strip_prefix('/')) {
                next = end - more.len();
            } else if after.is_empty() || after.starts_with([' ', ':']) {
                break;
            }
        }
        if let [(.., first), (.., second), ..] = keys[..] {
            for &(from, to, event) in &keys {
                add(from, to, Hit::Key(event));
            }
            if !opposite(first, second) {
                add(at, end, Hit::Key(first));
            }
        } else if let Some(hit) = press(&text[at..end]).filter(|_| !keys.is_empty()) {
            add(at, end, hit);
        }
        at = end + text[end..].chars().next().map_or(0, char::len_utf8);
        // `·` and `,` start nothing.
        at += text[at..].len() - text[at..].trim_start_matches(['·', ' ']).len();
    }
}

/// The line of a number being typed: the ` kg ▾ ` in it opens the list of
/// units, and what comes before that is the number. Feet and inches are two of
/// them, with the inches in the span `inches`.
pub(super) fn number_and_unit(app: &App, area: Rect, line: &Line, inches: Option<usize>) {
    let mut drawn = app.popup.borrow_mut();
    let mut x = area.x;
    let mut row = 0;
    for (i, span) in line.spans.iter().enumerate() {
        let place = Rect::new(x, area.y, span.width() as u16, 1).intersection(area);
        x += span.width() as u16;
        if span.content.contains('▾') {
            return drawn.add(place, Hit::Unit);
        }
        row += usize::from(inches == Some(i));
        drawn.add(place, Hit::Row(row));
    }
}

/// The first row of a list that shows `visible` of them, `chosen` included.
/// A row that is clicked stays under the mouse for the second click.
pub(super) fn top(app: &App, chosen: usize, rows: usize, visible: usize) -> usize {
    if visible == 0 {
        return 0;
    }
    let last = rows.saturating_sub(visible);
    let top = app.popup_top.get().min(last);
    let above = top.saturating_sub(chosen);
    let below = (chosen + 1).saturating_sub(top + visible);
    let top = if above.max(below) > 2 {
        chosen.saturating_sub(visible / 2).min(last)
    } else {
        top - above + below
    };
    app.popup_top.set(top);
    top
}

/// How far a text that is too tall for the window has been moved.
#[derive(Default)]
pub(crate) struct Scroll {
    top: Cell<usize>,
    end: Cell<usize>,
    page: Cell<usize>,
}

impl Scroll {
    pub fn reset(&self) {
        self.top.set(0);
    }

    pub fn down(&self) {
        self.top
            .set((self.top.get() + self.page.get()).min(self.end.get()));
    }

    pub fn up(&self) {
        self.top.set(self.top.get().saturating_sub(self.page.get()));
    }

    /// The first line to draw when `visible` of `lines` fit.
    pub fn place(&self, lines: usize, visible: usize) -> usize {
        self.end.set(lines.saturating_sub(visible));
        self.page.set(visible.saturating_sub(1).max(1));
        self.top.set(self.top.get().min(self.end.get()));
        self.top.get()
    }

    /// Which page this is, and of how many.
    pub fn pages(&self) -> String {
        let page = self.page.get();
        let of = |top: usize| top.div_ceil(page) + 1;
        format!("{} / {}", of(self.top.get()), of(self.end.get()))
    }
}

/// These screens show their keys and messages themselves.
pub(super) fn framed(mode: InputMode) -> bool {
    use InputMode::*;
    mode.first_run()
        || matches!(
            mode,
            ConfirmServing
                | Options
                | Updates
                | Sync
                | NutrientTargets
                | NutrientTargetEdit
                | Details
        )
}

pub(super) fn bold(color: Color) -> Style {
    Style::new().fg(color).add_modifier(Modifier::BOLD)
}

/// Where to cut `text` so that its first part fits `width`. At least one
/// character stays in it.
pub(super) fn cut(text: &str, width: usize) -> usize {
    let mut ends = text.char_indices().map(|(i, c)| i + c.len_utf8());
    let first = ends.next().unwrap_or(0);
    let fits = ends.take_while(|&end| text[..end].width() <= width);
    fits.last().unwrap_or(first)
}

/// Lines no wider than `width`. Only a word that is wider itself is cut.
pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![];
    for mut line in wrap_words(text, width) {
        while line.width() > width {
            let rest = line.split_off(cut(&line, width));
            lines.push(std::mem::replace(&mut line, rest));
        }
        lines.push(line);
    }
    lines
}

/// At most `last` lines, the last one ending in `…` if there would be more.
pub(super) fn clip(text: &str, width: usize, last: usize) -> Vec<String> {
    let mut lines = wrap(text, width);
    if lines.len() > last {
        let rest = lines.split_off(last - 1).join(" ");
        lines.push(truncate_str(&rest, width));
    }
    lines
}

pub(super) fn on_off(t: &Theme, on: bool) -> Span<'static> {
    if on {
        Span::styled("● On", t.good)
    } else {
        Span::styled("○ Off", t.muted())
    }
}

#[derive(Clone)]
pub(super) struct Row {
    line: Line<'static>,
    /// Columns, and what a click on them does.
    hits: Vec<(Range<usize>, Hit)>,
    keys: bool,
}

impl Row {
    pub fn is_blank(&self) -> bool {
        self.line.width() == 0
    }
}

/// The lines of a popup, fitted to its width.
pub(super) struct Body<'t> {
    pub t: &'t Theme,
    pub width: usize,
    pub rows: Vec<Row>,
}

impl<'t> Body<'t> {
    pub fn new(t: &'t Theme, area: Rect, width: u16) -> Self {
        Self {
            t,
            width: width.min(area.width).saturating_sub(6).into(),
            rows: vec![],
        }
    }

    pub fn line(&mut self, line: impl Into<Line<'static>>) {
        self.rows.push(Row {
            line: line.into(),
            hits: vec![],
            keys: false,
        });
    }

    /// A line that names keys, as the footer does.
    pub fn keys(&mut self, line: Line<'static>) {
        self.rows.push(Row {
            line,
            hits: vec![],
            keys: true,
        });
    }

    /// What a click on these columns of the last line does. The first one wins.
    pub fn hit(&mut self, columns: Range<usize>, hit: impl Into<Hit>) {
        if let Some(row) = self.rows.last_mut() {
            row.hits.push((columns, hit.into()));
        }
    }

    /// Left out first in a short window.
    pub fn blank(&mut self) {
        self.line(Line::default());
    }

    pub fn text(&mut self, text: &str, style: impl Into<Style>) {
        let style = style.into();
        for line in wrap(text, self.width) {
            self.line(Line::styled(line, style));
        }
    }

    /// `✓  Done`, with further lines under the first word.
    pub fn marked(&mut self, mark: &str, text: &str, style: impl Into<Style>) {
        let style = style.into();
        for (i, line) in wrap(text, self.width - 3).into_iter().enumerate() {
            let mark = if i == 0 { mark } else { "" };
            self.line(Line::styled(format!("{mark:<3}{line}"), style));
        }
    }

    pub fn heading(&mut self, text: &str) {
        let rest = self.width.saturating_sub(text.width() + 1);
        self.line(Line::from(vec![
            Span::styled(format!("{text} "), self.t.highlight),
            Span::styled("─".repeat(rest), self.t.border),
        ]));
    }

    pub fn rule(&mut self) {
        self.line(Line::styled("─".repeat(self.width), self.t.border));
    }

    /// `right` against the far edge. `left` gives way to it.
    pub fn pair(&mut self, left: Span<'static>, right: impl Into<Line<'static>>) {
        let line = self.across(vec![left], right.into());
        self.line(line);
    }

    /// One of several rows. The chosen one is in bold on a bar.
    pub fn choice(
        &mut self,
        chosen: bool,
        mark: &str,
        label: Span<'static>,
        right: impl Into<Line<'static>>,
        row: usize,
    ) {
        self.choice_with(chosen, mark, label, right, row, vec![]);
    }

    /// The same, with places on the right that do something else. Their columns
    /// count from the end of `right`.
    pub fn choice_with(
        &mut self,
        chosen: bool,
        mark: &str,
        label: Span<'static>,
        right: impl Into<Line<'static>>,
        row: usize,
        others: Vec<(Range<usize>, Hit)>,
    ) {
        let (color, style) = if chosen {
            (self.t.accent, label.style.add_modifier(Modifier::BOLD))
        } else {
            (self.t.muted(), label.style)
        };
        let mut right = right.into();
        right.push_span(" ");
        let left = vec![Span::styled(mark.to_owned(), color), label.style(style)];
        let line = self.across(left, right);
        let end = line.width() - 1;
        self.option(chosen, line, row);
        for (from_end, hit) in others {
            let columns = end - from_end.end..end - from_end.start;
            self.rows.last_mut().unwrap().hits.insert(0, (columns, hit));
        }
    }

    /// A line that a click chooses, on a bar once it is chosen.
    pub fn option(&mut self, chosen: bool, mut line: Line<'static>, row: usize) {
        if chosen {
            line.style = self.t.row();
        }
        self.line(line);
        self.hit(0..self.width, Hit::Row(row));
    }

    pub fn across(&self, mut left: Vec<Span<'static>>, right: Line<'static>) -> Line<'static> {
        let fixed: usize = left.iter().rev().skip(1).map(Span::width).sum();
        let room = self.width.saturating_sub(fixed + right.width() + 1);
        if let Some(label) = left.last_mut() {
            label.content = truncate_str(&label.content, room).into();
        }
        let used = left.iter().map(Span::width).sum::<usize>() + right.width();
        left.push(Span::raw(" ".repeat(self.width.saturating_sub(used))));
        left.extend(right.spans);
        Line::from(left)
    }
}

/// Keys in the middle of as many lines as they need.
fn footer(t: &Theme, rows: &[&[Key]], width: usize) -> Vec<Line<'static>> {
    let mut lines = vec![];
    for row in rows {
        let mut line = Line::default().centered();
        for &(key, action) in *row {
            let mut hint = Line::default();
            if key.is_empty() {
                hint.push_span(Span::styled(action.to_owned(), t.muted()));
            } else {
                hint.push_span(Span::styled(key.to_owned(), bold(t.accent)));
                hint.push_span(Span::raw(format!(" {action}")));
            }
            if line.width() > 0 {
                if line.width() + 3 + hint.width() > width {
                    lines.push(std::mem::replace(&mut line, Line::default().centered()));
                } else {
                    line.push_span(Span::raw("   "));
                }
            }
            line.spans.extend(hint.spans);
        }
        lines.push(line);
    }
    lines
}

pub(super) struct Popup {
    outer: Rect,
    pub body: Rect,
    keys: Vec<Line<'static>>,
}

impl Popup {
    /// Leaves the bottom line in view. A window that is too short for `rows`
    /// first loses the space around them.
    pub fn new(t: &Theme, area: Rect, width: u16, rows: usize, keys: &[&[Key]]) -> Self {
        let width = width.min(area.width);
        let keys = footer(t, keys, width.saturating_sub(4).into());
        let roomy = area.height >= 20;
        let room = area
            .height
            .saturating_sub(4 + u16::from(roomy) + keys.len() as u16);
        let rows = rows.min(usize::from(u16::MAX - 2)) as u16;
        let pad = u16::from(rows + 2 <= room || (roomy && rows > room));
        let rows = rows.min(room.saturating_sub(2 * pad));
        let height = rows + 2 * pad + 3 + keys.len() as u16;
        let outer = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + area.height.saturating_sub(height) / 2,
            width,
            height,
        );
        let body = Rect::new(
            outer.x + 3,
            outer.y + 1 + pad,
            width.saturating_sub(6),
            rows,
        );
        Self { outer, body, keys }
    }

    pub fn frame(&self, f: &mut Frame, app: &App, title: &str, status: &str) {
        let t = &app.theme;
        let outer = self.outer;
        clear(f, app, outer);
        let title = format!(" {title} ");
        let room = usize::from(outer.width).saturating_sub(title.width() + 8);
        let status = format!(" {} ", truncate_str(status, room));
        let edge = || Span::styled("─", t.border);
        let title = vec![edge(), Span::styled(title, bold(t.accent))];
        let mut block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(t.border)
            .title(Line::from(title));
        if status.width() > 2 {
            let status = vec![Span::styled(status, t.muted()), edge()];
            block = block.title(Line::from(status).right_aligned());
        }
        f.render_widget(block, outer);
        let line = |y| Rect::new(outer.x, y, outer.width, 1);
        let mut y = outer.bottom() - 2 - self.keys.len() as u16;
        let rule = format!("├{}┤", "─".repeat(usize::from(outer.width) - 2));
        f.render_widget(Line::styled(rule, t.border), line(y));
        for keys in &self.keys {
            y += 1;
            let line = line(y).inner(Margin::new(1, 0));
            f.render_widget(keys, line);
            hints(app, line, keys);
        }
    }

    /// Draws as many rows as fit from line `y` of the body.
    pub fn rows(&self, f: &mut Frame, app: &App, y: u16, rows: impl IntoIterator<Item = Row>) {
        for (y, row) in (self.body.y + y..self.body.bottom()).zip(rows) {
            let line = Rect::new(self.body.x, y, self.body.width, 1);
            if row.keys {
                hints(app, line, &row.line);
            }
            f.render_widget(row.line, line);
            for (columns, hit) in row.hits {
                let x = line.x + columns.start as u16;
                let part = Rect::new(x, y, columns.len() as u16, 1);
                app.popup.borrow_mut().add(part.intersection(line), hit);
            }
        }
    }
}

/// A popup that shows all of its body, or a page of it once leaving out the
/// blank lines isn't enough.
#[allow(clippy::too_many_arguments)]
pub(super) fn page(
    f: &mut Frame,
    app: &App,
    area: Rect,
    (title, status): (&str, &str),
    width: u16,
    keys: &[&[Key]],
    body: Body,
    scroll: &Scroll,
) {
    let mut rows = body.rows;
    let fit = |rows: &[Row], keys: &[&[Key]]| Popup::new(&app.theme, area, width, rows.len(), keys);
    let mut popup = fit(&rows, keys);
    if rows.len() > usize::from(popup.body.height) {
        rows.retain(|row| !row.is_blank());
        popup = fit(&rows, keys);
    }
    if rows.len() > usize::from(popup.body.height) {
        let mut keys = keys.to_vec();
        keys.insert(0, &[("PgUp", "Up"), ("PgDn", "Down")]);
        popup = fit(&rows, &keys);
    }
    let top = scroll.place(rows.len(), popup.body.height.into());
    popup.frame(f, app, title, status);
    popup.rows(f, app, 0, rows.into_iter().skip(top));
}

use super::popup::{bold, clip, cut, on_off, page, Body, Key, Popup};
use super::*;
use crate::app::sync_panel::{Counts, Screen};
use crate::home_network;
use crate::sync::{PortableCopies, Report, Resolution};
use crossterm::event::KeyCode;
use ratatui::style::Color;

const TITLE: &str = "Sync & Storage";

pub(super) fn render(f: &mut Frame, app: &App, area: Rect) {
    let panel = &app.sync_panel;
    match &panel.screen {
        Screen::Address | Screen::File => pairing(f, app, area),
        Screen::Status => match &panel.server {
            Some(server) => status(f, app, area, server),
            None => unreadable(f, app, area),
        },
        Screen::Review(report) => match report.conflicts.get(panel.conflict) {
            Some(key) if panel.confirm.is_none() => conflict(f, app, area, report, key),
            _ => review(f, app, area, report),
        },
        Screen::Portable(copies) => portable(f, app, area, copies),
        Screen::Disconnect => disconnect(f, app, area),
    }
}

/// Device files contain a 64-character key. Hide accidental pastes before they
/// grow to full length.
fn secret(value: &str) -> bool {
    let value = value.trim();
    value.len() >= 16 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn pairing(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let panel = &app.sync_panel;
    let first = matches!(panel.screen, Screen::Address);
    let mut body = Body::new(t, area, 72);
    body.text("Connect to a self-hosted server", bold(t.fg));
    let owner = "Use a server you trust. Its owner can read this diary.";
    body.text(owner, t.muted());
    body.blank();
    let room = body.width - 2;
    for (active, name, value, hint) in [
        (
            first,
            "Server address",
            &panel.address,
            "http://192.168.1.20:8174",
        ),
        (!first, "Device file path", &panel.file, "~/laptop.token"),
    ] {
        let (mark, style) = if active {
            ("▸", bold(t.accent))
        } else {
            (" ", t.muted().into())
        };
        // From one field to the other, with the same checks as its key.
        let turn = if first {
            KeyCode::Tab
        } else {
            KeyCode::BackTab
        };
        let turn = (!active).then_some(turn);
        body.line(Line::styled(format!("{mark} {name}"), style));
        turn.inspect(|&key| body.hit(0..body.width, key));
        let mut line = Line::from(if value.is_empty() || secret(value) {
            Span::styled(hint, t.muted())
        } else {
            Span::styled(create_food::tail(value, room - 1).to_owned(), t.fg)
        });
        let mut style = Style::new();
        if active {
            line.push_span(Span::styled("▏", t.accent));
            style = t.row();
        }
        line.push_span(" ".repeat(room.saturating_sub(line.width())));
        let spans = line.spans.into_iter().map(|span| span.patch_style(style));
        body.line(Line::from_iter(std::iter::once("  ".into()).chain(spans)));
        turn.inspect(|&key| body.hit(0..body.width, key));
        body.blank();
    }
    if secret(&panel.address) || secret(&panel.file) {
        let text = "Paste the file path only. Keep your key private.";
        body.marked("!", text, t.warning);
    } else if !panel.message.is_empty() {
        body.marked("!", &panel.message, t.danger);
    } else if first && home_network::readable(&panel.address) {
        let text = "Plain HTTP isn’t encrypted. Others on your network could read your diary.";
        body.marked("!", text, t.warning);
    } else if first {
        body.text("You can still use your diary offline.", t.muted());
    } else {
        let text = "Pairing shows a preview before anything transfers.";
        body.text(text, t.muted());
    }
    let (step, keys): (_, [Key; 3]) = if first {
        let leave = ("Esc", "Stay standalone");
        ("1 / 2", [("Enter", "Next"), ("Del", "Clear"), leave])
    } else {
        let pair = ("Enter", "Pair & preview");
        ("2 / 2", [pair, ("Del", "Clear"), ("Shift+Tab", "Back")])
    };
    let title = (TITLE, step);
    page(f, app, area, title, 72, &[&keys], body, &panel.scroll);
}

/// What the screen says first: a mark, its color, the line and one below it.
fn headline(app: &App) -> (&'static str, Color, String, String) {
    let t = &app.theme;
    let panel = &app.sync_panel;
    let message = panel.message.as_str();
    let (mark, color, label, detail) = if panel.busy() {
        let detail = "Your diary stays available offline.";
        ("◌", t.accent, message, detail)
    } else if let Some((label, detail)) = message.split_once(" │ ") {
        ("✓", t.good, label, detail)
    } else if !message.is_empty() {
        let (label, detail) = message
            .split_once(". ")
            .unwrap_or((message.trim_end_matches('.'), ""));
        let color = if label == "Manual sync required" {
            t.warning
        } else {
            t.danger
        };
        ("!", color, label, detail)
    } else if panel.paused {
        let (label, detail) = match (panel.conflicts, panel.automatic) {
            (true, false) => (
                "Review conflicts",
                "Choose which version to keep for each conflict.",
            ),
            (true, true) => (
                "Sync paused",
                "Choose which version to keep for each conflict.",
            ),
            (false, true) => ("Sync paused", "Review removals before resuming sync."),
            (false, false) => ("Review removals", "Preview changes before you sync."),
        };
        ("!", t.warning, label, detail)
    } else if panel.indicator() == Some("Sync delayed") {
        let detail = "The terminal will try again while it is open.";
        ("!", t.warning, "Sync delayed", detail)
    } else if panel.optional == 1 {
        let label = "1 food needs an optional catalog";
        let detail = "Copy it to a custom food so phones can open it.";
        ("!", t.warning, label, detail)
    } else if panel.optional > 0 {
        let label = format!("{} foods need an optional catalog", panel.optional);
        let detail = "Copy them to custom foods so phones can open them.";
        return ("!", t.warning, label, detail.into());
    } else if panel.automatic {
        let detail = "The terminal will sync while it is open.";
        ("✓", t.good, "Automatic sync is on", detail)
    } else if panel.changed {
        let detail = if panel.last_success.is_none() {
            "Sync once before turning on automatic sync."
        } else {
            "Preview the changes, or sync now."
        };
        ("!", t.warning, "Local changes pending", detail)
    } else {
        let detail = "Sync manually when you are ready.";
        ("✓", t.good, "Manual sync", detail)
    };
    (mark, color, label.into(), detail.into())
}

fn status(f: &mut Frame, app: &App, area: Rect, server: &str) {
    let t = &app.theme;
    let panel = &app.sync_panel;
    let mut body = Body::new(t, area, 72);
    let (mark, color, label, detail) = headline(app);
    body.marked(mark, &label, bold(color));
    let counts = format!("   {}", detail.replace(" · ", "   ·   "));
    if counts.width() <= body.width {
        body.line(Line::styled(counts, t.muted()));
    } else {
        body.marked("", &detail, t.muted());
    }
    body.blank();
    let name = |text| Span::styled(text, t.fg);
    body.heading("This Terminal");
    let last = match &panel.last_success {
        Some(time) => Span::styled(time.clone(), t.fg),
        None => Span::styled("No sync yet", t.muted()),
    };
    body.pair(name("Last sync this session"), last);
    let automatic = if !panel.automatic {
        on_off(t, false)
    } else if panel.paused {
        Span::styled("Paused", t.warning)
    } else {
        Span::styled("● On while open", t.good)
    };
    body.pair(name("Automatic sync"), automatic);
    if !panel.busy() {
        body.hit(0..body.width, KeyCode::Char('a'));
    }
    let pending = "Local changes pending";
    if panel.changed && label != pending && !detail.starts_with(pending) {
        let pending = Span::styled("Pending", t.warning);
        body.pair(name("Local changes"), pending);
    }
    if panel.optional > 0 && !label.ends_with("an optional catalog") {
        let foods = Span::styled(panel.optional.to_string(), t.warning);
        body.pair(name("Foods from an optional catalog"), foods);
    }
    body.blank();
    body.heading("Server");
    let shared = Span::styled("Shared with Desktop", t.muted());
    if server.width() + shared.width() + 2 <= body.width {
        body.pair(Span::styled(server.to_owned(), t.fg), shared);
    } else {
        body.text(server, t.fg);
        body.line(shared);
    }
    let source = "AGPLv3 · Server source at /source.zip with device auth";
    body.text(source, t.muted());

    let mut sync = vec![("p", "Preview changes"), ("F8", "Sync now")];
    if panel.optional > 0 {
        sync.push(("c", "Copy foods"));
    }
    let toggle = if panel.automatic {
        "Turn off automatic sync"
    } else {
        "Turn on automatic sync"
    };
    let rest = [("a", toggle), ("d", "Disconnect"), ("Esc", "Back")];
    let keys: &[&[Key]] = if panel.busy() {
        &[&[("Esc", "Back")]]
    } else {
        &[&sync, &rest]
    };
    let title = (TITLE, "Self-hosted");
    page(f, app, area, title, 72, keys, body, &panel.scroll);
}

fn unreadable(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let panel = &app.sync_panel;
    let mut body = Body::new(t, area, 66);
    let message = panel.message.as_str();
    let unreadable = "Cannot read the saved pairing";
    let (what, why) = match message.strip_prefix("Pairing changed. ") {
        Some(why) => ("Pairing changed", why),
        None if message.is_empty() || message.ends_with("Disconnect and pair again.") => {
            (unreadable, "Disconnect this pairing, then pair again.")
        }
        None => (unreadable, message),
    };
    body.marked("!", what, t.danger);
    body.blank();
    body.text(why, t.fg);
    body.text("Your diary will stay on this device.", t.muted());
    let keys = [("d", "Disconnect"), ("Esc", "Back")];
    let title = (TITLE, "Pairing");
    page(f, app, area, title, 66, &[&keys], body, &panel.scroll);
}

/// `2 records`, or `One record`.
fn records(n: usize) -> String {
    match n {
        1 => "One record".into(),
        n => format!("{n} records"),
    }
}

fn review(f: &mut Frame, app: &App, area: Rect, report: &Report) {
    let t = &app.theme;
    let panel = &app.sync_panel;
    let counts = panel.confirm.unwrap_or_else(|| Counts::from(report));
    let removing = counts.local + counts.remote;
    // The totals include the removals, which have their own column.
    let received = counts.received.saturating_sub(counts.local);
    let sent = counts.sent.saturating_sub(counts.remote);
    let merged = match counts.auto_merged {
        1 => "One change merged automatically.".into(),
        n => format!("{n} changes merged automatically."),
    };
    let choices = panel.confirm.is_some() && !panel.choices.is_empty();
    let same = received + sent + removing + counts.auto_merged == 0;

    let mut body = Body::new(t, area, 68);
    if removing > 0 {
        let from = match (counts.local, counts.remote) {
            (_, 0) => "this device",
            (0, _) => "the server",
            _ => "both diaries",
        };
        let text = format!("{} will be removed from {from}.", records(removing));
        body.text(&text, t.warning);
    } else if choices {
        body.text("Apply your choices to both diaries?", bold(t.fg));
    } else if same {
        body.marked("✓", "Both diaries are up to date.", t.good);
    } else if counts.auto_merged > 0 {
        body.marked("✓", &merged, t.good);
    } else {
        let n = records(received + sent).to_lowercase();
        let text = match (received, sent) {
            (0, _) => format!("Send {n} to your server?"),
            (_, 0) => format!("Receive {n} from your server?"),
            _ => format!("Sync {n} between both diaries?"),
        };
        body.text(&text, bold(t.fg));
    }
    if counts.auto_merged > 0 && (removing > 0 || choices) {
        body.marked("✓", &merged, t.good);
    }
    body.blank();
    let name = body.width - 38;
    let head = format!(
        "{:<name$}{:>22}{:>16}",
        "Destination", "Add or update", "Remove"
    );
    body.line(Line::styled(head, t.muted()));
    body.rule();
    for (side, changed, removed) in [
        ("This device", received, counts.local),
        ("Server", sent, counts.remote),
    ] {
        let color = |n, color| if n > 0 { color } else { t.muted() };
        body.line(vec![
            Span::styled(format!("{side:<name$}"), t.fg),
            Span::styled(format!("{changed:>22}"), color(changed, t.good)),
            Span::styled(format!("{removed:>16}"), color(removed, t.danger)),
        ]);
    }
    body.blank();
    if choices {
        let kept = |side| panel.choices.values().filter(|&&v| v == side).count();
        let number = |side| Span::styled(kept(side).to_string(), t.fg);
        body.line(vec![
            Span::styled("Kept from this device   ", t.muted()),
            number(Resolution::Local),
            Span::styled("       Kept from server   ", t.muted()),
            number(Resolution::Remote),
        ]);
    }
    if !panel.message.is_empty() {
        body.marked("!", &panel.message, t.warning);
    }
    if panel.confirm.is_some() && removing > 0 {
        let what = if removing == 1 {
            "this record"
        } else {
            "these records"
        };
        body.text(&format!("Remove {what} and sync both diaries?"), t.warning);
    } else if same {
        body.text("No records need to move.", t.muted());
    } else if !choices {
        let text = "Back up first if both diaries already contain entries.";
        body.text(text, t.muted());
    }

    let (title, keys) = if panel.confirm.is_some() {
        ("Confirm Sync", [("y", "Confirm sync"), ("Esc", "Back")])
    } else {
        let next = if removing > 0 {
            "Review removals"
        } else if same {
            "Finish sync"
        } else {
            "Apply changes"
        };
        let keys = [("a", next), ("Esc", "Cancel transfer")];
        ("Review Changes", keys)
    };
    let title = (title, &*format!("Revision {}", report.revision));
    page(f, app, area, title, 68, &[&keys], body, &panel.scroll);
}

/// Lines that keep every character, so a choice between two notes doesn't hide
/// what changed. A line that breaks at a space stands for that space.
fn fragments(value: &str, width: usize) -> Vec<String> {
    let value: String = value
        .chars()
        .map(|c| match c {
            '\n' => '↵',
            '\t' => '⇥',
            c if c.is_control() => '�',
            c => c,
        })
        .collect();
    let mut rows = vec![];
    for mut line in value.split_inclusive('↵') {
        while line.width() > width {
            let end = cut(line, width);
            let end = if line[end..].starts_with(' ') {
                end
            } else {
                line[..end].rfind(' ').filter(|&at| at > 0).unwrap_or(end)
            };
            rows.push(line[..end].to_owned());
            line = line[end..].strip_prefix(' ').unwrap_or(&line[end..]);
        }
        rows.push(line.to_owned());
    }
    if rows.is_empty() {
        rows.push(String::new());
    }
    rows
}

/// A conflict's title without the day it ends in.
fn dated(title: &str) -> (&str, &str) {
    let day = |text: &str| {
        let year = if text.contains(',') { "" } else { ", 2024" };
        chrono::NaiveDate::parse_from_str(&format!("{text}{year}"), "%b %d, %Y").is_ok()
    };
    match title.rsplit_once(" · ") {
        Some((name, date)) if day(date) => (name, date),
        _ => (title, ""),
    }
}

fn conflict(f: &mut Frame, app: &App, area: Rect, report: &Report, key: &str) {
    let t = &app.theme;
    let panel = &app.sync_panel;
    let width = area.width.saturating_sub(2).min(96);
    let short = area.height < 20;
    let mut body = Body::new(t, area, width);
    let column = (body.width - 3) / 2;
    let chosen = panel.choices.get(key);
    let kept = [Resolution::Local, Resolution::Remote].map(|side| chosen == Some(&side));
    let pair = |halves: [Line<'static>; 2]| {
        let mut line = Line::default();
        for ((half, kept), gap) in halves.into_iter().zip(kept).zip(["", " │ "]) {
            line.push_span(Span::styled(gap, t.border));
            let bar = if kept { t.row() } else { Style::new() };
            let pad = " ".repeat(column.saturating_sub(half.width()));
            for span in half.spans.into_iter().chain([Span::raw(pad)]) {
                line.push_span(span.patch_style(bar));
            }
        }
        line
    };

    // A click anywhere on a copy keeps it.
    let line = |body: &mut Body, halves| {
        body.line(pair(halves));
        body.hit(0..column + 1, KeyCode::Char('l'));
        body.hit(column + 2..body.width, KeyCode::Char('r'));
    };

    let title = report.titles.get(key).map_or(key, String::as_str);
    let (name, date) = dated(title);
    let room = body.width - date.width() - 2;
    let last = if short { 1 } else { 2 };
    for (i, line) in clip(name, room, last).into_iter().enumerate() {
        let date = if i == 0 { date } else { "" };
        let date = Span::styled(date.to_owned(), t.muted());
        body.pair(Span::styled(line, bold(t.fg)), date);
    }
    body.blank();
    let side = |name, kept| {
        let (mark, color) = if kept {
            ("●", t.accent)
        } else {
            ("○", t.fg)
        };
        let mark = Span::styled(format!(" {mark} "), color);
        Line::from(vec![mark, Span::styled(name, bold(color))])
    };
    line(
        &mut body,
        [side("This device", kept[0]), side("Server", kept[1])],
    );
    let head = body.rows.len();

    // The title names the record already, unless one copy is gone or the title
    // is cut.
    let clipped = popup::wrap(name, room).len() > last;
    let all = report.differences.get(key).map_or(&[][..], Vec::as_slice);
    let fields: Vec<_> = all
        .iter()
        .filter(|d| {
            let gone = d.local == "Deleted" || d.remote == "Deleted";
            d.field != "Record" || all.len() == 1 || clipped || gone
        })
        .collect();
    // `Weight (kg)` under the title Weight only has to say kg.
    let mut unit = "";
    let mut labels = true;
    if let [only] = fields[..] {
        let (what, of) = only
            .field
            .strip_suffix(')')
            .and_then(|field| field.split_once(" ("))
            .unwrap_or((&only.field, ""));
        if matches!(what, "Serving" | "Record") || what.eq_ignore_ascii_case(name) {
            (unit, labels) = (of, false);
        }
    }
    for field in &fields {
        if labels {
            let label = truncate_str(&field.field, column - 1);
            let label = Line::from(Span::styled(format!(" {label}"), t.muted()));
            line(&mut body, [label, Line::default()]);
        }
        let [left, right] = [&field.local, &field.remote].map(|value| match value.as_str() {
            text if unit.is_empty() || matches!(text, "Deleted" | "Unset") => {
                fragments(text, column - 1)
            }
            text => fragments(&format!("{text} {unit}"), column - 1),
        });
        let lines = left.len().max(right.len());
        for i in 0..lines {
            let style = if lines == 1 {
                bold(t.fg)
            } else if left.get(i) == right.get(i) {
                t.muted().into()
            } else {
                t.fg.into()
            };
            let half = |rows: &[String]| {
                let text = rows.get(i).map_or("", String::as_str);
                Line::from(Span::styled(format!(" {text}"), style))
            };
            line(&mut body, [half(&left), half(&right)]);
        }
    }
    let foot = body.rows.len();

    body.blank();
    if !panel.message.is_empty() {
        body.marked("!", &panel.message, t.warning);
    }
    let left = report.conflicts.len().saturating_sub(panel.choices.len());
    if left > 0 {
        let left = Span::styled(format!("{left} left"), t.warning);
        let note = "Keep a meal and its entries together.";
        body.pair(left, Span::styled(note, t.muted()));
    } else {
        let next = [
            Span::styled("a", bold(t.accent)),
            Span::raw(" Review choices"),
        ];
        let all = Span::styled("All chosen", t.good);
        body.pair(all, Line::from_iter(next));
        body.hit(
            body.width - "a Review choices".len()..body.width,
            KeyCode::Char('a'),
        );
    }

    let keys = [
        ("↑↓", "Move"),
        ("l", "Device"),
        ("r", "Server"),
        ("L/R", "All"),
        ("Esc", "Cancel"),
    ];
    let note = [("", "Cancel keeps your pairing. No changes are applied.")];
    // Long notes need the last line of a short window more.
    let needed = body.rows.iter().filter(|row| !row.is_blank()).count();
    let room = Popup::new(t, area, width, needed, &[&keys, &note])
        .body
        .height;
    let keys: &[&[Key]] = if short && usize::from(room) < needed {
        &[&keys]
    } else {
        &[&keys, &note]
    };
    let fit = |rows: usize| Popup::new(t, area, width, rows, keys);
    let mut popup = fit(body.rows.len());
    let mut rows = std::mem::take(&mut body.rows);
    let mut foot = rows.split_off(foot);
    let values = rows.split_off(head);
    if usize::from(popup.body.height) < rows.len() + values.len() + foot.len() {
        rows.retain(|row| !row.is_blank());
        foot.retain(|row| !row.is_blank());
        popup = fit(rows.len() + values.len() + foot.len());
    }
    let mut visible = usize::from(popup.body.height).saturating_sub(rows.len() + foot.len());
    if visible < values.len() {
        visible = visible.saturating_sub(1);
        panel.scroll.place(values.len(), visible);
        let turn = vec![
            Span::styled("PgUp", bold(t.accent)),
            Span::raw(" Up   "),
            Span::styled("PgDn", bold(t.accent)),
            Span::raw(" Down"),
        ];
        let pages = Span::styled(panel.scroll.pages(), t.muted());
        let turn = body.across(turn, pages.into());
        body.keys(turn);
        foot.splice(0..0, body.rows);
    }
    let top = panel.scroll.place(values.len(), visible);
    let place = format!("{} / {}", panel.conflict + 1, report.conflicts.len());
    popup.frame(f, app, "Resolve Conflicts", &place);
    rows.extend(values.into_iter().skip(top).take(visible));
    rows.extend(foot);
    popup.rows(f, app, 0, rows);
}

fn portable(f: &mut Frame, app: &App, area: Rect, copies: &PortableCopies) {
    let t = &app.theme;
    let mut body = Body::new(t, area, 66);
    body.text("Make custom copies for phones?", bold(t.fg));
    let why = "Phones cannot open foods from an optional catalog.";
    body.text(why, t.muted());
    let same = "Amounts and nutrients will stay the same.";
    body.text(same, t.muted());
    body.blank();
    body.heading("Foods");
    for food in copies.foods.iter().take(3) {
        let name = truncate_str(&food.name, body.width - 2);
        body.line(Line::styled(format!("  {name}"), t.fg));
    }
    if copies.foods.len() > 3 {
        let more = format!("  + {} more", copies.foods.len() - 3);
        body.line(Line::styled(more, t.muted()));
    }
    body.blank();
    let uses = [
        ("Diary entries", copies.entries),
        ("Templates", copies.template_items),
        ("Recipes", copies.ingredients),
    ];
    let line = |gap: &str| {
        let mut line = Line::default();
        for (i, (label, n)) in uses.into_iter().enumerate() {
            let before = if i == 0 { "" } else { "     " };
            line.push_span(Span::styled(format!("{before}{label}{gap}"), t.muted()));
            let style = if n > 0 { bold(t.fg) } else { t.muted().into() };
            line.push_span(Span::styled(n.to_string(), style));
        }
        line
    };
    let wide = line("   ");
    body.line(if wide.width() > body.width {
        line(" ")
    } else {
        wide
    });
    body.blank();
    let undo = "Copying clears undo history. Back up first.";
    body.marked("!", undo, t.warning);
    let foods = match copies.foods.len() {
        1 => "1 food".into(),
        n => format!("{n} foods"),
    };
    let keys = [("y", "Use copies"), ("Esc", "Cancel")];
    let title = ("Copy Optional Foods", &*foods);
    let scroll = &app.sync_panel.scroll;
    page(f, app, area, title, 66, &[&keys], body, scroll);
}

fn disconnect(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let panel = &app.sync_panel;
    let mut body = Body::new(t, area, 66);
    body.text("Disconnect Desktop and Terminal?", t.warning);
    body.blank();
    let copies = "Both copies stay intact. This diary will stop syncing.";
    body.text(copies, t.fg);
    let revoke = "Revoke this device on your server to disable its key.";
    body.text(revoke, t.muted());
    if !panel.message.is_empty() {
        body.blank();
        body.marked("!", &panel.message, t.danger);
    }
    let keys = [("y", "Disconnect"), ("Esc", "Cancel")];
    let title = ("Disconnect", "Self-hosted → Standalone");
    page(f, app, area, title, 66, &[&keys], body, &panel.scroll);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_line_loses_no_character() {
        for value in [
            "",
            "50 g",
            "one two  three   four",
            "Packed lunch\nfor the\ttrain",
            "東京の朝ごはん。味噌汁、ご飯、焼き鮭、海苔、漬物",
            "Crème bru\u{302}le\u{301}e with an unbreakableeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee word ",
        ] {
            for width in 2..40 {
                let rows = fragments(value, width);
                assert!(rows.iter().all(|row| row.width() <= width), "{rows:?}");
                // Only the one space that a break stands for may be gone.
                let shown = rows.concat();
                let whole = value.replace('\n', "↵").replace('\t', "⇥");
                assert_eq!(shown.replace(' ', ""), whole.replace(' ', ""));
                let gone = whole.chars().count() - shown.chars().count();
                assert!(gone < rows.len(), "{rows:?} of {value:?}");
            }
        }
    }

    #[test]
    fn a_day_is_split_from_the_title_and_other_words_are_not() {
        for (title, expected) in [
            (
                "Oats, raw · Breakfast · Dec 6",
                ("Oats, raw · Breakfast", "Dec 6"),
            ),
            ("Weight · Dec 26, 2025", ("Weight", "Dec 26, 2025")),
            ("Weight · Feb 29", ("Weight", "Feb 29")),
            ("Granola · Example Foods", ("Granola · Example Foods", "")),
            ("Oats", ("Oats", "")),
        ] {
            assert_eq!(dated(title), expected);
        }
    }
}

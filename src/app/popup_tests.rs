//! The popups that share one frame: in every window and theme, with long names
//! and other alphabets, and the mouse on what they show.

use super::sync_panel::Screen;
use super::test_support::*;
use super::updates::{Outcome, Status};
use super::*;
use crate::sync::{Difference, Report, Resolution};
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};

/// The first is the smallest that is drawn at all.
const WINDOWS: [(u16, u16); 6] = [(60, 16), (61, 19), (80, 20), (80, 24), (120, 36), (200, 60)];
const LONG: &str = "Pierogi z kapustą i grzybami · 東京の朝ごはん、味噌汁と焼き鮭 🥟 \
    παραδοσιακή μαγειρίτσα Unbreakableeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const ADDRESS: &str = "https://nutrition-diary.a-rather-long-household-name.example.org:8443/behind/a/proxy/that/adds/its/own/path";

fn symbol(buffer: &Buffer, x: u16, y: u16) -> &str {
    buffer[(x, y)].symbol()
}

fn text(buffer: &Buffer, y: u16, columns: std::ops::Range<u16>) -> String {
    columns.map(|x| symbol(buffer, x, y)).collect()
}

/// The words of the popup, after checking that its frame is whole, that nothing
/// touches it and that its last lines show every one of `keys`.
fn framed(s: &Shared, keys: &[&str]) -> String {
    let buffer = s.draw();
    let screen = lines(&buffer);
    let outer = s.app.popup.borrow().outer;
    let (left, right) = (outer.x, outer.right() - 1);
    assert!(outer.bottom() < s.size.1, "the bottom line is hidden");
    let corners = [
        (left, outer.y, "╭"),
        (right, outer.y, "╮"),
        (left, outer.bottom() - 1, "╰"),
        (right, outer.bottom() - 1, "╯"),
    ];
    for (x, y, corner) in corners {
        assert_eq!(symbol(&buffer, x, y), corner, "{:?}\n{screen}", s.size);
    }
    let mut rule = None;
    for y in outer.y + 1..outer.bottom() - 1 {
        let edges = (symbol(&buffer, left, y), symbol(&buffer, right, y));
        if edges == ("├", "┤") {
            assert_eq!(rule.replace(y), None, "two rules\n{screen}");
            continue;
        }
        assert_eq!(edges, ("│", "│"), "line {y} at {:?}\n{screen}", s.size);
        for x in [left + 1, right - 1] {
            assert_eq!(symbol(&buffer, x, y), " ", "line {y}\n{screen}");
        }
    }
    let rule = rule.unwrap_or_else(|| panic!("no rule\n{screen}"));
    let inside = |rows: std::ops::Range<u16>| {
        let rows = rows.map(|y| text(&buffer, y, left + 1..right));
        rows.collect::<Vec<_>>().join(" ")
    };
    let words = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let footer = words(inside(rule + 1..outer.bottom() - 1));
    for key in keys {
        assert!(footer.contains(key), "{key} at {:?}\n{screen}", s.size);
    }
    words(inside(outer.y..rule))
}

/// Every page of a sync screen.
fn pages(s: &mut Shared, keys: &[&str]) -> String {
    s.app.sync_panel.scroll.reset();
    let mut pages = vec![framed(s, keys)];
    loop {
        s.press(KeyCode::PageDown);
        let page = framed(s, keys);
        if pages.last() == Some(&page) {
            if pages.len() > 1 {
                assert!(lines(&s.draw()).contains("PgUp Up   PgDn Down"));
            }
            return pages.join(" ");
        }
        pages.push(page);
    }
}

fn says(s: &mut Shared, keys: &[&str], sentences: &[&str]) {
    for size in WINDOWS {
        s.size = size;
        let said = pages(s, keys);
        for sentence in sentences {
            assert!(said.contains(sentence), "{sentence} at {size:?}\n{said}");
        }
    }
}

fn paired(s: &mut Shared) {
    s.app.sync_panel.server = Some(ADDRESS.into());
    s.app.input_mode = InputMode::Sync;
}

fn report() -> Report {
    Report {
        uploaded: 3,
        downloaded: 2,
        removed_local: 0,
        removed_remote: 0,
        conflicts: vec![],
        titles: Default::default(),
        differences: Default::default(),
        auto_merged: 0,
        optional_foods: 0,
        revision: 41,
        applied: false,
        preview_id: "review".into(),
    }
}

fn difference(field: &str, local: &str, remote: &str) -> Difference {
    Difference {
        field: field.into(),
        local: local.into(),
        remote: remote.into(),
    }
}

/// Opens Add Food on a food with twelve portions and a very long name.
fn serving(s: &mut Shared) -> Result<i64> {
    let food = s.food(LONG)?;
    for i in 1..=12 {
        s.other.conn().execute(
            "INSERT INTO food_portions (food_id, amount, unit, gram_weight, description)
             VALUES (?1, 1, 'undetermined', ?2, ?3)",
            rusqlite::params![food, 10 * i, format!("portion {i:02} {LONG}")],
        )?;
    }
    Database::rebuild_fts(s.other.conn())?;
    s.app.tick();
    s.app.open_search_for_meal("Lunch");
    s.text("Pierogi");
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::ConfirmServing);
    Ok(food)
}

#[test]
fn long_names_stay_inside_the_frame_of_add_food() -> Result<()> {
    let mut s = shared()?;
    serving(&mut s)?;
    s.app.search_meal = LONG.into();
    let keys = ["Enter Add", "Tab Meal", "↑↓ Unit", "Esc Back"];
    for size in WINDOWS {
        s.size = size;
        for unit in 0..=13 {
            s.app.search_portion_idx = unit;
            let said = framed(&s, &keys);
            let name = match unit {
                0 => "● 100g".to_owned(),
                13 => "● Custom weight".to_owned(),
                unit => format!("● Portion {unit:02} Pierogi"),
            };
            assert!(said.contains(&name), "{name} at {size:?}\n{said}");
            for word in ["Pierogi z kapustą", "Meal", "Energy", "kcal", "Fat"] {
                assert!(said.contains(word), "{word} at {size:?}\n{said}");
            }
        }
        s.app.search_portion_idx = 0;
        s.retype("99999999999999999999999999999999999999999999999999");
        framed(&s, &keys);
        s.retype("abc");
        assert!(framed(&s, &keys).contains("Check amount"), "{size:?}");
        s.retype("1");
    }
    Ok(())
}

#[test]
fn a_unit_and_a_meal_chosen_with_the_mouse_are_saved() -> Result<()> {
    for size in WINDOWS {
        let mut s = shared()?;
        serving(&mut s)?;
        s.size = size;
        s.click_on("○ Portion 02");
        assert_eq!(s.app.search_portion_idx, 2, "{size:?}");
        // In a short window the list moves, and the rows with it.
        for _ in 0..3 {
            s.press(KeyCode::Down);
        }
        s.click_on("○ Portion 04");
        assert_eq!(s.app.search_portion_idx, 4, "{size:?}");
        s.click_on("Lunch ›");
        assert_eq!(s.app.search_meal, "Dinner");
        // Words do nothing.
        for beside in ["Serving Unit", "Energy"] {
            s.click_on(beside);
            assert_eq!(s.app.input_mode, InputMode::ConfirmServing, "{beside}");
            assert_eq!(s.app.search_portion_idx, 4, "{beside}");
        }
        s.retype("2");
        s.click_on("Enter Add");
        let entries = s.other.get_diary_entries(s.day)?;
        let [entry] = &entries[..] else {
            panic!("{} entries", entries.len());
        };
        assert_eq!(entry.meal, "Dinner");
        assert_eq!((entry.serving_qty, entry.gram_weight), (2.0, 80.0));
        assert!(entry.serving_unit.as_deref().unwrap().contains("04"));
    }
    Ok(())
}

#[test]
fn options_answer_the_mouse_wherever_the_list_has_moved_to() -> Result<()> {
    for size in WINDOWS {
        let mut s = shared()?;
        s.size = size;
        s.press(KeyCode::Char('o'));
        framed(&s, &["↑↓ Move", "s Sync", "u Updates", "Esc Exit"]);
        let water = |s: &Shared| s.other.get_setting_bool("show_water_tracker", true);
        // A heading does nothing.
        s.click_on("Display ─");
        assert_eq!(s.app.options_cursor, App::OPT_DESC);
        for _ in 0..5 {
            s.press(KeyCode::Down);
        }
        assert_eq!(s.app.options_cursor, App::OPT_SHOW_WATER);
        s.press(KeyCode::Up);
        s.click_on("Show water");
        assert_eq!(s.app.options_cursor, App::OPT_SHOW_WATER, "{size:?}");
        assert!(water(&s), "the first click only chooses");
        s.click_on("Show water");
        assert!(!water(&s), "{size:?}");
        let said = framed(&s, &["Enter Toggle"]);
        assert!(said.contains("Show water tracker ○ Off"), "{said}");

        // The last row, after the list has moved to its end.
        s.press(KeyCode::Up);
        while s.app.options_cursor != App::OPT_LEGAL {
            s.press(KeyCode::Down);
        }
        s.click_on("Check for Updates");
        assert_eq!(s.app.options_cursor, App::OPT_UPDATES);
        s.click_on("Check for Updates");
        assert_eq!(s.app.input_mode, InputMode::Updates, "{size:?}");
        s.press(KeyCode::Esc);
        s.draw();
        s.click(0, size.1 - 1);
        assert_eq!(s.app.input_mode, InputMode::Normal, "{size:?}");
    }
    Ok(())
}

#[test]
fn a_target_is_chosen_edited_and_reset_in_every_window() -> Result<()> {
    use crate::nutrition::FIBER;
    for size in WINDOWS {
        let mut s = shared()?;
        s.size = size;
        s.app.target_list = App::editable_target_ids();
        s.app.input_mode = InputMode::NutrientTargets;
        let said = framed(
            &s,
            &[
                "↑↓ Move",
                "Enter Edit",
                "d Reset",
                "D Reset all",
                "Esc Back",
            ],
        );
        assert!(said.contains("Nutrient Daily target Upper limit"));
        while !s.screen().contains("Fiber") {
            s.press(KeyCode::Down);
        }
        s.press(KeyCode::Up);
        s.click_on("Fiber");
        assert_eq!(s.app.input_mode, InputMode::NutrientTargets, "{size:?}");
        s.click_on("Fiber");
        assert_eq!(s.app.input_mode, InputMode::NutrientTargetEdit, "{size:?}");
        s.retype("41.5");
        let said = framed(&s, &["Tab Switch field", "Enter Save", "Esc Cancel"]);
        assert!(said.contains("Enter a daily target."), "{said}");
        assert!(said.contains("41.5▏ g"), "{said}");
        s.press(KeyCode::Enter);
        let saved = |s: &Shared| s.other.get_custom_target(FIBER).and_then(|(rda, _)| rda);
        assert_eq!(saved(&s), Some(41.5));
        s.app.input_mode = InputMode::NutrientTargets;
        assert!(framed(&s, &[]).contains("Fiber* 41.5 g"), "{size:?}");

        // Its two answers are buttons, and a click beside it leaves.
        let question = "Reset Fiber to its default? This will remove your custom target.";
        for leave in [KeyCode::Char('n'), KeyCode::Esc] {
            s.press(KeyCode::Char('d'));
            let said = framed(&s, &["y Reset", "n Cancel"]);
            assert!(said.contains(question), "{said}");
            // The question itself isn't an answer.
            s.click_on("Reset Fiber to");
            assert!(s.app.target_confirm_revert.is_some());
            s.press(leave);
            assert!(s.app.target_confirm_revert.is_none());
            assert_eq!(saved(&s), Some(41.5));
        }
        s.press(KeyCode::Char('d'));
        s.draw();
        s.click(0, 0);
        assert!(s.app.target_confirm_revert.is_none());
        assert_eq!(s.app.input_mode, InputMode::NutrientTargets);
        assert_eq!(saved(&s), Some(41.5));
        s.press(KeyCode::Char('d'));
        s.click_on("n Cancel");
        assert!(s.app.target_confirm_revert.is_none());
        assert_eq!(saved(&s), Some(41.5));
        s.press(KeyCode::Char('d'));
        s.click_on("y Reset");
        assert_eq!(saved(&s), None);
        let said = framed(&s, &["Enter Edit"]);
        assert!(!said.contains("Fiber*"), "{said}");
    }
    Ok(())
}

#[test]
fn a_search_in_the_targets_names_its_other_keys() -> Result<()> {
    let mut s = shared()?;
    s.app.target_list = App::editable_target_ids();
    s.app.input_mode = InputMode::NutrientTargets;
    for size in WINDOWS {
        s.size = size;
        s.text("fib");
        let said = framed(&s, &["Del Reset", "Backspace Filter", "Esc Back"]);
        assert!(said.contains("Search fib▏"), "{said}");
        assert!(said.contains("Fiber") && !said.contains("Protein"));
        s.text("zzz");
        assert!(framed(&s, &[]).contains("No matching nutrients."));
        for _ in 0..6 {
            s.press(KeyCode::Backspace);
        }
        assert!(framed(&s, &["d Reset"]).contains("Type to search"));
    }
    Ok(())
}

#[test]
fn updates_fit_every_window_without_pages() -> Result<()> {
    use crate::release_check::Release;
    let mut s = shared()?;
    s.app.input_mode = InputMode::Updates;
    s.app.updates.offer_for_test("1.10.10").every_device = true;
    s.app.update_outcome = Outcome::Sent;
    for automatic in [false, true] {
        s.app.updates.automatic = automatic;
        for newer in [false, true] {
            s.app.updates.status = Status::Complete(Release {
                version: "1.10.10".into(),
                newer,
            });
            for size in WINDOWS {
                s.size = size;
                let keys = ["b Open in browser", "a Toggle launch checks", "Esc Back"];
                let said = framed(&s, &keys);
                assert!(!s.screen().contains("PgDn"), "{size:?}\n{}", s.screen());
                for text in ["Sent to your browser.", "You choose when to install."] {
                    assert!(said.contains(text), "{text} at {size:?}\n{said}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn a_long_server_address_and_every_warning_can_be_read() -> Result<()> {
    let mut s = shared()?;
    paired(&mut s);
    s.app.sync_panel.changed = true;
    s.app.sync_panel.optional = 12;
    s.app.sync_panel.message =
        "Server unreachable. Check the address, connection and TLS certificate.".into();
    let keys = [
        "p Preview changes",
        "F8 Sync now",
        "c Copy foods",
        "a Turn on automatic sync",
        "d Disconnect",
        "Esc Back",
    ];
    let sentences = [
        "! Server unreachable Check the address, connection and TLS certificate.",
        "Last sync this session No sync yet",
        "Automatic sync ○ Off",
        "Local changes Pending",
        "Foods from an optional catalog 12",
        "Shared with Desktop",
        "AGPLv3 · Server source at /source.zip with device auth",
    ];
    says(&mut s, &keys, &sentences);
    for size in WINDOWS {
        s.size = size;
        let said = pages(&mut s, &keys).replace(' ', "");
        assert!(said.contains(ADDRESS), "{size:?}\n{said}");
    }

    s.app.sync_panel.message = "Pairing changed. Reopen Options → Sync & Storage.".into();
    s.app.sync_panel.server = None;
    let keys = ["d Disconnect", "Esc Back"];
    let kept = "Your diary will stay on this device.";
    says(&mut s, &keys, &["! Pairing changed", kept]);
    s.app.sync_panel.message = format!("{ADDRESS} is not a file this version can read.");
    let sentences = [
        "! Cannot read the saved pairing",
        "is not a file this version can read.",
        kept,
    ];
    says(&mut s, &keys, &sentences);

    s.app.sync_panel.screen = Screen::Disconnect;
    s.app.sync_panel.message = "Could not remove the saved pairing.".into();
    let sentences = [
        "Disconnect Desktop and Terminal?",
        "Both copies stay intact. This diary will stop syncing.",
        "Revoke this device on your server to disable its key.",
        "! Could not remove the saved pairing.",
    ];
    says(&mut s, &["y Disconnect", "Esc Cancel"], &sentences);
    Ok(())
}

#[test]
fn the_state_of_sync_leads_its_screen() -> Result<()> {
    let mut s = shared()?;
    paired(&mut s);
    type Change = fn(&mut App);
    let states: [(Change, &str); 9] = [
        (|_| (), "✓ Manual sync Sync manually when you are ready."),
        (
            |app| app.sync_panel.changed = true,
            "! Local changes pending Sync once before turning on automatic sync.",
        ),
        (
            |app| app.sync_panel.last_success = Some("13:01:27".into()),
            "! Local changes pending Preview the changes, or sync now.",
        ),
        (
            |app| app.sync_panel.automatic = true,
            "✓ Automatic sync is on The terminal will sync while it is open.",
        ),
        (
            |app| app.sync_panel.optional = 1,
            "! 1 food needs an optional catalog Copy it to a custom food so phones can open it.",
        ),
        (
            |app| app.sync_panel.paused = true,
            "! Sync paused Review removals before resuming sync.",
        ),
        (
            |app| app.sync_panel.conflicts = true,
            "! Sync paused Choose which version to keep for each conflict.",
        ),
        (
            |app| app.sync_panel.message = "Synced │ 2 sent · 1 received".into(),
            "✓ Synced 2 sent · 1 received",
        ),
        (
            |app| app.sync_panel.message = "A sync is already in progress. Retry shortly.".into(),
            "! A sync is already in progress Retry shortly.",
        ),
    ];
    for (change, expected) in states {
        change(&mut s.app);
        says(&mut s, &["F8 Sync now", "Esc Back"], &[expected]);
    }
    let said = pages(&mut s, &["a Turn off automatic sync"]);
    assert!(said.contains("Last sync this session 13:01:27"), "{said}");
    assert!(said.contains("Automatic sync Paused"), "{said}");
    s.app.sync_panel.paused = false;
    let said = pages(&mut s, &[]);
    assert!(said.contains("Automatic sync ● On while open"), "{said}");
    Ok(())
}

#[test]
fn pairing_warns_about_the_owner_and_hides_a_pasted_key() -> Result<()> {
    let mut s = shared()?;
    s.press(KeyCode::Char('o'));
    s.press(KeyCode::Char('s'));
    let owner = "Use a server you trust. Its owner can read this diary.";
    let offline = "You can still use your diary offline.";
    let keys = ["Enter Next", "Del Clear", "Esc Stay standalone"];
    says(&mut s, &keys, &["1 / 2", owner, offline, "~/laptop.token"]);
    s.text(ADDRESS);
    for size in WINDOWS {
        s.size = size;
        let said = framed(&s, &keys);
        // The end that is being typed stays in view.
        assert!(said.contains("adds/its/own/path▏"), "{size:?}\n{said}");
    }
    s.press(KeyCode::Delete);
    s.text("http://example.org");
    s.press(KeyCode::Enter);
    let error = "! This address needs HTTPS. Plain HTTP only works on a home network.";
    says(&mut s, &keys, &[error, owner]);
    s.press(KeyCode::Delete);
    s.text("192.168.1.20:8174");
    let open = "! Plain HTTP isn’t encrypted. Others on your network could read your diary.";
    says(&mut s, &keys, &[open, owner]);
    s.press(KeyCode::Delete);
    s.text("https://example.org");
    s.press(KeyCode::Enter);
    let keys = ["Enter Pair & preview", "Del Clear", "Shift+Tab Back"];
    let preview = "Pairing shows a preview before anything transfers.";
    says(
        &mut s,
        &keys,
        &["2 / 2", owner, preview, "https://example.org"],
    );
    let key = "0123456789abcdef".repeat(4);
    for typed in key.chars() {
        s.press(KeyCode::Char(typed));
    }
    says(
        &mut s,
        &keys,
        &["! Paste the file path only. Keep your key private."],
    );
    assert!(!s.screen().contains("0123456789abcdef"), "{}", s.screen());
    s.press(KeyCode::Delete);
    s.text("/no/such.token");
    s.press(KeyCode::Enter);
    let missing = "! Device file missing. Check the path and try again.";
    says(&mut s, &keys, &[missing, "/no/such.token▏"]);
    Ok(())
}

#[test]
fn a_review_counts_what_moves_and_what_goes() -> Result<()> {
    let mut s = shared()?;
    paired(&mut s);
    let backup = "Back up first if both diaries already contain entries.";
    for (change, sentences) in [
        (
            (3, 2, 0, 0, 0),
            &[
                "Sync 5 records between both diaries?",
                "This device 2 0 Server 3 0",
                backup,
            ][..],
        ),
        (
            (1, 0, 0, 0, 0),
            &[
                "Send one record to your server?",
                "This device 0 0 Server 1 0",
                backup,
            ],
        ),
        (
            (0, 4, 0, 0, 0),
            &["Receive 4 records from your server?", backup],
        ),
        (
            (6, 3, 1, 2, 0),
            &[
                "3 records will be removed from both diaries.",
                "Destination Add or update Remove",
                "This device 2 1 Server 4 2",
                backup,
            ],
        ),
        (
            (0, 0, 0, 0, 2),
            &["✓ 2 changes merged automatically.", backup],
        ),
        (
            (0, 0, 0, 0, 0),
            &["✓ Both diaries are up to date.", "No records need to move."],
        ),
    ] {
        let (uploaded, downloaded, removed_local, removed_remote, auto_merged) = change;
        s.app.sync_panel.screen = Screen::Review(Report {
            uploaded,
            downloaded,
            removed_local,
            removed_remote,
            auto_merged,
            ..report()
        });
        says(&mut s, &["Esc Cancel transfer"], sentences);
        assert!(s.screen().contains(" Revision 41 "));
    }
    Ok(())
}

#[test]
fn a_conflict_shows_both_copies_in_full() -> Result<()> {
    let mut s = shared()?;
    paired(&mut s);
    let note = format!("{LONG}\nand a second line");
    s.app.sync_panel.screen = Screen::Review(Report {
        conflicts: ["note", "weight", "gone", "food", "sleep"]
            .map(Into::into)
            .into(),
        titles: [
            ("sleep", "Sleep · Dec 5".into()),
            ("note", format!("{LONG} · Dec 26, 2025")),
            ("weight", "Weight · Dec 4".into()),
            ("gone", "Oats, raw · Breakfast · Dec 6".into()),
            ("food", "Granola · Example Foods".into()),
        ]
        .map(|(key, title)| (key.into(), title))
        .into(),
        differences: [
            ("sleep", vec![difference("sleep", "7.5", "8")]),
            ("note", vec![difference("Note", &note, "Short")]),
            ("weight", vec![difference("Weight (kg)", "81.2", "Unset")]),
            ("gone", vec![difference("Record", "Oats, raw", "Deleted")]),
            (
                "food",
                vec![
                    difference("Record", "Granola", "Granola"),
                    difference("Energy (kcal per 100 g)", "410", "455"),
                    difference("Brand", LONG, "Example Foods"),
                ],
            ),
        ]
        .map(|(key, differences)| (key.into(), differences))
        .into(),
        ..report()
    });
    let keys = ["↑↓ Move", "l Device", "r Server", "L/R All", "Esc Cancel"];
    for size in WINDOWS {
        s.size = size;
        s.app.sync_panel.conflict = 0;
        s.app.sync_panel.choices.clear();
        let said = pages(&mut s, &keys);
        assert!(said.contains("Dec 26, 2025"), "{said}");
        assert!(said.contains("5 left Keep a meal and its entries together."));
        // The two columns are read side by side, so look for the words.
        for word in ["Pierogi", "παραδοσιακή", "🥟", "and a second line", "Short"] {
            assert!(said.contains(word), "{word} at {size:?}\n{said}");
        }

        s.press(KeyCode::Down);
        let said = framed(&s, &keys);
        assert!(said.contains("Weight Dec 4"), "{said}");
        assert!(said.contains("81.2 kg │ Unset"), "{said}");
        framed(&s, &["Cancel keeps your pairing. No changes are applied."]);
        s.press(KeyCode::Char('r'));
        let said = framed(&s, &keys);
        assert!(said.contains("○ This device │ ● Server"), "{said}");
        assert!(said.contains("4 left"), "{said}");

        s.press(KeyCode::Down);
        let said = framed(&s, &keys);
        assert!(said.contains("Oats, raw · Breakfast Dec 6"), "{said}");
        assert!(said.contains("Oats, raw │ Deleted"), "{said}");

        s.press(KeyCode::Down);
        let said = pages(&mut s, &keys);
        assert!(said.contains("Energy (kcal per 100 g)"), "{size:?}\n{said}");
        assert!(said.contains("410 │ 455"), "{said}");
        assert!(!said.contains("Record"), "{said}");

        // The title says what it is already.
        s.press(KeyCode::Down);
        let said = framed(&s, &keys);
        assert!(said.contains("Sleep Dec 5"), "{said}");
        assert!(said.contains("7.5 │ 8"), "{said}");
        assert!(!said.contains("sleep"), "{said}");
        s.press(KeyCode::Char('L'));
        let said = framed(&s, &keys);
        assert!(said.contains("● This device │ ○ Server"), "{said}");
        assert!(said.contains("All chosen a Review choices"), "{said}");
        let kept = s.app.sync_panel.choices.values();
        assert!(kept.into_iter().all(|kept| *kept == Resolution::Local));
    }
    Ok(())
}

/// Seven presets bring their own colors, the last keeps the terminal's.
#[test]
fn the_chosen_row_and_the_diary_behind_it_read_in_every_theme() -> Result<()> {
    let mut s = shared()?;
    s.size = (120, 36);
    let food = s.food("Soup")?;
    s.log("Lunch", food, 100.0)?;
    s.app.tick();
    s.press(KeyCode::Char('o'));
    for index in 0..crate::theme::PRESET_NAMES.len() {
        s.app.theme = crate::theme::Theme::by_index(index);
        let name = s.app.theme.preset_name;
        let buffer = s.draw();
        let (row, _) = {
            let drawn = s.app.popup.borrow();
            let chosen = Hit::Row(s.app.options_cursor);
            *drawn.hits.iter().find(|(_, hit)| *hit == chosen).unwrap()
        };
        let label = &buffer[(row.x + 2, row.y)];
        assert!(label.modifier.contains(Modifier::BOLD), "{name}");
        assert!(!label.modifier.contains(Modifier::DIM), "{name}");
        // The terminal's own text on its own background.
        let own = (label.fg, label.bg) == (Color::Reset, Color::Reset);
        assert!(own || label.fg != label.bg, "{name}");
        assert_eq!(own, name == "terminal", "{name}");
        let below = &buffer[(row.x + 2, row.y + 1)];
        assert!(!below.modifier.contains(Modifier::BOLD), "{name}");
        // Beside the popup the diary keeps its own colors, dimmed.
        let behind = &buffer[(1, 1)];
        assert!(behind.modifier.contains(Modifier::DIM), "{name}");
        assert_eq!(behind.bg, s.app.theme.bg, "{name}");
        s.app.input_mode = InputMode::Normal;
        let plain = s.draw();
        s.app.input_mode = InputMode::Options;
        for x in 0..s.size.0 {
            let (open, plain) = (&buffer[(x, 1)], &plain[(x, 1)]);
            assert_eq!(open.symbol(), plain.symbol(), "{name}");
            assert_eq!((open.fg, open.bg), (plain.fg, plain.bg), "{name}");
        }
    }
    Ok(())
}

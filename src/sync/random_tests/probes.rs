//! Short sequences that a random run or a reading turned up. Each states
//! what a person expects, so it fails for as long as the problem exists.
use super::*;
use crate::desktop::dispatch;

pub(super) fn on<T>(device: &Device, work: impl FnOnce(&Database) -> Result<T>) -> Result<T> {
    let window = device.window.lock().unwrap();
    work(window.as_ref().context("window")?)
}

fn paired(server: &Server) -> Result<Device> {
    let device = Device::new()?;
    connection::connect_with_token(device.dir.path(), &server.url, &server.pair()?)?;
    Ok(device)
}

pub(super) fn automatic(device: &Device) -> Result<Report> {
    let dir = device.dir.path();
    let db = Database::open(Some(&dir.to_path_buf()))?;
    let id = connection::pairing_id(dir)?.context("pairing")?;
    connection::exchange_paired(&db, dir, &id)
}

pub(super) fn reviewed(device: &Device, choices: Option<Choices>) -> Result<Report> {
    let dir = device.dir.path();
    let db = Database::open(Some(&dir.to_path_buf()))?;
    let id = connection::pairing_id(dir)?.context("pairing")?;
    let preview = connection::preview_paired(&db, dir, &id)?;
    connection::exchange_choices(&db, dir, true, choices, Some(&preview.preview_id))
}

pub(super) fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 3, 4).unwrap()
}

fn note(device: &Device) -> Result<Option<String>> {
    on(device, |db| Ok(db.get_note(day())))
}

/// Laptop and desktop share a server. Its machine is put back to last
/// night's snapshot. The desktop, which was off since then, sends two
/// changes. The laptop syncs by itself.
#[test]
fn a_rolled_back_server_never_replaces_newer_values_unasked() -> Result<()> {
    let server = Server::start()?;
    let (laptop, desktop) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Old note"))?;
    reviewed(&laptop, None)?;
    reviewed(&desktop, None)?;
    let snapshot = server.backup()?;
    on(&laptop, |db| db.save_note(day(), "Newer note"))?;
    ensure!(automatic(&laptop)?.applied);
    server.roll_back(&snapshot)?;
    for weight in [70.0, 71.0] {
        on(&desktop, |db| db.log_weight(day(), weight, None).map(drop))?;
        ensure!(automatic(&desktop)?.applied);
    }
    let report = automatic(&laptop)?;
    println!("applied {}, note {:?}", report.applied, note(&laptop)?);
    ensure!(
        !report.applied || note(&laptop)?.as_deref() == Some("Newer note"),
        "The laptop's note went back to {:?} without a question",
        note(&laptop)?
    );
    Ok(())
}

/// The same, with a meal logged on the laptop after the snapshot.
#[test]
fn a_rolled_back_server_isnt_shown_as_deletions() -> Result<()> {
    let server = Server::start()?;
    let (laptop, desktop) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Old note"))?;
    reviewed(&laptop, None)?;
    reviewed(&desktop, None)?;
    let snapshot = server.backup()?;
    let add = |db: &Database| db.add_diary_entry(day(), "Lunch", 1, 1.0, None, 100.0);
    on(&laptop, add)?;
    ensure!(automatic(&laptop)?.applied);
    server.roll_back(&snapshot)?;
    for weight in [70.0, 71.0] {
        on(&desktop, |db| db.log_weight(day(), weight, None).map(drop))?;
        ensure!(automatic(&desktop)?.applied);
    }
    let report = automatic(&laptop)?;
    println!(
        "applied {}, would remove {} here, conflicts {:?}",
        report.applied, report.removed_local, report.conflicts
    );
    ensure!(
        !report.applied && report.removed_local == 0,
        "Asks to remove {} local records that nobody deleted",
        report.removed_local
    );
    // The review keeps the meal, and that is the end of it. Pairing again
    // leads to the same review.
    connection::disconnect(laptop.dir.path())?;
    connection::connect_with_token(laptop.dir.path(), &server.url, &server.pair()?)?;
    ensure!(reviewed(&laptop, None)?.applied);
    ensure!(automatic(&desktop)?.applied);
    for device in [&laptop, &desktop] {
        let meals = on(device, |db| Ok(db.get_diary_entries(day())?.len()))?;
        ensure!(meals == 1, "{meals} meals after the review");
        let report = automatic(device)?;
        ensure!(report.applied && report.uploaded + report.downloaded == 0);
    }
    Ok(())
}

/// The server was put back, and nobody else has used it since. Its number
/// is lower than the laptop's, which must not refuse to sync for good.
#[test]
fn a_server_that_was_put_back_and_left_alone_gets_the_diary_again() -> Result<()> {
    let server = Server::start()?;
    let laptop = paired(&server)?;
    on(&laptop, |db| db.save_note(day(), "Old note"))?;
    reviewed(&laptop, None)?;
    let snapshot = server.backup()?;
    let add = |db: &Database| db.add_diary_entry(day(), "Lunch", 1, 1.0, None, 100.0);
    on(&laptop, add)?;
    ensure!(automatic(&laptop)?.applied);
    server.roll_back(&snapshot)?;
    let report = automatic(&laptop)?;
    ensure!(!report.applied && report.conflicts.is_empty());
    ensure!(reviewed(&laptop, None)?.applied);
    let report = automatic(&laptop)?;
    ensure!(report.applied && report.uploaded + report.downloaded == 0);
    let entries = server.diary()?["records"]
        .to_string()
        .matches("\"entry\"")
        .count();
    ensure!(entries == 1, "The server has {entries} meals");
    Ok(())
}

/// An upload fails and goes out again as it was. Before the second try gets
/// there, the phone sends something, so the server refuses it. The first try
/// was lost, or it arrived late and just in time.
#[test]
fn a_second_try_that_comes_too_late_changes_nothing() -> Result<()> {
    for fault in [Fault::Dropped, Fault::Late] {
        let server = Server::start()?;
        let (laptop, phone) = (paired(&server)?, paired(&server)?);
        on(&laptop, |db| db.save_note(day(), "Old"))?;
        reviewed(&laptop, None)?;
        reviewed(&phone, None)?;
        let diary = server.diary()?["diary_id"]
            .as_str()
            .context("id")?
            .to_owned();
        let waiting = || on(&laptop, |db| Ok(pending::read(&db.conn, &diary)?.is_some()));
        server.take_sent();
        on(&laptop, |db| db.save_note(day(), "New"))?;
        server.arm(0, Some(fault), None);
        ensure!(automatic(&laptop).is_err());

        let (arrived, events) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let gate = Gate {
            method: "PUT",
            arrived,
            release: wait,
        };
        server.arm(1, None, Some(gate));
        let refused = std::thread::scope(|scope| -> Result<_> {
            let second = scope.spawn(|| automatic(&laptop));
            events.recv_timeout(std::time::Duration::from_secs(60))?;
            let late = server.deliver_late()?;
            ensure!(late == usize::from(fault == Fault::Late));
            server.arm(2, None, None);
            on(&phone, |db| db.log_weight(day(), 70.0, None).map(drop))?;
            ensure!(automatic(&phone)?.applied);
            release.send(())?;
            Ok(second.join().unwrap())
        })?;
        let error = refused.err().context("The second try was accepted")?;
        ensure!(error.to_string().contains("server changed"), "{error}");
        ensure!(waiting()?, "A refusal doesn't say what became of the first");
        let sent = server.take_sent();
        let mut tries = sent.iter().filter(|s| s.ticket < 2 && !s.saved);
        let (first, second) = (tries.next().context("1")?, tries.next().context("2")?);
        let next = &first.diary["next"];
        ensure!(next.is_string() && second.diary["next"] == *next && tries.next().is_none());

        // Now the history tells. Only a lost one has to be sent again.
        server.arm(3, None, None);
        let report = automatic(&laptop)?;
        ensure!(report.applied && report.conflicts.is_empty() && !waiting()?);
        ensure!(report.uploaded == usize::from(fault == Fault::Dropped));
        let ids = server.diary()?["history"].clone();
        let ids = ids.as_array().context("history")?;
        ensure!(ids.contains(next) == (fault == Fault::Late));
        ensure!(automatic(&phone)?.applied);
        for device in [&laptop, &phone] {
            ensure!(note(device)?.as_deref() == Some("New"));
        }
    }
    Ok(())
}

/// The laptop's first sync passes the phone's dinner on, but the reply is
/// lost, so nobody ever sees that dinner on the laptop. The phone deletes it
/// and renames the meal, and the laptop removes another meal of that day.
#[test]
fn an_answer_about_a_meal_brings_no_deleted_food_back() -> Result<()> {
    let server = Server::start()?;
    let (laptop, phone) = (paired(&server)?, paired(&server)?);
    let dinner = on(&phone, |db| {
        db.add_diary_entry(day(), "Dinner", 1, 1.0, None, 100.0)
    })?;
    reviewed(&phone, None)?;
    on(&laptop, |db| db.save_note(day(), "Hello"))?;
    server.arm(0, Some(Fault::Lost), None);
    ensure!(reviewed(&laptop, None).is_err());
    server.arm(1, None, None);
    ensure!(automatic(&phone)?.applied);
    on(&phone, |db| db.delete_diary_entry(dinner))?;
    let renamed = on(&phone, |db| db.rename_daily_meal(day(), "Dinner", "Supper"))?;
    ensure!(reviewed(&phone, None)?.applied);
    let removed = on(&laptop, |db| db.remove_daily_meal(day(), "Snacks"))?;
    ensure!(renamed && removed);

    let asked = reviewed(&laptop, None)?.conflicts;
    println!("asked about {asked:?}");
    ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Local)))?.applied);
    automatic(&phone)?;
    for device in [&laptop, &phone] {
        let meals = on(device, |db| Ok(db.get_diary_entries(day())?.len()))?;
        ensure!(meals == 0, "Deleted, on no screen, and back again");
    }
    ensure!(asked == [format!("layout/{}", day())]);
    Ok(())
}

/// A proxy sends an upload twice by itself. The first one is saved, and the
/// laptop only hears that the second one came too late.
#[test]
fn an_upload_that_was_saved_and_then_refused_counts() -> Result<()> {
    let server = Server::start()?;
    let laptop = paired(&server)?;
    on(&laptop, |db| db.save_note(day(), "Right"))?;
    reviewed(&laptop, None)?;
    on(&laptop, |db| db.save_note(day(), "Wrong"))?;
    server.arm(0, Some(Fault::Twice), None);
    ensure!(automatic(&laptop).is_err());
    on(&laptop, |db| db.save_note(day(), "Right"))?;
    let report = automatic(&laptop)?;
    ensure!(
        report.applied && note(&laptop)?.as_deref() == Some("Right"),
        "The note is {:?} again",
        note(&laptop)?
    );
    Ok(())
}

/// A proxy in front of the server can't pass a compressed upload on, so the
/// laptop sends it once more as it is.
#[test]
fn an_upload_that_was_refused_wasnt_sent() -> Result<()> {
    let server = Server::start()?;
    let laptop = paired(&server)?;
    on(&laptop, |db| db.save_note(day(), "Old"))?;
    reviewed(&laptop, None)?;
    let saved = |text: &str| -> Result<bool> {
        Ok(server.diary()?["records"][format!("note/{}", day())]["note"] == text)
    };
    let unconfirmed = || {
        on(&laptop, |db| {
            let sql = "SELECT count(*) FROM sync_pending";
            Ok(db.conn.query_row(sql, [], |r| r.get::<_, i64>(0))?)
        })
    };
    for status in [415, 400] {
        let text = format!("Not {status}");
        on(&laptop, |db| db.save_note(day(), &text))?;
        server.refuse(&[status]);
        ensure!(automatic(&laptop)?.applied && saved(&text)?);
        ensure!(unconfirmed()? == 0);
    }
    // This time the proxy takes neither.
    on(&laptop, |db| db.save_note(day(), "Refused"))?;
    server.refuse(&[415, 415]);
    ensure!(automatic(&laptop).is_err());
    ensure!(unconfirmed()? == 0 && saved("Not 400")?);
    let report = automatic(&laptop)?;
    ensure!(report.applied && report.uploaded == 1 && saved("Refused")?);
    Ok(())
}

/// Something in front of the server never answers a compressed upload. The
/// next attempt goes out as it is, or the laptop could never sync again. If it
/// was only the line, or the upload did arrive, nothing changes for later ones.
#[test]
fn an_upload_without_an_answer_goes_out_as_it_is_next_time() -> Result<()> {
    let server = Server::start()?;
    let laptop = paired(&server)?;
    on(&laptop, |db| db.save_note(day(), "Old"))?;
    reviewed(&laptop, None)?;
    server.take_packed();
    let count = std::cell::Cell::new(0);
    let edit = || {
        count.set(count.get() + 1);
        let text = format!("Note {}", count.get());
        on(&laptop, |db| db.save_note(day(), &text))
    };
    // Each sync opens the diary anew, like a command or an app that restarts.
    let fail = |fault| {
        server.arm(0, fault, None);
        ensure!(automatic(&laptop).is_err());
        server.arm(1, None, None);
        Ok(())
    };
    let sync = || {
        ensure!(automatic(&laptop)?.applied);
        let now = server.diary()?["records"][format!("note/{}", day())]["note"].clone();
        ensure!(now == format!("Note {}", count.get()), "{now}");
        Ok(())
    };
    for fault in [None, Some(Fault::Dropped)] {
        for edited_since in [true, false] {
            edit()?;
            if fault.is_none() {
                server.refuse(&[502]);
            }
            fail(fault)?;
            if edited_since {
                edit()?;
            }
            sync()?;
            edit()?;
            sync()?;
            ensure!(server.take_packed() == [true, false, true], "{fault:?}");
        }
    }
    // The one that isn't compressed fails as well, so it was something else.
    edit()?;
    for _ in 0..3 {
        fail(Some(Fault::Dropped))?;
    }
    ensure!(server.take_packed() == [true, false, true]);
    sync()?;
    server.take_packed();
    // The server unpacked these. It saved both, and only answered the second.
    for fault in [Fault::Lost, Fault::Twice] {
        edit()?;
        fail(Some(fault))?;
        edit()?;
        sync()?;
        ensure!(server.take_packed() == [true, true], "{fault:?}");
    }
    Ok(())
}

/// A proxy hangs up on every compressed upload, and the line fails on others
/// as well. Two tries in a row on a good line are always enough.
#[test]
fn a_proxy_that_drops_compressed_uploads_costs_a_second_try() -> Result<()> {
    let server = Server::start()?;
    let laptop = paired(&server)?;
    on(&laptop, |db| db.save_note(day(), "Old"))?;
    reviewed(&laptop, None)?;
    server.drop_packed();
    server.take_packed();
    let mut rng = Rng::new(20);
    let (mut edits, mut good, mut unlucky) = (0, 0, 0);
    let mut edit = || {
        edits += 1;
        let text = format!("Note {edits}");
        on(&laptop, |db| db.save_note(day(), &text))?;
        anyhow::Ok(text)
    };
    for round in 0..60 {
        let (mut text, mut tries, mut packed) = (edit()?, 0, false);
        loop {
            let fault = rng.chance(60).then(|| rng.pick(&Fault::ALL).copied());
            server.arm(round, fault.flatten(), None);
            let result = automatic(&laptop);
            let sent = server.take_packed();
            ensure!(!(packed && sent == [true]), "Compressed twice in a row");
            if let Ok(report) = result {
                ensure!(report.applied, "Asked about {:?}", report.conflicts);
                good += usize::from(fault.is_none());
                break;
            }
            if !sent.is_empty() {
                packed = sent == [true];
            }
            // The line, and not the proxy, had one that wasn't compressed.
            unlucky += usize::from(sent == [false]);
            tries = if fault.is_none() { tries + 1 } else { 0 };
            ensure!(tries < 2, "It never got through");
            if rng.chance(30) {
                text = edit()?;
            }
            if rng.chance(30) {
                server.deliver_late()?;
            }
        }
        let now = &server.diary()?["records"][format!("note/{}", day())]["note"];
        ensure!(*now == text, "The server has {now} instead of {text}");
    }
    ensure!(good > 10 && unlucky > 10, "{good} good, {unlucky} unlucky");
    Ok(())
}

/// The server gets its update with revision ids while one laptop still waits
/// for a reply from the old one. Nobody has to review anything for it.
#[test]
fn a_server_update_needs_no_review() -> Result<()> {
    let server = Server::start()?;
    server.with_ids(false);
    let (laptop, desktop) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Hello"))?;
    reviewed(&laptop, None)?;
    reviewed(&desktop, None)?;
    on(&laptop, |db| db.log_weight(day(), 70.0, None).map(drop))?;
    server.arm(0, Some(Fault::Lost), None);
    ensure!(automatic(&laptop).is_err());
    server.arm(1, None, None);
    ensure!(server.diary()?["schema"] == WITHOUT_IDS);
    // The old one can't unpack an upload.
    ensure!(server.take_packed() == [false, false]);
    server.with_ids(true);
    on(&laptop, |db| db.log_sleep(day(), 7.0).map(drop))?;
    for device in [&laptop, &desktop, &laptop] {
        ensure!(automatic(device)?.applied);
    }
    ensure!(server.take_packed() == [true]);
    let diary = server.diary()?;
    ensure!(diary["schema"] == SCHEMA && diary["history"].as_array().map(Vec::len) == Some(1));
    for device in [&laptop, &desktop] {
        ensure!(oracle::wire(&diary["records"]) == device.view()?);
    }
    Ok(())
}

/// A server without ids gets two of the laptop's edits, and the laptop never
/// hears of either. Then the desktop edits the same meal.
#[test]
fn a_question_has_the_latest_edit_of_this_device() -> Result<()> {
    let server = Server::start()?;
    server.with_ids(false);
    let (laptop, desktop) = (paired(&server)?, paired(&server)?);
    eat(&laptop, "Lunch")?;
    reviewed(&laptop, None)?;
    reviewed(&desktop, None)?;
    let entry = |device: &Device| on(device, |db| Ok(db.get_diary_entries(day())?.remove(0)));
    let weigh = |device: &Device, grams: f64| {
        let id = entry(device)?.id;
        on(device, |db| db.update_diary_entry_serving(id, 1.0, grams))
    };
    let id = entry(&desktop)?.id;
    on(&desktop, |db| db.move_diary_entry(id, "Dinner").map(drop))?;
    ensure!(automatic(&desktop)?.applied);
    for grams in [150.0, 200.0] {
        weigh(&laptop, grams)?;
        server.arm(0, Some(Fault::Lost), None);
        ensure!(automatic(&laptop).is_err());
    }
    server.arm(1, None, None);
    ensure!(automatic(&desktop)?.applied);
    weigh(&desktop, 300.0)?;
    ensure!(automatic(&desktop)?.applied);
    ensure!(automatic(&laptop)?.conflicts.len() == 1);
    ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Local)))?.applied);
    ensure!(automatic(&desktop)?.applied);
    for device in [&laptop, &desktop] {
        let left = entry(device)?;
        let left = (left.meal.as_str(), left.gram_weight);
        ensure!(left == ("Dinner", 200.0), "{left:?}");
    }
    Ok(())
}

/// An upload times out but is still on its way. The person takes the edit
/// back and syncs again. Then the first upload arrives.
#[test]
fn an_edit_that_was_taken_back_stays_taken_back() -> Result<()> {
    let server = Server::start()?;
    let laptop = paired(&server)?;
    on(&laptop, |db| db.save_note(day(), "Right"))?;
    reviewed(&laptop, None)?;
    on(&laptop, |db| db.save_note(day(), "Wrong"))?;
    server.arm(0, Some(Fault::Late), None);
    ensure!(automatic(&laptop).is_err());
    on(&laptop, |db| db.save_note(day(), "Right"))?;
    ensure!(automatic(&laptop)?.applied);
    ensure!(server.deliver_late()? == 1);
    let report = automatic(&laptop)?;
    ensure!(
        !report.applied || note(&laptop)?.as_deref() == Some("Right"),
        "The note is {:?} again",
        note(&laptop)?
    );
    Ok(())
}

/// Three uploads arrive, and the laptop never hears of any. The second takes
/// back what the first one did. Then the server is put back to the first.
#[test]
fn what_was_taken_back_stays_so_when_the_server_is_put_back() -> Result<()> {
    let server = Server::start()?;
    let laptop = paired(&server)?;
    on(&laptop, |db| db.save_note(day(), "Old"))?;
    reviewed(&laptop, None)?;
    // Removing the meal takes a review.
    let lost = || {
        server.arm(0, Some(Fault::Lost), None);
        ensure!(reviewed(&laptop, None).is_err());
        Ok(())
    };
    on(&laptop, |db| db.save_note(day(), "New"))?;
    let lunch = eat(&laptop, "Lunch")?;
    lost()?;
    let snapshot = server.backup()?;
    on(&laptop, |db| db.save_note(day(), "Old"))?;
    on(&laptop, |db| db.delete_diary_entry(lunch).map(drop))?;
    lost()?;
    on(&laptop, |db| db.log_weight(day(), 70.0, None).map(drop))?;
    lost()?;
    server.roll_back(&snapshot)?;
    ensure!(reviewed(&laptop, None)?.applied);
    let left = (note(&laptop)?, meals(&laptop)?);
    ensure!(left == (Some("Old".into()), vec![]), "{left:?} is back");
    ensure!(oracle::wire(&server.diary()?["records"]) == laptop.view()?);
    Ok(())
}

pub(super) fn backup(device: &Device) -> Result<Backup> {
    let backup = Backup {
        dir: folder()?,
        phone: None,
        view: device.view()?,
        synced: View::new(),
        since: Seen::default(),
        bound: true,
        pairings: 0,
        known: Known::new(),
        restored: None,
        at: Seen::default(),
    };
    on(device, |db| {
        db.backup(&backup.dir.path().join("copy")).map(drop)
    })?;
    Ok(backup)
}

pub(super) fn eat(device: &Device, meal: &str) -> Result<i64> {
    on(device, |db| {
        db.add_diary_entry(day(), meal, 1, 1.0, None, 100.0)
    })
}

fn meals(device: &Device) -> Result<Vec<String>> {
    let entries = on(device, |db| db.get_diary_entries(day()))?;
    Ok(entries.into_iter().map(|e| e.meal).collect())
}

/// The laptop's upload arrives, but it never hears of that. The desktop
/// fetches it. Then the server is put back to before it, and the desktop
/// brings everything along again. Returns the laptop, which has synced
/// nothing since, and the desktop.
fn brought_along(sent: impl Fn(&Database) -> Result<()>) -> Result<(Server, Device, Device)> {
    let server = Server::start()?;
    let (laptop, desktop) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.log_water(day(), 109).map(drop))?;
    reviewed(&laptop, None)?;
    reviewed(&desktop, None)?;
    let snapshot = server.backup()?;
    on(&laptop, sent)?;
    server.arm(0, Some(Fault::Lost), None);
    ensure!(automatic(&laptop).is_err());
    server.arm(1, None, None);
    ensure!(automatic(&desktop)?.applied);
    server.roll_back(&snapshot)?;
    let both = Some(Choices::All(Resolution::Local));
    ensure!(reviewed(&desktop, both.clone())?.applied || reviewed(&desktop, None)?.applied);
    Ok((server, laptop, desktop))
}

/// Its own glass looks like one that somebody else drank.
#[test]
fn a_glass_that_came_back_with_the_server_counts_once() -> Result<()> {
    for more in [0, 100] {
        let glass = |ml| move |db: &Database| db.log_water(day(), ml).map(drop);
        let (_server, laptop, desktop) = brought_along(glass(126))?;
        if more > 0 {
            on(&laptop, glass(more))?;
        }
        let report = automatic(&laptop)?;
        if !report.applied {
            ensure!(report.conflicts == [format!("water/{}", day())]);
            ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Local)))?.applied);
        }
        ensure!(automatic(&desktop)?.applied || reviewed(&desktop, None)?.applied);
        for device in [&laptop, &desktop] {
            let ml = on(device, |db| Ok(db.daily_water(day())))?;
            let drunk = 235 + more;
            ensure!(ml == drunk, "Drank {drunk} ml, and one shows {ml} ml");
        }
    }
    Ok(())
}

/// Its own meal looks like one that somebody else added, after its person
/// deleted it. The other one may have moved it by then.
#[test]
fn a_deleted_meal_that_came_back_with_the_server_is_asked_about() -> Result<()> {
    let add = |db: &Database| {
        db.add_diary_entry(day(), "Lunch", 1, 1.0, None, 100.0)
            .map(drop)
    };
    let first = |db: &Database| Ok(db.get_diary_entries(day())?[0].id);
    for meal in ["Lunch", "Dinner"] {
        let (_server, laptop, desktop) = brought_along(add)?;
        let id = on(&desktop, first)?;
        on(&desktop, |db| db.move_diary_entry(id, meal).map(drop))?;
        ensure!(automatic(&desktop)?.applied && meals(&desktop)? == [meal]);
        let id = on(&laptop, first)?;
        on(&laptop, |db| db.delete_diary_entry(id))?;
        let report = automatic(&laptop)?;
        ensure!(
            !report.applied && report.conflicts.len() == 1,
            "The deleted meal is back: {:?}",
            meals(&laptop)?
        );
        ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Local)))?.applied);
        ensure!(automatic(&desktop)?.applied || reviewed(&desktop, None)?.applied);
        ensure!(meals(&laptop)?.is_empty() && meals(&desktop)?.is_empty());
    }
    Ok(())
}

/// Two uploads of the laptop arrive, and it never hears of that. They pass on
/// the desktop's meal, first as it was and then moved. The server is put back
/// to the first, and the desktop brings the second along. The laptop has done
/// nothing with that meal and never showed it. A note that it did change, and
/// changed back since, is still a question.
#[test]
fn what_an_upload_only_passed_on_is_no_question() -> Result<()> {
    for own in [false, true] {
        only_passed_on(own).with_context(|| format!("own note: {own}"))?;
    }
    Ok(())
}

fn only_passed_on(own: bool) -> Result<()> {
    let server = Server::start()?;
    let (laptop, desktop) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Old"))?;
    reviewed(&laptop, None)?;
    eat(&desktop, "Lunch")?;
    reviewed(&desktop, None)?;
    let passes_on = |edit: &dyn Fn(&Database) -> Result<()>| {
        on(&laptop, edit)?;
        server.arm(0, Some(Fault::Lost), None);
        ensure!(automatic(&laptop).is_err());
        server.arm(1, None, None);
        Ok(())
    };
    passes_on(&|db| db.save_note(day(), "New"))?;
    let snapshot = server.backup()?;
    let id = on(&desktop, |db| Ok(db.get_diary_entries(day())?[0].id))?;
    on(&desktop, |db| db.move_diary_entry(id, "Dinner").map(drop))?;
    ensure!(automatic(&desktop)?.applied);
    passes_on(&|db| {
        if own {
            db.save_note(day(), "Newer")?;
        }
        db.log_weight(day(), 70.0, None).map(drop)
    })?;
    ensure!(automatic(&desktop)?.applied);
    server.roll_back(&snapshot)?;
    let both = Some(Choices::All(Resolution::Local));
    ensure!(reviewed(&desktop, both)?.applied && meals(&desktop)? == ["Dinner"]);
    ensure!(meals(&laptop)?.is_empty());
    if own {
        on(&laptop, |db| db.save_note(day(), "New"))?;
    }
    let mut report = automatic(&laptop)?;
    if own {
        let asked = [format!("note/{}", day())];
        ensure!(report.conflicts == asked, "{:?}", report.conflicts);
        report = reviewed(&laptop, Some(Choices::All(Resolution::Local)))?;
    }
    ensure!(report.applied, "Asked about {:?}", report.conflicts);
    ensure!(meals(&laptop)? == ["Dinner"] && note(&laptop)?.as_deref() == Some("New"));
    Ok(())
}

/// A backup from just before an entry was sent is put back. The entry is in
/// it, and the person deletes it before the next sync.
#[test]
fn a_deletion_right_after_a_restore_stays() -> Result<()> {
    let server = Server::start()?;
    let mut laptop = paired(&server)?;
    on(&laptop, |db| db.save_note(day(), "Hello"))?;
    reviewed(&laptop, None)?;
    let id = eat(&laptop, "Lunch")?;
    let backup = backup(&laptop)?;
    // Making a backup changes nothing for the diary itself.
    ensure!(automatic(&laptop)?.applied);
    laptop.restore(&backup)?;
    on(&laptop, |db| db.delete_diary_entry(id))?;
    let report = automatic(&laptop)?;
    ensure!(!report.applied, "The deleted entry is back");
    let asked = &report.conflicts;
    ensure!(
        asked.len() == 1 && asked[0].starts_with("entry/"),
        "{asked:?}"
    );
    ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Local)))?.applied);
    ensure!(meals(&laptop)?.is_empty());
    let report = automatic(&laptop)?;
    ensure!(report.applied && report.uploaded + report.downloaded == 0);
    ensure!(!server.diary()?["records"].to_string().contains("\"entry\""));
    Ok(())
}

/// The same, but between the deletion and the first sync another backup is made
/// and put back. It knows as much as the first one.
#[test]
fn a_backup_of_a_restored_backup_forgets_nothing() -> Result<()> {
    let server = Server::start()?;
    let mut laptop = paired(&server)?;
    on(&laptop, |db| db.save_note(day(), "Hello"))?;
    reviewed(&laptop, None)?;
    let id = eat(&laptop, "Lunch")?;
    let first = backup(&laptop)?;
    ensure!(automatic(&laptop)?.applied);
    laptop.restore(&first)?;
    on(&laptop, |db| db.delete_diary_entry(id))?;
    eat(&laptop, "Dinner")?;
    let second = backup(&laptop)?;
    laptop.restore(&second)?;
    let report = automatic(&laptop)?;
    ensure!(!report.applied, "The deleted entry is back");
    let asked = &report.conflicts;
    ensure!(
        asked.len() == 2 && asked.iter().all(|key| key.starts_with("entry/")),
        "{asked:?}"
    );
    ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Local)))?.applied);
    ensure!(meals(&laptop)? == ["Dinner"]);
    let report = automatic(&laptop)?;
    ensure!(report.applied && report.uploaded + report.downloaded == 0);
    Ok(())
}

/// The same backup, but somebody deletes the entry on the phone before the
/// laptop is put back. Bringing it back needs a question.
#[test]
fn a_restored_backup_asks_about_what_the_phone_deleted() -> Result<()> {
    let server = Server::start()?;
    let (mut laptop, phone) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Hello"))?;
    reviewed(&laptop, None)?;
    reviewed(&phone, None)?;
    eat(&laptop, "Lunch")?;
    let backup = backup(&laptop)?;
    ensure!(automatic(&laptop)?.applied);
    ensure!(automatic(&phone)?.applied);
    let id = on(&phone, |db| Ok(db.get_diary_entries(day())?[0].id))?;
    on(&phone, |db| db.delete_diary_entry(id))?;
    reviewed(&phone, None)?;
    laptop.restore(&backup)?;
    let report = automatic(&laptop)?;
    ensure!(
        !report.applied,
        "The phone's deletion is undone without a question"
    );
    let asked = &report.conflicts;
    ensure!(
        asked.len() == 1 && asked[0].starts_with("entry/"),
        "{asked:?}"
    );
    ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Remote)))?.applied);
    ensure!(automatic(&phone)?.applied);
    ensure!(meals(&laptop)?.is_empty() && meals(&phone)?.is_empty());
    Ok(())
}

/// A backup from just before a sync has a glass of water that wasn't sent
/// yet. More water follows, and later the person restores that backup.
#[test]
fn a_restored_backup_doesnt_count_water_twice() -> Result<()> {
    let server = Server::start()?;
    let (mut laptop, phone) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Hello"))?;
    reviewed(&laptop, None)?;
    reviewed(&phone, None)?;
    on(&laptop, |db| db.log_water(day(), 250).map(drop))?;
    let backup = backup(&laptop)?;
    ensure!(automatic(&laptop)?.applied);
    on(&laptop, |db| db.log_water(day(), 300).map(drop))?;
    ensure!(automatic(&laptop)?.applied);
    laptop.restore(&backup)?;
    let report = automatic(&laptop)?;
    ensure!(!report.applied && report.conflicts == [format!("water/{}", day())]);
    ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Remote)))?.applied);
    ensure!(automatic(&phone)?.applied);
    for device in [&laptop, &phone] {
        let ml = on(device, |db| Ok(db.daily_water(day())))?;
        ensure!(ml == 550, "Drank 250 and 300 ml, and one shows {ml} ml");
    }
    Ok(())
}

/// A backup with a lunch and a glass of water that weren't sent yet is put
/// back on another computer. There the person deletes the lunch and drinks
/// more, and the first uploads get lost. The first computer may send both
/// before the next try. If an upload did arrive, and only its reply got lost,
/// nothing is left to ask.
#[test]
fn a_restored_backup_still_asks_after_a_lost_upload() -> Result<()> {
    for (faults, sent) in [
        (&[Fault::Dropped][..], true),
        (&[Fault::Busy], true),
        (&[Fault::Dropped, Fault::Busy], true),
        (&[Fault::Dropped], false),
        (&[Fault::Lost], false),
    ] {
        let server = Server::start()?;
        let (laptop, mut desktop) = (paired(&server)?, paired(&server)?);
        on(&laptop, |db| db.save_note(day(), "Hello"))?;
        reviewed(&laptop, None)?;
        let id = eat(&laptop, "Lunch")?;
        on(&laptop, |db| db.log_water(day(), 100).map(drop))?;
        desktop.restore(&backup(&laptop)?)?;
        on(&desktop, |db| db.delete_diary_entry(id))?;
        on(&desktop, |db| db.log_water(day(), 50).map(drop))?;
        for (ticket, &fault) in (0..).zip(faults) {
            server.arm(ticket, Some(fault), None);
            ensure!(reviewed(&desktop, None).is_err());
            // The program is closed and opened again.
            *desktop.window.lock().unwrap() = None;
            *desktop.window.lock().unwrap() = Some(open(desktop.dir.path())?);
        }
        server.arm(9, None, None);
        if sent {
            ensure!(automatic(&laptop)?.applied);
        }
        let report = reviewed(&desktop, None)?;
        let asked = report.conflicts.iter();
        let asked: Vec<_> = asked.filter_map(|k| k.split('/').next()).collect();
        if sent {
            ensure!(asked == ["entry", "water"], "{faults:?}: {asked:?}");
            let mine = Some(Choices::All(Resolution::Local));
            ensure!(reviewed(&desktop, mine)?.applied);
        } else {
            ensure!(report.applied && asked.is_empty(), "{faults:?}: {asked:?}");
        }
        ensure!(meals(&desktop)?.is_empty());
        let shown = on(&desktop, |db| Ok(db.daily_water(day())))?;
        let pours = &server.diary()?["records"][format!("water/{}", day())]["water"];
        let pours = pours.as_array().context("water")?.iter();
        let saved: i64 = pours.filter_map(|pour| pour[0].as_i64()).sum();
        ensure!(
            shown == 150 && saved == 150,
            "Drank 100 and 50 ml. {faults:?}: it shows {shown} ml, the server has {saved} ml"
        );
    }
    Ok(())
}

/// A desktop is set up from the laptop's backup, with a glass of water that
/// wasn't sent yet. There the person drinks more and syncs first. The laptop
/// goes on with its own copy, with or without another glass, which may be of
/// the same size. A tablet's glass can come in between.
#[test]
fn a_glass_in_two_copies_of_a_diary_counts_once() -> Result<()> {
    let log = |device: &Device, ml| on(device, |db| db.log_water(day(), ml).map(drop));
    for (more, other) in [
        (None, None),
        (Some(20), None),
        (None, Some(30)),
        (Some(20), Some(30)),
        (Some(100), Some(100)),
    ] {
        let server = Server::start()?;
        let (laptop, mut desktop) = (paired(&server)?, paired(&server)?);
        let tablet = paired(&server)?;
        on(&laptop, |db| db.save_note(day(), "Hello"))?;
        reviewed(&laptop, None)?;
        reviewed(&tablet, None)?;
        log(&laptop, 100)?;
        desktop.restore(&backup(&laptop)?)?;
        log(&desktop, 50)?;
        ensure!(reviewed(&desktop, None)?.applied);
        let mut glasses = vec![100, 50];
        for (device, ml) in [(&tablet, other), (&laptop, more)] {
            if let Some(ml) = ml {
                log(device, ml)?;
                glasses.push(ml);
            }
            let report = automatic(device)?;
            ensure!(report.applied && report.conflicts.is_empty());
        }
        let right: i32 = glasses.iter().sum();
        for device in [&laptop, &desktop, &tablet] {
            ensure!(automatic(device)?.applied);
            let ml = on(device, |db| Ok(db.daily_water(day())))?;
            ensure!(ml == right, "{glasses:?}, and one shows {ml} ml");
        }
        let pours = &server.diary()?["records"][format!("water/{}", day())]["water"];
        let pours = pours.as_array().context("water")?.iter();
        let mut saved: Vec<_> = pours.map(|pour| pour[0].clone()).collect();
        saved.sort_by_key(serde_json::Value::as_i64);
        glasses.sort_unstable();
        ensure!(json!(saved) == json!(glasses), "{glasses:?}: {saved:?}");
    }
    Ok(())
}

/// The laptop fetches a glass that the phone logged and sends it along with a
/// change of its own, but the reply is lost. Then somebody takes that glass
/// back. The laptop never showed it, so its side of a question doesn't either.
#[test]
fn a_glass_that_was_taken_back_isnt_this_devices() -> Result<()> {
    let key = format!("water/{}", day());
    let drunk = |device: &Device| on(device, |db| Ok(db.daily_water(day())));
    let log = |device: &Device, ml| on(device, |db| db.change_water(day(), ml).map(drop));
    let asks = |device: &Device, ml: i32| {
        let report = automatic(device)?;
        ensure!(!report.applied && report.conflicts == [key.clone()]);
        let rows = &report.differences[&key];
        let total = rows.iter().find(|row| row.field == "Water");
        let total = &total.context("Water")?.local;
        ensure!(*total == format!("{ml} ml"), "This device: {total}");
        Ok(())
    };
    for left in [0, 109] {
        // What the laptop showed is asked about, whichever side they take.
        for side in [None, Some(Resolution::Local), Some(Resolution::Remote)] {
            let server = Server::start()?;
            let (laptop, phone) = (paired(&server)?, paired(&server)?);
            log(&laptop, 109)?;
            reviewed(&laptop, None)?;
            reviewed(&phone, None)?;
            log(&phone, 130)?;
            ensure!(automatic(&phone)?.applied);
            on(&laptop, |db| db.log_sleep(day(), 7.0).map(drop))?;
            server.arm(0, Some(Fault::Lost), None);
            ensure!(automatic(&laptop).is_err());
            server.arm(1, None, None);
            log(&phone, left - 239)?;
            ensure!(reviewed(&phone, None)?.applied);
            let Some(side) = side else {
                // Nothing here has changed since, so there's no question.
                ensure!(automatic(&laptop)?.conflicts.is_empty());
                ensure!(reviewed(&laptop, None)?.applied && drunk(&laptop)? == left);
                continue;
            };
            log(&laptop, 159)?;
            asks(&laptop, 268)?;
            if left == 0 {
                // The answer gets lost, and they take their own glass back.
                server.arm(2, Some(Fault::Dropped), None);
                ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Local))).is_err());
                server.arm(3, None, None);
                log(&laptop, -159)?;
                asks(&laptop, 109)?;
                log(&laptop, 159)?;
            }
            ensure!(reviewed(&laptop, Some(Choices::All(side)))?.applied);
            ensure!(automatic(&phone)?.applied || reviewed(&phone, None)?.applied);
            let kept = if side == Resolution::Local { 268 } else { left };
            for device in [&laptop, &phone] {
                let ml = drunk(device)?;
                ensure!(ml == kept, "{ml} ml instead of {kept}");
            }
        }
    }
    Ok(())
}

/// A backup is restored, and nothing in it contradicts the server. The first
/// sync is still a reviewed one, but it has no questions, also not about what
/// was logged after the restore or never sent before.
#[test]
fn a_restored_backup_only_asks_where_the_server_differs() -> Result<()> {
    for sent in [true, false] {
        let server = Server::start()?;
        let mut laptop = paired(&server)?;
        on(&laptop, |db| db.save_note(day(), "Hello"))?;
        reviewed(&laptop, None)?;
        eat(&laptop, "Lunch")?;
        let backup = backup(&laptop)?;
        if sent {
            ensure!(automatic(&laptop)?.applied);
        }
        laptop.restore(&backup)?;
        eat(&laptop, "Dinner")?;
        let report = automatic(&laptop)?;
        ensure!(!report.applied, "Nobody reviewed the restored diary");
        ensure!(report.conflicts.is_empty(), "{:?}", report.conflicts);
        ensure!(reviewed(&laptop, None)?.applied);
        ensure!(meals(&laptop)?.len() == 2);
        let records = server.diary()?["records"].to_string();
        ensure!(records.matches("\"entry\"").count() == 2);
        // Once is enough.
        on(&laptop, |db| db.save_note(day(), "Later"))?;
        ensure!(automatic(&laptop)?.applied);
    }
    Ok(())
}

/// A copy without sync's tables stays without them, and one that never synced
/// gets no mark. What sync can't read doesn't stop a backup either.
#[test]
fn a_backup_succeeds_without_a_readable_sync_history() -> Result<()> {
    let copy = rusqlite::Connection::open_in_memory()?;
    let count = |sql: &str| -> Result<i64> { Ok(copy.query_row(sql, [], |row| row.get(0))?) };
    mark_backup(&copy)?;
    ensure!(count("SELECT COUNT(*) FROM sqlite_schema")? == 0);
    copy.execute_batch("CREATE TABLE foods (source_id INT, source_food_id TEXT)")?;
    store::initialize(&copy)?;
    mark_backup(&copy)?;
    ensure!(count("SELECT COUNT(*) FROM sync_pending")? == 0);
    copy.execute("INSERT INTO sync_diaries VALUES ('a', x'00')", [])?;
    mark_backup(&copy)?;
    let note: Vec<u8> = copy.query_row("SELECT changes FROM sync_pending", [], |r| r.get(0))?;
    ensure!(String::from_utf8(note)?.contains("\"restored\":[]"));
    Ok(())
}

/// The upload that follows that review gets lost, or only its reply does.
#[test]
fn the_review_of_a_restored_backup_counts_once_it_arrived() -> Result<()> {
    for fault in [Fault::Lost, Fault::Dropped, Fault::Busy] {
        let server = Server::start()?;
        let (mut laptop, phone) = (paired(&server)?, paired(&server)?);
        on(&laptop, |db| db.save_note(day(), "Hello"))?;
        reviewed(&laptop, None)?;
        reviewed(&phone, None)?;
        let id = eat(&laptop, "Lunch")?;
        let backup = backup(&laptop)?;
        ensure!(automatic(&laptop)?.applied);
        laptop.restore(&backup)?;
        on(&laptop, |db| db.delete_diary_entry(id))?;
        server.arm(0, Some(fault), None);
        ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Local))).is_err());
        server.arm(1, None, None);
        on(&phone, |db| db.log_weight(day(), 70.0, None).map(drop))?;
        // The phone has never seen that lunch if the deletion arrived.
        let _ = automatic(&phone)?;
        let report = automatic(&laptop)?;
        let arrived = fault == Fault::Lost;
        ensure!(report.applied == arrived, "{fault:?}");
        ensure!(report.conflicts.len() == usize::from(!arrived), "{fault:?}");
        ensure!(meals(&laptop)?.is_empty());
    }
    Ok(())
}

/// The terminal keeps a note that isn't saved yet among the settings, next to
/// others that belong to one device.
#[test]
fn only_the_water_goal_leaves_the_settings() -> Result<()> {
    let server = Server::start()?;
    let (laptop, phone) = (paired(&server)?, paired(&server)?);
    let draft = format!("note_draft/{}", day());
    let secret = |n: u8| format!(r#"["Saved","Secret {n}"]"#);
    on(&laptop, |db| {
        db.set_setting(&draft, &secret(1))?;
        db.set_setting("theme", "Secret theme")?;
        db.set_setting_i64("water_target_ml", 2400)?;
        db.save_note(day(), "Saved")
    })?;
    reviewed(&laptop, None)?;
    on(&laptop, |db| {
        db.set_setting(&draft, &secret(2))?;
        db.save_note(day(), "Saved again")
    })?;
    ensure!(automatic(&laptop)?.applied);
    ensure!(reviewed(&phone, None)?.applied);
    let sent = server.take_sent();
    ensure!(sent.len() == 2, "{} uploads", sent.len());
    for upload in sent {
        let records = upload.diary["records"].as_object().context("records")?;
        let settings: Vec<_> = records.keys().filter(|k| k.contains("setting")).collect();
        ensure!(settings == ["setting/water_target_ml"], "{settings:?}");
        let text = upload.diary.to_string();
        ensure!(!text.contains("Secret") && !text.contains("draft"));
    }
    ensure!(on(&laptop, |db| Ok(db.get_setting(&draft)))? == Some(secret(2)));
    ensure!(on(&phone, |db| Ok(db.get_setting(&draft)))? != Some(secret(2)));
    Ok(())
}

/// The laptop sends new meals, but the connection breaks and the server
/// never gets them. Then the phone sends its weight.
#[test]
fn a_broken_upload_doesnt_turn_new_meals_into_conflicts() -> Result<()> {
    let server = Server::start()?;
    let (laptop, phone) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Hello"))?;
    reviewed(&laptop, None)?;
    reviewed(&phone, None)?;
    let own = on(&laptop, |db| {
        db.create_custom_food("Granola", 400.0, 9.0, 60.0, 12.0)
    })?;
    for food in [1, 2, own] {
        on(&laptop, |db| {
            db.add_diary_entry(day(), "Lunch", food, 1.0, None, 100.0)
        })?;
    }
    server.arm(0, Some(Fault::Dropped), None);
    ensure!(automatic(&laptop).is_err());
    server.arm(1, None, None);
    on(&phone, |db| db.log_weight(day(), 70.0, None).map(drop))?;
    ensure!(automatic(&phone)?.applied);

    let report = automatic(&laptop)?;
    ensure!(
        report.applied && report.conflicts.is_empty(),
        "Asks about {} records that only this device ever had",
        report.conflicts.len()
    );
    Ok(())
}

/// Both changed the note, so the laptop asks. The person takes the server's
/// note, but the reply to that upload is lost.
#[test]
fn an_answer_isnt_forgotten_when_its_reply_is_lost() -> Result<()> {
    let server = Server::start()?;
    let (laptop, phone) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Old"))?;
    reviewed(&laptop, None)?;
    reviewed(&phone, None)?;
    on(&phone, |db| db.save_note(day(), "Theirs"))?;
    ensure!(automatic(&phone)?.applied);
    on(&laptop, |db| db.save_note(day(), "Mine"))?;
    // Something else to send, so that the answer goes out with an upload.
    on(&laptop, |db| db.log_sleep(day(), 7.0).map(drop))?;
    let asked = automatic(&laptop)?.conflicts;
    ensure!(asked.len() == 1, "Asked about {asked:?}");
    server.arm(0, Some(Fault::Lost), None);
    ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Remote))).is_err());
    server.arm(1, None, None);
    let report = automatic(&laptop)?;
    ensure!(
        report.applied,
        "Asks again about {:?}, which the server has",
        report.conflicts
    );
    ensure!(automatic(&phone)?.applied);
    for device in [&laptop, &phone] {
        ensure!(note(device)?.as_deref() == Some("Theirs"));
    }
    Ok(())
}

/// The other way round: the person takes their own note back, is asked and
/// keeps this device's version. That upload never reaches the server.
#[test]
fn an_answer_to_keep_this_device_isnt_forgotten() -> Result<()> {
    let server = Server::start()?;
    let (laptop, phone) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Old"))?;
    reviewed(&laptop, None)?;
    reviewed(&phone, None)?;
    on(&laptop, |db| db.save_note(day(), "Mine"))?;
    server.arm(0, Some(Fault::Lost), None);
    ensure!(automatic(&laptop).is_err());
    server.arm(1, None, None);
    ensure!(automatic(&phone)?.applied);
    on(&phone, |db| db.save_note(day(), "Theirs"))?;
    ensure!(automatic(&phone)?.applied);
    on(&laptop, |db| db.save_note(day(), "Old"))?;
    let asked = automatic(&laptop)?.conflicts;
    ensure!(asked.len() == 1, "Asked about {asked:?}");
    server.arm(2, Some(Fault::Dropped), None);
    ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Local))).is_err());
    server.arm(3, None, None);
    let report = automatic(&laptop)?;
    println!("applied {}, note {:?}", report.applied, note(&laptop)?);
    ensure!(
        !report.applied || note(&laptop)?.as_deref() == Some("Old"),
        "Kept this device's note, and got {:?} without a question",
        note(&laptop)?
    );
    Ok(())
}

/// The laptop sends a meal, but the reply is lost. The phone moves that meal
/// to Dinner, the laptop to Breakfast. The person at the laptop is asked and
/// takes Dinner, but that sync fails too. Then the phone deletes the meal.
#[test]
fn a_deletion_after_a_forgotten_answer_stays() -> Result<()> {
    let server = Server::start()?;
    let (laptop, phone) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Hello"))?;
    reviewed(&laptop, None)?;
    reviewed(&phone, None)?;
    let mine = on(&laptop, |db| {
        db.add_diary_entry(day(), "Lunch", 1, 1.0, None, 100.0)
    })?;
    server.arm(0, Some(Fault::Lost), None);
    ensure!(automatic(&laptop).is_err());
    server.arm(1, None, None);
    ensure!(automatic(&phone)?.applied);
    let theirs = on(&phone, |db| Ok(db.get_diary_entries(day())?[0].id))?;
    on(&phone, |db| db.move_diary_entry(theirs, "Dinner"))?;
    ensure!(automatic(&phone)?.applied);
    on(&laptop, |db| db.move_diary_entry(mine, "Breakfast"))?;
    // Something else to send, so that the laptop uploads at all.
    on(&laptop, |db| db.log_sleep(day(), 7.0).map(drop))?;
    let asked = automatic(&laptop)?.conflicts;
    ensure!(asked.len() == 1, "Asked about {asked:?}");
    server.arm(2, Some(Fault::Dropped), None);
    ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Remote))).is_err());
    server.arm(3, None, None);
    on(&phone, |db| db.delete_diary_entry(theirs))?;
    reviewed(&phone, None)?;
    let asked = automatic(&laptop)?.conflicts;
    let choices = (!asked.is_empty()).then_some(Choices::All(Resolution::Remote));
    reviewed(&laptop, choices)?;
    automatic(&phone)?;
    let left = on(&phone, |db| Ok(db.get_diary_entries(day())?.len()))?;
    println!("asked about {asked:?}, the server's for all: {left} entries");
    ensure!(
        left == 0,
        "Deleted on the phone, never asked about, and back on both"
    );
    Ok(())
}

/// The laptop is asked about its note and takes the phone's, but the reply is
/// lost. Then the phone goes back to the note that both had before.
#[test]
fn a_newer_note_survives_a_forgotten_answer() -> Result<()> {
    let server = Server::start()?;
    let (laptop, phone) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Old"))?;
    reviewed(&laptop, None)?;
    reviewed(&phone, None)?;
    on(&phone, |db| db.save_note(day(), "Theirs"))?;
    ensure!(automatic(&phone)?.applied);
    on(&laptop, |db| db.save_note(day(), "Mine"))?;
    // Something else to send, so that the answer goes out with an upload.
    on(&laptop, |db| db.log_sleep(day(), 7.0).map(drop))?;
    let asked = automatic(&laptop)?.conflicts;
    ensure!(asked.len() == 1, "Asked about {asked:?}");
    server.arm(0, Some(Fault::Lost), None);
    ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Remote))).is_err());
    server.arm(1, None, None);
    ensure!(automatic(&phone)?.applied);
    on(&phone, |db| db.save_note(day(), "Old"))?;
    ensure!(automatic(&phone)?.applied);
    let report = automatic(&laptop)?;
    println!("applied {}, note {:?}", report.applied, note(&laptop)?);
    if report.applied {
        automatic(&phone)?;
        ensure!(
            note(&phone)?.as_deref() == Some("Old"),
            "The dropped note is back without a question: {:?}",
            note(&phone)?
        );
    }
    Ok(())
}

/// Both people write the same. The reply to the laptop is lost, but the
/// server had nothing to change for it. Then the phone corrects its note.
#[test]
fn a_correction_isnt_overruled_by_an_equal_older_edit() -> Result<()> {
    let server = Server::start()?;
    let (laptop, phone) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Old"))?;
    reviewed(&laptop, None)?;
    reviewed(&phone, None)?;
    for device in [&phone, &laptop] {
        on(device, |db| db.save_note(day(), "Same"))?;
    }
    ensure!(automatic(&phone)?.applied);
    // Something else to send, so that the laptop uploads at all.
    on(&laptop, |db| db.log_sleep(day(), 7.0).map(drop))?;
    server.arm(0, Some(Fault::Lost), None);
    ensure!(automatic(&laptop).is_err());
    server.arm(1, None, None);
    ensure!(automatic(&phone)?.applied);
    on(&phone, |db| db.save_note(day(), "Old"))?;
    ensure!(automatic(&phone)?.applied);
    let report = automatic(&laptop)?;
    ensure!(automatic(&phone)?.applied);
    println!("applied {}, note {:?}", report.applied, note(&phone)?);
    ensure!(
        note(&phone)?.as_deref() == Some("Old"),
        "The phone's correction became {:?} again without a question",
        note(&phone)?
    );
    Ok(())
}

fn granola(device: &Device) -> Result<i64> {
    on(device, |db| {
        db.create_custom_food("Granola", 400.0, 9.0, 60.0, 12.0)
    })
}

fn granola_here(device: &Device) -> Result<i64> {
    on(device, |db| {
        let sql = "SELECT id FROM foods WHERE description='Granola'";
        Ok(db.conn.query_row(sql, [], |row| row.get(0))?)
    })
}

fn log(device: &Device, food: i64) -> Result<i64> {
    on(device, |db| {
        db.add_diary_entry(day(), "Lunch", food, 1.0, None, 100.0)
    })
}

/// Every device shows that lunch with the food's name and calories, although
/// the food itself is in nobody's library.
fn has_only_the_meal(devices: &[&Device]) -> Result<()> {
    for device in devices {
        let entries = on(device, |db| db.get_diary_entries(day()))?;
        let shown: Vec<_> = entries
            .iter()
            .map(|e| (&*e.food_name, e.calories))
            .collect();
        ensure!(shown == [("Granola", Some(400.0))], "{shown:?}");
        ensure!(on(device, |db| Ok(db.search_foods("Granola", 5)))?.is_empty());
    }
    Ok(())
}

/// A food and a meal that uses it are both in question. The answers keep the
/// meal here, and the server's side for the food, which is gone there.
#[test]
fn a_kept_meal_keeps_its_food() -> Result<()> {
    let server = Server::start()?;
    let (mut laptop, phone) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Hello"))?;
    reviewed(&laptop, None)?;
    let own = granola(&laptop)?;
    log(&laptop, own)?;
    let backup = backup(&laptop)?;
    ensure!(automatic(&laptop)?.applied);
    ensure!(reviewed(&phone, None)?.applied);
    let theirs = granola_here(&phone)?;
    on(&phone, |db| {
        db.delete_diary_entry(db.get_diary_entries(day())?[0].id)?;
        db.delete_custom_food(theirs)
    })?;
    ensure!(reviewed(&phone, None)?.applied);
    laptop.restore(&backup)?;
    let asked = automatic(&laptop)?.conflicts;
    let kinds: Vec<_> = asked.iter().filter_map(|k| k.split('/').next()).collect();
    ensure!(kinds == ["entry", "food"], "{asked:?}");
    let answers = asked.iter().map(|key| {
        let side = match key.starts_with("food/") {
            true => Resolution::Remote,
            false => Resolution::Local,
        };
        (key.clone(), side)
    });
    ensure!(reviewed(&laptop, Some(Choices::Each(answers.collect())))?.applied);
    ensure!(automatic(&phone)?.applied);
    has_only_the_meal(&[&laptop, &phone])
}

/// The laptop learns from a lost reply that somebody had removed a food, after
/// its own person logged a meal with it.
#[test]
fn a_meal_keeps_a_food_that_an_unconfirmed_upload_removed() -> Result<()> {
    let server = Server::start()?;
    let (laptop, phone) = (paired(&server)?, paired(&server)?);
    let own = granola(&laptop)?;
    reviewed(&laptop, None)?;
    reviewed(&phone, None)?;
    let theirs = granola_here(&phone)?;
    on(&phone, |db| db.delete_custom_food(theirs))?;
    ensure!(reviewed(&phone, None)?.applied);
    on(&laptop, |db| db.save_note(day(), "Hello"))?;
    server.arm(0, Some(Fault::Lost), None);
    ensure!(reviewed(&laptop, None).is_err());
    server.arm(1, None, None);
    log(&laptop, own)?;
    let report = automatic(&laptop)?;
    ensure!(report.conflicts.is_empty(), "{:?}", report.conflicts);
    ensure!(report.applied || reviewed(&laptop, None)?.applied);
    ensure!(automatic(&phone)?.applied);
    has_only_the_meal(&[&laptop, &phone])
}

/// A template in a restored backup is gone on the server, and the person made
/// it the default since. One answer must cover both.
#[test]
fn a_template_in_question_takes_its_default_along() -> Result<()> {
    for side in [Resolution::Remote, Resolution::Local] {
        let server = Server::start()?;
        let (mut laptop, phone) = (paired(&server)?, paired(&server)?);
        on(&laptop, |db| db.save_note(day(), "Hello"))?;
        reviewed(&laptop, None)?;
        eat(&laptop, "Lunch")?;
        on(&laptop, |db| {
            let made = json!([{"date":day().to_string(),"name":"Usual","meal":"Lunch"}]);
            crate::desktop::dispatch(db, "kitchenTemplate", made).map(drop)
        })?;
        let backup = backup(&laptop)?;
        ensure!(automatic(&laptop)?.applied);
        ensure!(reviewed(&phone, None)?.applied);
        on(&phone, |db| {
            db.delete_day_template(db.list_day_templates()?[0].id)
        })?;
        ensure!(reviewed(&phone, None)?.applied);
        laptop.restore(&backup)?;
        on(&laptop, |db| {
            db.set_default_day_template(Some(db.list_day_templates()?[0].id))
        })?;
        let asked = automatic(&laptop)?.conflicts;
        ensure!(
            asked.len() == 2 && asked[0] == "default" && asked[1].starts_with("template/"),
            "{asked:?}"
        );
        ensure!(reviewed(&laptop, Some(Choices::All(side)))?.applied);
        ensure!(automatic(&phone)?.applied);
        let kept = usize::from(side == Resolution::Local);
        for device in [&laptop, &phone] {
            on(device, |db| {
                ensure!(db.list_day_templates()?.len() == kept);
                ensure!(db.default_day_template()?.is_some() == (kept == 1));
                Ok(())
            })?;
        }
    }
    Ok(())
}

/// The laptop learns from a lost reply that a template is gone, after its own
/// person made it the default. Or that it is the default now, after its own
/// person deleted it. Either way, one answer must cover both.
#[test]
fn a_default_never_outlives_its_template_after_a_lost_reply() -> Result<()> {
    let delete = |db: &Database| db.delete_day_template(db.list_day_templates()?[0].id);
    let choose = |db: &Database| {
        let id = db.list_day_templates()?[0].id;
        db.set_default_day_template(Some(id))
    };
    for (chosen, side) in [
        (true, Resolution::Local),
        (true, Resolution::Remote),
        (false, Resolution::Local),
        (false, Resolution::Remote),
    ] {
        let server = Server::start()?;
        let (laptop, phone) = (paired(&server)?, paired(&server)?);
        eat(&laptop, "Lunch")?;
        on(&laptop, |db| {
            let made = json!([{"date":day().to_string(),"name":"Usual","meal":"Lunch"}]);
            crate::desktop::dispatch(db, "kitchenTemplate", made).map(drop)
        })?;
        reviewed(&laptop, None)?;
        reviewed(&phone, None)?;
        on(&phone, |db| if chosen { delete(db) } else { choose(db) })?;
        ensure!(reviewed(&phone, None)?.applied);
        on(&laptop, |db| db.save_note(day(), "Hello"))?;
        server.arm(0, Some(Fault::Lost), None);
        ensure!(reviewed(&laptop, None).is_err());
        server.arm(1, None, None);
        on(&laptop, |db| if chosen { choose(db) } else { delete(db) })?;
        let asked = automatic(&laptop)?.conflicts;
        ensure!(
            asked.len() == 2 && asked[0] == "default" && asked[1].starts_with("template/"),
            "{asked:?}"
        );
        ensure!(reviewed(&laptop, Some(Choices::All(side)))?.applied);
        ensure!(automatic(&phone)?.applied || reviewed(&phone, None)?.applied);
        let kept = chosen == (side == Resolution::Local);
        for device in [&laptop, &phone] {
            on(device, |db| {
                ensure!(db.list_day_templates()?.len() == usize::from(kept));
                ensure!(db.default_day_template()?.is_some() == kept);
                Ok(())
            })?;
            let report = automatic(device)?;
            ensure!(report.applied && report.uploaded + report.downloaded == 0);
        }
    }
    Ok(())
}

/// A person uses a template by hand and empties that day, or takes the
/// template back. Only a day that nobody touched is filled by itself, also
/// after a sync.
#[test]
fn a_day_emptied_after_a_template_by_hand_stays_empty() -> Result<()> {
    let today = chrono::Local::now().date_naive();
    let tomorrow = today.succ_opt().context("date")?;
    for (undone, synced) in [(false, false), (true, false), (false, true), (true, true)] {
        let server = Server::start()?;
        let laptop = paired(&server)?;
        let template = on(&laptop, |db| {
            db.add_diary_entry(day(), "Lunch", 1, 1.0, None, 100.0)?;
            let template = db.save_day_as_template(day(), "Usual")?;
            db.set_default_day_template(Some(template))?;
            Ok(template)
        })?;
        reviewed(&laptop, None)?;
        let by_hand = json!([{"date": today, "id": template, "replace": false}]);
        on(&laptop, |db| {
            dispatch(db, "kitchenApply", by_hand).map(drop)
        })?;
        let foods = || on(&laptop, |db| Ok(db.day_counts(today)?.foods));
        ensure!(foods()? == 1);
        // The app can't take back what another connection has synced.
        if synced && !undone {
            ensure!(automatic(&laptop)?.applied);
        }
        on(&laptop, |db| {
            if undone {
                dispatch(db, "transferUndo", json!([])).map(drop)
            } else {
                db.clear_day(today, None).map(drop)
            }
        })?;
        ensure!(foods()? == 0);
        if synced {
            ensure!(reviewed(&laptop, None)?.applied);
        }
        let filled = |day| on(&laptop, |db| db.apply_default_for_client_day(day));
        ensure!(filled(today)?.is_none(), "{undone} {synced}: filled again");
        ensure!(filled(tomorrow)? == Some(1), "Nothing is filled by itself");
    }
    Ok(())
}

/// The laptop sends a new food, but the reply is lost. The phone logs a meal
/// with it. Then both people take it out of their library.
#[test]
fn this_device_for_everything_is_accepted() -> Result<()> {
    let server = Server::start()?;
    let (laptop, phone) = (paired(&server)?, paired(&server)?);
    on(&laptop, |db| db.save_note(day(), "Hello"))?;
    reviewed(&laptop, None)?;
    reviewed(&phone, None)?;
    let own = granola(&laptop)?;
    server.arm(0, Some(Fault::Lost), None);
    ensure!(automatic(&laptop).is_err());
    server.arm(1, None, None);
    ensure!(automatic(&phone)?.applied);
    let theirs = granola_here(&phone)?;
    log(&phone, theirs)?;
    on(&phone, |db| db.delete_custom_food(theirs))?;
    ensure!(automatic(&phone)?.applied);
    on(&laptop, |db| db.delete_custom_food(own))?;
    let asked = automatic(&laptop)?.conflicts;
    ensure!(asked.len() == 1 && asked[0].starts_with("food/"));
    ensure!(reviewed(&laptop, Some(Choices::All(Resolution::Local)))?.applied);
    ensure!(automatic(&phone)?.applied);
    has_only_the_meal(&[&laptop, &phone])
}

/// Three devices each add a meal to the same day while they are apart, and
/// log a food in it. Once they shared that day's diary before, once not.
#[test]
fn a_meal_added_on_each_device_stays_with_its_food() -> Result<()> {
    for shared in [true, false] {
        let server = Server::start()?;
        let devices = [paired(&server)?, paired(&server)?, paired(&server)?];
        if shared {
            eat(&devices[0], "Lunch")?;
            for device in &devices {
                ensure!(reviewed(device, None)?.applied);
            }
        }
        for (device, name) in devices.iter().zip(["Tea", "Brunch", "Supper"]) {
            ensure!(on(device, |db| db.add_daily_meal(day(), name))?);
            eat(device, name)?;
        }
        for device in devices.iter().chain(&devices) {
            let report = reviewed(device, None)?;
            ensure!(report.applied, "Asks about {:?}", report.conflicts);
        }
        for device in &devices {
            let names = on(device, |db| db.get_daily_meals(day()))?;
            let mut eaten = meals(device)?;
            eaten.retain(|meal| meal != "Lunch");
            eaten.sort();
            ensure!(names[4..] == ["Brunch", "Supper", "Tea"] && eaten == names[4..]);
        }
    }
    Ok(())
}

/// Two devices fill the same day from a template, by themselves or by hand,
/// and each adds a meal to it before the next sync.
#[test]
fn a_template_on_both_devices_leaves_room_for_their_own_meals() -> Result<()> {
    let today = chrono::Local::now().date_naive();
    for by_hand in [false, true] {
        let server = Server::start()?;
        let devices = [paired(&server)?, paired(&server)?];
        for name in ["Breakfast", "Tea"] {
            eat(&devices[0], name)?;
        }
        on(&devices[0], |db| {
            let template = db.save_day_as_template(day(), "Usual")?;
            db.set_default_day_template(Some(template))
        })?;
        for (device, name) in devices.iter().zip(["Pie", "Bun"]) {
            ensure!(reviewed(device, None)?.applied);
            on(device, |db| {
                let template = db.list_day_templates()?[0].id;
                if by_hand {
                    let request = json!([{"date": today, "id": template, "replace": false}]);
                    dispatch(db, "kitchenApply", request)?;
                } else {
                    ensure!(db.apply_default_for_client_day(today)?.is_some());
                }
                ensure!(db.add_daily_meal(today, name)?);
                db.add_diary_entry(today, name, 1, 1.0, None, 100.0)
            })?;
        }
        for device in devices.iter().chain(&devices) {
            let report = reviewed(device, None)?;
            ensure!(report.applied, "Asks about {:?}", report.conflicts);
        }
        for device in &devices {
            let (mut names, entries) = on(device, |db| {
                Ok((db.get_daily_meals(today)?, db.get_diary_entries(today)?))
            })?;
            let times = if by_hand { 2 } else { 1 };
            for (name, count) in [("Breakfast", times), ("Tea", times), ("Pie", 1), ("Bun", 1)] {
                let eaten = entries.iter().filter(|entry| entry.meal == name);
                ensure!(eaten.count() == count, "{name} in {names:?}");
            }
            names.sort();
            let all = [
                "Breakfast",
                "Bun",
                "Dinner",
                "Lunch",
                "Pie",
                "Snacks",
                "Tea",
            ];
            ensure!(names == all, "{names:?}");
        }
    }
    Ok(())
}

/// The laptop had a meal in its last sync and takes it out. Then the server is
/// put back to last night's snapshot, which still has it. If the laptop only
/// adds a meal, there is nothing to ask.
#[test]
fn a_meal_taken_out_before_a_restore_is_still_a_question() -> Result<()> {
    for (out, same) in [(false, true), (true, true), (false, false), (true, false)] {
        let server = Server::start()?;
        let (laptop, desktop) = (paired(&server)?, paired(&server)?);
        on(&laptop, |db| db.add_daily_meal(day(), "Tea").map(drop))?;
        reviewed(&laptop, None)?;
        reviewed(&desktop, None)?;
        let snapshot = server.backup()?;
        on(&laptop, |db| db.save_note(day(), "Newer note"))?;
        ensure!(automatic(&laptop)?.applied);
        on(&laptop, |db| {
            if out {
                db.remove_daily_meal(day(), "Tea")?;
            }
            db.add_daily_meal(day(), "Pie").map(drop)
        })?;
        on(&desktop, |db| db.add_daily_meal(day(), "Bun").map(drop))?;
        if same {
            server.roll_back(&snapshot)?;
        } else {
            server.restore(&snapshot)?;
            for device in [&laptop, &desktop] {
                let dir = device.dir.path();
                connection::disconnect(dir)?;
                connection::connect_with_token(dir, &server.url, &server.pair()?)?;
            }
        }
        reviewed(&desktop, None)?;
        let asked = reviewed(&laptop, None)?.conflicts;
        let layout = format!("layout/{}", day());
        ensure!(asked.contains(&layout) == out, "{out}, {same}: {asked:?}");
    }
    Ok(())
}

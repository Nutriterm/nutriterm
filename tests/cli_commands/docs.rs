//! The commands people copy from the guides must work as printed.
use crate::support::{run, Diary};
use std::path::Path;
use std::sync::OnceLock;

const GUIDES: &[&str] = &[
    "README.md",
    "TERMINAL.md",
    "docs/assistants.md",
    "docs/import.md",
    "docs/logging.md",
    "docs/migrate.md",
    "docs/self-hosting.md",
    "docs/tui-sync.md",
    "self-host/README.md",
    "desktop/README.md",
    "web/README.md",
];

/// A diary with the bundled foods and what the examples refer to.
fn everyday() -> Diary {
    static FIRST: OnceLock<Diary> = OnceLock::new();
    let first = FIRST.get_or_init(|| {
        let diary = Diary::empty();
        diary.ok(&["search", "strawberries"]);
        diary.ok(&[
            "custom-food",
            "create",
            "Oat drink",
            "--kcal",
            "45",
            "--protein",
            "1",
            "--carbs",
            "7",
            "--fat",
            "1.5",
            "--barcode",
            "036000291452",
        ]);
        diary.ok(&["recipe", "create", "Porridge", "--ingredient=-1:200"]);
        diary.ok(&["log", "--id=-1"]);
        diary
    });
    let copy = first.copy();
    std::fs::write(copy.root().join("laptop.token"), "ab".repeat(32)).unwrap();
    std::fs::write(
        copy.root().join("restore.toml"),
        format!("data_dir = {:?}\n", copy.path()),
    )
    .unwrap();
    std::fs::write(
        copy.root().join("blossom.toml"),
        "[theme]\npreset = \"catppuccin\"\n",
    )
    .unwrap();
    copy
}

/// The folder the import examples read, in the format each one names.
fn export(diary: &Diary, example: &str) {
    let folder = diary.root().join("export");
    std::fs::create_dir(&folder).unwrap();
    if example.contains("--source csv") {
        std::fs::write(
            folder.join("diary.csv"),
            "date,meal,food,grams,calories\n2026-05-10,Lunch,Soup,250,120\n",
        )
        .unwrap();
        return;
    }
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/imports/mfp/minimal");
    for file in std::fs::read_dir(sample).unwrap() {
        let file = file.unwrap();
        if file.path().extension().is_some_and(|kind| kind == "csv") {
            std::fs::copy(file.path(), folder.join(file.file_name())).unwrap();
        }
    }
}

/// Words as a shell splits them. The guides use plain double quotes only.
fn words(text: &str, home: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut quoted = false;
    for c in text.replace("$HOME", home).chars() {
        match c {
            '"' => quoted = !quoted,
            ' ' if !quoted => words.push(String::new()),
            c => words.last_mut().unwrap().push(c),
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

fn examples() -> Vec<(String, String)> {
    let mut found = Vec::new();
    for guide in GUIDES {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(guide);
        let text = std::fs::read_to_string(&path).unwrap();
        let mut fenced = false;
        for line in text.lines() {
            if line.starts_with("```") {
                fenced = !fenced;
            } else if fenced {
                if line.starts_with("nutriterm ") {
                    found.push(((*guide).to_owned(), line.to_owned()));
                }
            } else {
                let code = line.split('`').skip(1).step_by(2);
                found.extend(
                    code.filter(|code| code.starts_with("nutriterm "))
                        .map(|code| ((*guide).to_owned(), code.to_owned())),
                );
            }
        }
    }
    found
}

#[test]
fn printed_commands_work() {
    let examples = examples();
    assert!(examples.len() > 40, "found only {}", examples.len());
    let mut wrong = String::new();
    for (guide, example) in examples {
        let diary = everyday();
        export(&diary, &example);
        let root = diary.root().to_str().unwrap();
        let id = match example.as_str() {
            text if text.contains("recipe") => "-2",
            text if text.contains("--id") => "-1",
            _ => "1",
        };
        let args: Vec<String> = words(&example, root)
            .into_iter()
            .skip(1)
            .map(|word| {
                let word = word.replace("/path/to", root).replace("NEW-FOLDER", "new");
                match word.as_str() {
                    "ID" => id.to_owned(),
                    "--id=ID" => format!("--id={id}"),
                    _ => word,
                }
            })
            .collect();
        // Interactive, or in need of a server or a download.
        let waits = args.is_empty()
            || args[0] == "--theme"
            || args[0] == "--config" && args.len() == 2
            || args[0] == "download"
            || args[0] == "import"
            || args[0] == "sync" && ["preview", "apply", "now"].contains(&args[1].as_str());
        if waits {
            // The name and every option still have to exist.
            let path = args
                .iter()
                .take_while(|arg| !arg.starts_with('-') && arg.is_ascii());
            let path: Vec<&String> = path.take(if args[0] == "sync" { 2 } else { 1 }).collect();
            let help = run(diary.command().args(path).arg("--help"));
            let missing: Vec<_> = args
                .iter()
                .filter(|arg| arg.starts_with("--") && !help.stdout.contains(arg.as_str()))
                .collect();
            if help.code != Some(0) || !missing.is_empty() {
                wrong += &format!("\n{guide}: {example}: {missing:?} {}", help.stderr);
            }
            continue;
        }
        // The app would have made the backup of that day.
        if args[0] == "restore" && args.len() == 3 {
            let copies = diary.path().join("automatic-backups");
            std::fs::create_dir(&copies).unwrap();
            diary.ok(&["backup", copies.join(&args[1]).to_str().unwrap()]);
        }
        let out = diary.run(&args);
        if out.code != Some(0) {
            wrong += &format!("\n{guide}: {example}: {}", out.stderr);
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn the_apps_own_hints_work() {
    let diary = everyday();
    let error = diary.fails(&["log"]);
    let hint = error.split("Example: ").nth(1).unwrap().trim();
    assert!(hint.starts_with("nutriterm log"), "{hint}");
    diary.ok(&words(hint, "")[1..]);
    diary.ok(&["activity", "Walk", "--kcal", "90"]);
    let list = diary.ok(&["list"]);
    let hint = list.rsplit('`').nth(1).unwrap();
    assert!(hint.starts_with("nutriterm delete"), "{hint}");
    diary.ok(&words(&hint.replace("<id>", "1"), "")[1..]);
}

/// The versions of the shells here decide which scripts can be tried.
#[cfg(unix)]
#[test]
fn completion_scripts_load() {
    let diary = Diary::empty();
    for (shell, check) in [
        ("bash", &["-n"][..]),
        ("zsh", &["-n"]),
        ("fish", &["--no-execute"]),
    ] {
        let script = diary.root().join(shell);
        std::fs::write(&script, diary.ok(&["completions", shell])).unwrap();
        let Ok(out) = std::process::Command::new(shell)
            .args(check)
            .arg(&script)
            .output()
        else {
            continue;
        };
        assert!(
            out.status.success(),
            "{shell}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    assert!(!diary.path().exists(), "a script needs no diary");
}

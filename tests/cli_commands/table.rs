//! One case per command path. `commands::every_command_has_a_case` fails when
//! the program offers a command or an option that isn't exercised here.
use crate::support::Diary;

pub struct Case {
    pub path: &'static str,
    /// Arguments after the path, for an ordinary result on the sample diary.
    pub run: &'static [&'static str],
    /// Part of the printed text, or of the error for a case that must fail.
    pub text: &'static str,
    /// Names and types in the JSON result. Changing one can break a script.
    pub json: &'static str,
    /// Changes the diary.
    pub writes: bool,
    /// The ordinary result here is a refusal, because it needs a server.
    pub fails: bool,
    /// Whether the same arguments also succeed on a new, empty diary.
    pub empty: bool,
    /// Needs the bundled foods, which the sample diary leaves out.
    pub catalog: bool,
    /// Other combinations of options that must work.
    pub also: &'static [&'static [&'static str]],
    /// Bad input and missing records. Each must fail and write nothing.
    pub bad: &'static [&'static [&'static str]],
}

const CASE: Case = Case {
    path: "",
    run: &[],
    text: "",
    json: "",
    writes: false,
    fails: false,
    empty: true,
    catalog: false,
    also: &[],
    bad: &[],
};

const D: &str = crate::support::DAY;
const NEXT: &str = "2031-03-11";

/// Fills in the paths a case needs. `{new}` doesn't exist yet.
pub fn args(diary: &Diary, path: &str, rest: &[&str]) -> Vec<String> {
    let root = diary.root();
    path.split(' ')
        .chain(rest.iter().copied())
        .map(|arg| {
            let file = |name: &str| root.join(name).to_str().unwrap().to_owned();
            if arg.contains("{export}") {
                let folder = root.join("export");
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(
                    folder.join("diary.csv"),
                    "date,meal,food,grams,calories\n2031-04-01,Lunch,Crème brûlée,120,340\n",
                )
                .unwrap();
            }
            if arg.contains("{key}") {
                std::fs::write(root.join("laptop.token"), "ab".repeat(32)).unwrap();
            }
            arg.replace("{new}", &file("new"))
                .replace("{export}", &file("export"))
                .replace("{key}", &file("laptop.token"))
                .replace("{root}", root.to_str().unwrap())
        })
        .collect()
}

pub const CASES: &[Case] = &[
    // The transfers themselves need a server. See sync.rs.
    Case {
        path: "sync connect",
        run: &["--server", "https://diary.example", "--token-file", "{key}"],
        text: "Self-hosted · https://diary.example",
        json: "{connected:bool,server:text}",
        bad: &[
            &[],
            &["--server", "https://diary.example"],
            &["--server", "https://diary.example", "--token-file", "{new}"],
            &["--server", "http://diary.example", "--token-file", "{key}"],
            &["--server", "ftp://diary.example", "--token-file", "{key}"],
            &["--server", "https://diary.example", "--token-file", "{root}"],
        ],
        // Without a scheme, an address on the internet gets HTTPS.
        also: &[&["--server", "diary.example", "--token-file", "{key}"]],
        ..CASE
    },
    Case {
        path: "sync status",
        text: "Standalone",
        json: "{connected:bool,server:null}",
        bad: &[&["extra"]],
        ..CASE
    },
    Case {
        path: "sync disconnect",
        text: "Standalone",
        json: "{connected:bool,server:null}",
        ..CASE
    },
    Case {
        path: "sync portable",
        text: "This diary uses no foods from optional catalogs.",
        json: "{applied:bool,entries:int,foods:[],ingredients:int,template_items:int}",
        also: &[&["--apply"]],
        ..CASE
    },
    Case {
        path: "sync preview",
        text: "Standalone mode",
        fails: true,
        bad: &[
            &[],
            &["--prefer", "local"],
            &["--prefer", "remote"],
            &["--prefer", "neither"],
        ],
        ..CASE
    },
    Case {
        path: "sync apply",
        run: &["--preview", "0", "--prefer", "remote", "--confirm-removals"],
        text: "Standalone mode",
        fails: true,
        bad: &[&[], &["--preview", "0"]],
        ..CASE
    },
    Case {
        path: "sync now",
        text: "Standalone mode",
        fails: true,
        ..CASE
    },
    Case {
        path: "log",
        run: &["strawberries raw", "--grams", "150", "--meal", "breakfast", "--date", D],
        text: "Logged: Strawberries, raw (150g) → Breakfast on 2031-03-10\n  48 kcal  1.0g P  11.6g C  0.4g F",
        json: "{calories:num,carbs:num,date:text,fat:num,food_id:int,food_name:text,gram_weight:num,id:int,meal:text,ok:bool,other_matches:[],protein:num,serving_qty:num,serving_unit:null}",
        writes: true,
        also: &[
            &["--id=-1", "--qty", "1.5"],
            &["--id", "100001", "--meal", "Second supper", "--date", D],
            &["--id=-2"],
            &["4006381333931", "--online", "--date", D],
        ],
        bad: &[
            &[],
            &["no such food anywhere"],
            &["no such food anywhere", "--online"],
            &["4006381333931"],
            &["--id", "424242"],
            // Partial, or raw and cooked alike. Guessing would log the wrong food.
            &["rice"],
            &["straw"],
            &["--id=-1", "--qty", "0"],
            &["--id=-1", "--qty=-1"],
            &["--id=-1", "--qty", "many"],
            &["--id=-1", "--grams", "inf"],
            &["--id=-1", "--grams", "0"],
            &["--id=-1", "--qty", "1e300", "--grams", "NaN"],
            &["--id=-1", "--qty", "1e308"],
            &["--id=-1", "--date", "tomorrow"],
            &["--id=-1", "--meal", "bad\u{7}bell"],
        ],
        ..CASE
    },
    Case {
        path: "search",
        run: &["strawberries"],
        text: "#100001     Strawberries, raw",
        json: "{packaged:[],query:text,results:[{brand:null,calories_per_100g:num,calories_per_serving:null,default_portion_g:num,default_portion_label:null,description:text,food_id:int,gtin:null,source:text}]}",
        also: &[
            &["rice", "--limit", "1"],
            &["rice", "--online"],
            &["zzzz"], &["日本"], &["\"%_*'"]],
        bad: &[
            &[],
            &[""],
            &[" "],
            &["rice", "--limit", "0"],
            &["rice", "--limit", "-1"],
            &["rice", "--limit", "few"],
            &["?!", "--online"],
        ],
        ..CASE
    },
    Case {
        path: "list",
        run: &["--date", D],
        text: "Diary for 2031-03-10:",
        json: "{activities:[{id:int,included:bool,kcal:int,name:text,sort_order:int}],date:text,entries:[{calories:null|num,carbs:null|num,fat:null|num,food_id:int,food_name:text,gram_weight:num,id:int,meal:text,protein:null|num,serving_qty:num,serving_unit:null|text,sort_order:int}]}",
        also: &[&[]],
        bad: &[&["--date", "2031-02-30"], &["2031-03-10"]],
        ..CASE
    },
    Case {
        path: "delete",
        run: &["3"],
        text: "Deleted entry #3: Strawberries, raw on 2031-03-10.",
        json: "{date:text,food_name:text,id:int,kind:text,ok:bool}",
        writes: true,
        empty: false,
        also: &[&["1", "--activity"]],
        bad: &[&[], &["99"], &["99", "--activity"], &["1.5"], &["three"]],
        ..CASE
    },
    Case {
        path: "edit",
        run: &["3", "--qty", "3"],
        text: "Updated entry #3: 3 × 456.0g (was 1.5 × 228.0g)",
        json: "{gram_weight:num,id:int,ok:bool,previous:{gram_weight:num,serving_qty:num},serving_qty:num}",
        writes: true,
        empty: false,
        also: &[&["1", "--grams", "120.5"], &["1", "--grams", "90", "--qty", "2"]],
        bad: &[
            &["3"],
            &["99", "--qty", "2"],
            &["3", "--qty", "0"],
            &["3", "--grams=-5"],
            &["3", "--qty", "1e308"],
        ],
        ..CASE
    },
    Case {
        path: "move",
        run: &["3", "--meal", "dinner"],
        text: "Moved entry #3 from Lunch to Dinner.",
        json: "{id:int,meal:text,ok:bool,previous_meal:text}",
        writes: true,
        empty: false,
        also: &[&["3", "--meal", "SECOND SUPPER"], &["3", "--meal", "Elevenses"]],
        bad: &[&["3"], &["99", "--meal", "Dinner"], &["3", "--meal", "bad\u{7}bell"]],
        ..CASE
    },
    Case {
        path: "duplicate",
        run: &["1"],
        text: "Duplicated entry #1 → #4 (Breakfast on 2031-03-10).",
        json: "{date:text,duplicated_from:int,id:int,meal:text,ok:bool}",
        writes: true,
        empty: false,
        bad: &[&[], &["99"]],
        ..CASE
    },
    Case {
        path: "reorder",
        run: &["2", "--up"],
        text: "Moved entry #2 up (swapped with #1).",
        json: "{direction:text,id:int,ok:bool,swapped_with:int}",
        writes: true,
        empty: false,
        also: &[&["1", "--down"]],
        bad: &[
            &["1"],
            &["1", "--up"],
            &["2", "--down"],
            &["1", "--up", "--down"],
            &["99", "--up"],
        ],
        ..CASE
    },
    Case {
        path: "weight",
        run: &["80.4", "--date", NEXT, "--note", "nach dem Lauf 🏃"],
        text: "Logged weight: 80.4 kg on 2031-03-11",
        json: "{date:text,note:text,ok:bool,weight_kg:num}",
        writes: true,
        also: &[&["80"]],
        bad: &[
            &[],
            &["0"],
            &["501"],
            &["1,500"],
            &["--", "-1"],
            &["heavy"],
            &["NaN"],
            &["80", "--date", "now"],
        ],
        ..CASE
    },
    Case {
        path: "bodyfat",
        run: &["19.5", "--date", NEXT, "--note", "caliper"],
        text: "Logged body fat: 19.5% on 2031-03-11",
        json: "{body_fat_pct:num,date:text,note:text,ok:bool}",
        writes: true,
        also: &[&["19"]],
        bad: &[&[], &["0"], &["101"], &["inf"], &["20", "--date", "2031-3"]],
        ..CASE
    },
    Case {
        path: "water",
        run: &["250", "--date", D],
        text: "Added 250ml water on 2031-03-10. Total today: 1000ml.",
        json: "{added_ml:int,date:text,ok:bool,total_ml:int}",
        writes: true,
        also: &[&["--undo", "--date", D]],
        bad: &[
            &[],
            &["0"],
            &["--", "-250"],
            &["250.5"],
            &["250", "--undo"],
            &["--undo", "--date", NEXT],
            &["20001"],
            &["99999999999"],
        ],
        ..CASE
    },
    Case {
        path: "sleep",
        run: &["7.5", "--date", NEXT],
        text: "Logged sleep: 7.5h on 2031-03-11",
        json: "{date:text,hours:num,ok:bool}",
        writes: true,
        also: &[&["0"]],
        bad: &[&[], &["24.5"], &["--", "-1"], &["7h"], &["7", "--date", ""]],
        ..CASE
    },
    Case {
        path: "note",
        run: &["Ünï\n\"quoted\" 🍜", "--date", NEXT],
        text: "Saved note for 2031-03-11.",
        json: "{cleared:bool,date:text,note:text,ok:bool}",
        writes: true,
        also: &[&["", "--date", D], &["today"]],
        bad: &[&[], &["bad\u{7}bell"], &["x", "--date", "2031-13-01"]],
        ..CASE
    },
    Case {
        path: "activity",
        run: &["Schwimmen 🏊", "--kcal", "220", "--date", D, "--excluded"],
        text: "Logged activity #2: Schwimmen 🏊 (220 kcal, excluded) on 2031-03-10",
        json: "{date:text,id:int,included:bool,kcal:int,name:text,ok:bool}",
        writes: true,
        also: &[&["Run", "--kcal", "0"]],
        bad: &[
            &["Run"],
            &["Run", "--kcal=-1"],
            &["Run", "--kcal", "1.5"],
            &["", "--kcal", "10"],
            &["Run", "--kcal", "10", "--date", "x"],
        ],
        ..CASE
    },
    Case {
        path: "summary",
        run: &["--date", D],
        text: "Calories:  229 kcal (2/3 entries)",
        json: "{activities:[{id:int,included:bool,kcal:int,name:text}],date:text,entries:[{calories:null|num,carbs:null|num,fat:null|num,food_id:int,food_name:text,gram_weight:num,id:int,meal:text,protein:null|num}],food_entries:int,note:text,reported_entries:{calories:int,carbs:int,fat:int,fiber:int,protein:int},sleep_hours:num,totals:{calories:num,carbs:num,fat:num,fiber:null,protein:num},water_ml:int,weight_kg:num}",
        also: &[&[], &["--today"], &["--week"], &["--month"]],
        bad: &[&["--date", "03/10/2031"]],
        ..CASE
    },
    Case {
        path: "backup",
        run: &["{new}"],
        text: "Saved diary to ",
        json: "{ok:bool,path:text}",
        bad: &[&[], &["{root}"], &["{new}/missing/parent"]],
        ..CASE
    },
    // See safety.rs for a diary that has some.
    Case {
        path: "restore",
        text: "No automatic backups in ",
        json: "{backups:[]}",
        bad: &[
            &[D],
            &[D, "{new}"],
            &["{root}", "{new}"],
            &["{new}", "{root}"],
        ],
        ..CASE
    },
    Case {
        path: "legal",
        text: "not medical advice",
        json: "{disclaimer:text}",
        ..CASE
    },
    Case {
        path: "export",
        run: &["--from", D, "--to", D],
        text: "date,meal,food,grams,calories,protein,carbs,fat\n2031-03-10,Breakfast,\"Sopa \"\"de ajo\"\", 日本 🍜\",300,156.0,4.5,18.0,6.0\n2031-03-10,Breakfast,Mystery,40,,,,\n",
        json: "{entries:[{calories:null|num,carbs:null|num,date:text,fat:null|num,food:text,food_id:int,grams:num,id:int,meal:text,protein:null|num}],from:text,to:text}",
        also: &[&["--csv"], &["--json"], &[]],
        bad: &[
            &["--from", NEXT, "--to", D],
            &["--from", "last week"],
            &["--to", "2031-02-29"],
            &["--from", D],
        ],
        ..CASE
    },
    Case {
        path: "import",
        run: &["{root}", "--source", "sr-legacy"],
        text: "SR Legacy is already installed.",
        json: "{already_installed:bool,ok:bool,source:text}",
        bad: &[
            &[],
            &["{new}", "--source", "branded"],
            &["{new}", "--source", "fndds"],
            &["{new}", "--source", "off"],
            &["{new}", "--source", "dsld"],
            &["{root}", "--source", "usda"],
        ],
        ..CASE
    },
    Case {
        path: "download",
        // Branded foods and DSLD always go online.
        run: &["sr-legacy"],
        text: "SR Legacy is already installed.",
        catalog: true,
        json: "{already_installed:bool,ok:bool,source:text}",
        bad: &[&[], &["usda"]],
        ..CASE
    },
    Case {
        path: "sources",
        text: "sr_legacy    USDA SR Legacy                        3 foods",
        json: "{sources:[{code:text,count:int,name:text}]}",
        ..CASE
    },
    Case {
        path: "nutrients",
        run: &["--date", D],
        text: "Energy ",
        json: "{date:text,food_entries:int,nutrients:[{alias:text,amount:num,nutrient_id:int,nutrient_name:text,partial:bool,rda_override:null|num,reported_entries:int,ul_override:null,unit:text}],unreported_nutrient_ids:[int]}",
        also: &[&[]],
        bad: &[&["--date", "x"]],
        ..CASE
    },
    Case {
        path: "food",
        run: &["-1"],
        text: "Food #-1: Sopa \"de ajo\", 日本 🍜",
        json: "{category:null,description:text,id:int,is_custom:bool,is_recipe:bool,nutrients_per_100g:[{alias:text,amount:num,nutrient_id:int,nutrient_name:text,unit:text}],nutrients_per_serving:null,portions:[{description:text,gram_weight:num}]}",
        empty: false,
        also: &[&["100001"], &["--", "-2"], &["-3"]],
        bad: &[&[], &["424242"], &["-99"], &["soup"]],
        ..CASE
    },
    Case {
        path: "trends",
        run: &["weight", "--days", "7"],
        text: "Trend: weight (last 7 days)",
        json: "{days:int,metric:text,points:[]}",
        also: &[
            &["calories"],
            &["Protein"],
            &["carbs"],
            &["fat"],
            &["water", "--days", "1"],
            &["sleep", "--days", "0"],
        ],
        bad: &[
            &[],
            &["steps"],
            &["weight", "--days", "-1"],
            &["weight", "--days", "4294967295"],
        ],
        ..CASE
    },
    Case {
        path: "activity-edit",
        run: &["1", "--name", "Radtour 🚲", "--kcal", "280", "--exclude"],
        text: "Updated activity #1: \"Radtour 🚲\" · 280 kcal · excluded",
        json: "{id:int,included:bool,kcal:int,name:text,ok:bool}",
        writes: true,
        empty: false,
        also: &[&["1", "--include", "--kcal", "5"]],
        bad: &[
            &["1"],
            &["99", "--kcal", "5"],
            &["1", "--kcal=-5"],
            &["1", "--include", "--exclude"],
            &["1", "--name", " "],
        ],
        ..CASE
    },
    Case {
        path: "day clone-previous",
        run: &["--date", NEXT],
        text: "Cloned 3 food entries and 1 activities from 2031-03-10 to 2031-03-11.",
        json: "{activities:int,copied:int,from:text,ok:bool,to:text}",
        writes: true,
        also: &[&["--date", NEXT, "--replace"], &[]],
        bad: &[&["--date", "x"]],
        ..CASE
    },
    Case {
        path: "day copy-to-today",
        run: &[D],
        text: "Copied 3 entries and 1 activities from 2031-03-10 to today (",
        json: "{activities:int,copied:int,from:text,ok:bool,to:text}",
        writes: true,
        bad: &[&[], &["yesterday"]],
        ..CASE
    },
    Case {
        path: "day copy",
        run: &[D, NEXT],
        text: "Copied 3 entries and 1 activities from 2031-03-10 to 2031-03-11.",
        json: "{activities:int,copied:int,from:text,ok:bool,to:text}",
        writes: true,
        bad: &[&[D], &[D, D], &["x", D], &[D, "x"]],
        ..CASE
    },
    Case {
        path: "day clear",
        run: &["--date", D],
        text: "Cleared 3 food entries and 1 activities on 2031-03-10.",
        json: "{cleared_activities:int,cleared_entries:int,date:text,ok:bool}",
        writes: true,
        also: &[&[]],
        bad: &[&["--date", "all"], &[D]],
        ..CASE
    },
    Case {
        path: "template save",
        run: &["Noche 🌙", "--date", D],
        text: "Saved template #2 'Noche 🌙' from 2031-03-10 (3 entries).",
        json: "{entries:int,from:text,id:int,name:text,ok:bool}",
        writes: true,
        empty: false,
        bad: &[&[], &["Empty day", "--date", NEXT], &["", "--date", D], &["x", "--date", "x"]],
        ..CASE
    },
    Case {
        path: "template list",
        text: "  1  day   Übliche Woche              3 entries",
        json: "{ok:bool,templates:[{entries:int,id:int,is_default:bool,kind:text,name:text}]}",
        ..CASE
    },
    Case {
        path: "template apply",
        run: &["1", "--date", NEXT],
        text: "Applied template #1 to 2031-03-11 (3 entries).",
        json: "{applied:int,date:text,id:int,ok:bool,replaced:bool}",
        writes: true,
        empty: false,
        also: &[&["1", "--date", D, "--replace"], &["1"]],
        bad: &[&[], &["99"], &["1", "--date", "x"]],
        ..CASE
    },
    Case {
        path: "template delete",
        run: &["1"],
        text: "Deleted template #1.",
        json: "{id:int,ok:bool}",
        writes: true,
        empty: false,
        bad: &[&[], &["99"]],
        ..CASE
    },
    Case {
        path: "template default",
        run: &["1"],
        text: "Template #1 now applies to new days.",
        json: "{default:int,ok:bool}",
        writes: true,
        empty: false,
        also: &[&["--clear"]],
        bad: &[&[], &["99"]],
        ..CASE
    },
    Case {
        path: "meals list",
        run: &["--date", D],
        text: "Meals on 2031-03-10:\n  1. Breakfast\n  2. Lunch\n  3. Dinner\n  4. Snacks\n  5. Second supper",
        json: "{date:text,meals:[text]}",
        also: &[&[]],
        bad: &[&["--date", "x"]],
        ..CASE
    },
    Case {
        path: "meals add",
        run: &["Elevenses", "--date", D],
        text: "Added meal \"Elevenses\" on 2031-03-10.",
        json: "{added:bool,date:text,name:text,ok:bool}",
        writes: true,
        also: &[&["Tea"], &["Lunch", "--date", D]],
        bad: &[&[], &[""], &["bad\u{7}bell"], &["x", "--date", "x"]],
        ..CASE
    },
    Case {
        path: "meals rename",
        run: &["Lunch", "Mittag", "--date", D],
        text: "Renamed \"Lunch\" to \"Mittag\" on 2031-03-10.",
        json: "{date:text,from:text,ok:bool,to:text}",
        writes: true,
        bad: &[
            &["Lunch"],
            &["Nonesuch", "Mittag", "--date", D],
            &["Lunch", "Dinner", "--date", D],
            &["Lunch", "", "--date", D],
        ],
        ..CASE
    },
    Case {
        path: "meals remove",
        run: &["Second supper", "--date", D],
        text: "Removed meal \"Second supper\" from 2031-03-10.",
        json: "{date:text,ok:bool,removed:text}",
        writes: true,
        empty: false,
        bad: &[&[], &["Nonesuch", "--date", D], &["Lunch", "--date", D]],
        ..CASE
    },
    Case {
        path: "meals reorder",
        run: &["Second supper, Dinner,Lunch,Breakfast,Snacks", "--date", D],
        text: "Reordered meals on 2031-03-10: Second supper, Dinner, Lunch, Breakfast, Snacks",
        json: "{date:text,ok:bool,order:[text]}",
        writes: true,
        empty: false,
        also: &[&[
            "--meal", "Dinner", "--meal", "Lunch", "--meal", "Breakfast", "--meal", "Snacks",
            "--meal", "Second supper", "--date", D,
        ]],
        bad: &[
            &[],
            &[","],
            &["Lunch,Dinner", "--date", D],
            &["--meal", "Lunch", "--date", D],
            &["Lunch", "--meal", "Dinner", "--date", D],
        ],
        ..CASE
    },
    Case {
        path: "custom-food create",
        run: &[
            "Käsebrot 🧀",
            "--kcal",
            "250",
            "--protein",
            "9.5",
            "--carbs",
            "30",
            "--fat",
            "0",
            "--fiber",
            "2",
            "--sugar",
            "1",
            "--sodium",
            "400",
            "--serving-name",
            "slice",
            "--serving-grams",
            "60",
            "--barcode",
            "036000291452",
        ],
        text: "Created custom food #-4: Käsebrot 🧀 (250 kcal, 9.5/30.0/0.0 g P/C/F per 100g)",
        json: "{carbs:num,fat:num,id:int,kcal:num,name:text,ok:bool,protein:num}",
        writes: true,
        bad: &[
            &["Toast"],
            &["Toast", "--kcal=-1", "--protein", "1", "--carbs", "1", "--fat", "1"],
            &["", "--kcal", "1", "--protein", "1", "--carbs", "1", "--fat", "1"],
            &[
                "Toast", "--kcal", "1", "--protein", "1", "--carbs", "1", "--fat", "1", "--barcode",
                "123",
            ],
            &[
                "Toast", "--kcal", "1", "--protein", "1", "--carbs", "1", "--fat", "1",
                "--serving-grams", "0",
            ],
        ],
        ..CASE
    },
    Case {
        path: "custom-food delete",
        run: &["-1"],
        text: "Deleted custom food #-1.",
        json: "{deleted:bool,id:int,ok:bool}",
        writes: true,
        empty: false,
        bad: &[&[], &["-99"], &["100001"], &["-3"]],
        ..CASE
    },
    Case {
        path: "recipe create",
        run: &[
            "Arroz con sopa",
            "--servings",
            "2.5",
            "--ingredient",
            "100003:150",
            "--ingredient",
            "-1:100",
        ],
        text: "Created recipe #-4: Arroz con sopa — 2 ingredients, 2.5 servings.",
        json: "{id:int,ingredients:[{food_id:int,gram_weight:num}],name:text,ok:bool,servings:num}",
        writes: true,
        empty: false,
        bad: &[
            &["Nothing"],
            &["Bad", "--ingredient", "100003"],
            &["Bad", "--ingredient", "rice:100"],
            &["Bad", "--ingredient", "100003:lots"],
            &["Bad", "--ingredient", "100003:0"],
            &["Bad", "--ingredient", "424242:10"],
            &["Bad", "--ingredient", "-1:10", "--ingredient", "-1:20"],
            &["Bad", "--ingredient", "-1:10", "--servings", "0"],
        ],
        ..CASE
    },
    Case {
        path: "recipe delete",
        run: &["-3"],
        text: "Retired recipe #-3. Existing entries were kept.",
        json: "{deleted:bool,id:int,ok:bool}",
        writes: true,
        empty: false,
        bad: &[&[], &["-1"], &["-99"], &["100001"]],
        ..CASE
    },
    Case {
        path: "info",
        text: concat!("nutriterm ", env!("CARGO_PKG_VERSION")),
        json: "{config_path:text,data_dir:text,food_count:int,sources:[{code:text,count:int,name:text}],version:text}",
        ..CASE
    },
    Case {
        path: "schema",
        text: "\"nutrient_id\": 1008",
        json: "{activity_levels:[{description:text,key:text,label:text,multiplier:num}],meals:[text],nutrients:[{alias:null|text,name:text,nutrient_id:int,unit:text}],nutrition_modes:[text],trend_metrics:[text]}",
        ..CASE
    },
    Case {
        // The script itself, even with --json.
        path: "completions",
        run: &["bash"],
        text: "_nutriterm()",
        also: &[&["zsh"], &["fish"], &["powershell"], &["elvish"]],
        bad: &[&[], &["cmd"]],
        ..CASE
    },
    Case {
        // Nothing asks it anything here. `assistant.rs` does.
        path: "mcp",
        also: &[&["--read-only"]],
        bad: &[&["get_day"]],
        ..CASE
    },
    Case {
        path: "profile show",
        text: "Macros (P/C/F):         30% / 40% / 30%",
        json: "{activity_level:null,additional_activity_kcal:null,age:null,calorie_target:null,height_cm:null,macros:{carbs_pct:int,fat_pct:int,protein_pct:int},nutrition_mode:text,sex:null,tef_enabled:bool,weight_goal_kg_per_week:null,weight_kg:null}",
        ..CASE
    },
    Case {
        path: "profile set",
        run: &[
            "--age",
            "41",
            "--sex",
            "Female",
            "--height-cm",
            "170.5",
            "--activity",
            "light",
            "--weight-goal",
            "-0.5",
            "--nutrition-mode",
            "targets",
            "--protein-pct",
            "25",
            "--carbs-pct",
            "45",
            "--fat-pct",
            "30",
            "--additional-activity-kcal",
            "-120",
            "--tef",
        ],
        text: "Profile saved.",
        json: "{activity_level:text,additional_activity_kcal:num,age:int,calorie_target:null,height_cm:num,macros:{carbs_pct:int,fat_pct:int,protein_pct:int},nutrition_mode:text,sex:text,tef_enabled:bool,weight_goal_kg_per_week:num,weight_kg:null}",
        writes: true,
        also: &[&["--calorie-target", "2100"], &["--calorie-target", "0", "--no-tef"]],
        bad: &[
            &[],
            &["--age", "0"],
            &["--age", "151"],
            &["--sex", "x"],
            &["--height-cm", "20"],
            &["--activity", "extreme"],
            &["--activity", "light", "--calorie-target", "2000"],
            &["--weight-goal", "3"],
            &["--calorie-target", "-1"],
            &["--nutrition-mode", "keto"],
            &["--protein-pct", "50"],
            &["--protein-pct", "120", "--carbs-pct", "-50", "--fat-pct", "30"],
            &["--tef", "--no-tef"],
            &["--additional-activity-kcal", "NaN"],
        ],
        ..CASE
    },
    Case {
        path: "settings list",
        text: "water_target_ml                  2250",
        json: "{settings:{recipe_servings/-3:text,template_kind/1:text,water_target_ml:text}}",
        ..CASE
    },
    Case {
        path: "settings get",
        run: &["water_target_ml"],
        text: "2250\n",
        json: "{key:text,value:text}",
        empty: false,
        bad: &[&[], &["nonesuch"]],
        ..CASE
    },
    Case {
        path: "settings set",
        run: &["color", "grün"],
        text: "Set color = grün",
        json: "{key:text,ok:bool,value:text}",
        writes: true,
        bad: &[&["color"], &["water_target_ml", "0"], &["water_target_ml", "lots"]],
        ..CASE
    },
    Case {
        path: "settings delete",
        run: &["water_target_ml"],
        text: "Deleted water_target_ml.",
        json: "{deleted:bool,key:text,ok:bool}",
        writes: true,
        bad: &[&[]],
        ..CASE
    },
    Case {
        path: "targets show",
        text: "1003                90.00          —",
        json: "{targets:[{alias:null|text,nutrient_id:int,rda:num,ul:null}]}",
        ..CASE
    },
    Case {
        path: "targets set",
        run: &["1093", "--rda", "1500", "--ul", "2300"],
        text: "Set target for nutrient 1093 (rda 1500, ul 2300)",
        json: "{nutrient_id:int,ok:bool,rda:num,ul:num}",
        writes: true,
        also: &[&["-2", "--rda", "2500"], &["1003", "--ul", "200"]],
        bad: &[
            &[],
            &["424242", "--rda", "10"],
            &["1093"],
            &["1093", "--rda", "-1"],
            &["1093", "--rda", "100001"],
            &["1008", "--rda", "2000"],
            &["-2", "--rda", "2500.5"],
            &["-2", "--rda", "2500", "--ul", "3000"],
        ],
        ..CASE
    },
    Case {
        path: "targets reset",
        run: &["1003"],
        text: "Reset target for nutrient 1003.",
        json: "{nutrient_id:int,ok:bool,reset:bool}",
        writes: true,
        also: &[&["--all"]],
        bad: &[&[], &["protein"]],
        ..CASE
    },
    Case {
        path: "import-data",
        run: &["{export}", "--source", "csv"],
        text: "Diary entries               1        1        0        0",
        json: "{batch_id:text,counts:{activity_entries:int,body_fat_log:int,custom_foods:int,daily_meals:int,daily_notes:int,diary_entries:int,weight_log:int},differing_skipped:int,dry_run:bool,files_processed:[text],files_skipped:[],kept:{activity_entries:int,body_fat_log:int,custom_foods:int,daily_meals:int,daily_notes:int,diary_entries:int,weight_log:int},legacy_batches:[],parsed:{activity_entries:int,body_fat_log:int,custom_foods:int,daily_meals:int,daily_notes:int,diary_entries:int,weight_log:int},replaced:{activity_entries:int,body_fat_log:int,custom_foods:int,daily_meals:int,daily_notes:int,diary_entries:int,weight_log:int},source:text,unknown_headers:[],warnings:[],weight_unit:null}",
        writes: true,
        also: &[
            &["{export}", "--source", "csv", "--dry-run"],
            &["{export}", "--source", "csv", "--mode", "append"],
            &["{export}", "--source", "csv", "--weight-unit", "kg"],
        ],
        bad: &[
            &[],
            &["{new}"],
            &["{root}"],
            &["{export}", "--source", "fitbit"],
            &["{export}", "--source", "csv", "--mode", "merge"],
            &["{export}", "--source", "csv", "--mode", "replace"],
        ],
        ..CASE
    },
];

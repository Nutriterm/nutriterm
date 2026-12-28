#!/usr/bin/env python3
"""Check docs/cli.md against a built Nutriterm command.

python3 -B scripts/verify_cli.py target/debug/nutriterm

Each command, argument, option and choice has to match the command's own help.
Then the examples run in order with a new diary in a temporary folder. Nothing
goes online.
"""

import argparse
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import tempfile

GUIDE = Path(__file__).resolve().parents[1] / "docs/cli.md"
FLAG = re.compile(r"(?<![\w-])(?:--[a-z][a-z-]*|-[a-zA-Z])\b")
# Tables that hold one command's options, by the heading of their first column.
OPTION_TABLES = {
    "Option": "",
    "Log Option": "log",
    "Import Option": "import-data",
    "Custom Food Option": "custom-food create",
    "Profile Option": "profile set",
}


def tables(guide):
    """Each command's rows, and the names in the table of food sources."""
    rows = {"": ""}
    sources = set()
    heading = None
    for line in guide.splitlines():
        if not line.startswith("| "):
            heading = None
            continue
        cell = line.split("|")[1].strip()
        if heading is None:
            heading = cell
        elif cell == "---":
            continue
        elif heading == "Command":
            name = re.match(r"`([a-z][a-z-]*(?: [a-z][a-z-]*)*)", cell)[1]
            if name in rows:
                raise SystemExit(f"{name} has two rows")
            rows[name] = line
        elif heading == "Source":
            sources |= set(re.findall(r"`([^`]+)`", cell))
        elif heading in OPTION_TABLES:
            rows[OPTION_TABLES[heading]] += "\n" + line
    return rows, sources


def section(text, heading):
    text = text.partition(f"\n{heading}:\n")[2]
    return re.split(r"(?m)^\S", text, maxsplit=1)[0]


def read_help(run):
    """The options, arguments and choices of every command that does something."""
    found = {}

    def visit(path):
        text = run(*path, "--help").stdout
        options = section(text, "Options")
        flags = set(re.findall(r"(?m)^ +(?:-\w, )?(--[a-z][a-z-]*)", options))
        flags |= set(re.findall(r"(?m)^ +(-\w), --", options))
        choices = re.findall(r"\[possible values: ([^\]]+)\]", text)
        names = re.findall(r"(?m)^  ([a-z][a-z-]*)", section(text, "Commands"))
        if not names or not path:
            found[" ".join(path)] = {
                "flags": flags,
                "arguments": len(re.findall(r"(?m)^  [<\[][A-Z_]+[>\]]", section(text, "Arguments"))),
                "choices": {item for group in choices for item in group.split(", ")},
            }
        for name in names:
            if name != "help":
                visit((*path, name))

    visit(())
    return found


def listed_choices(run):
    """Values that the help names only in a sentence, from the command itself."""
    def refused(*args):
        error = json.loads(run("--json", *args, check=False).stderr)["error"]
        values = re.split(r"expected|Available", error)[1]
        return set(re.findall(r"[a-z][a-z-]*", values)) - {"one", "of", "or"}

    schema = json.loads(run("schema").stdout)
    levels = {level["key"] for level in schema["activity_levels"]}
    trackers = refused("import-data", "export", "--source", "?")
    modes = refused("import-data", "export", "--source", "csv", "--mode", "?")
    return {
        "profile set": levels | {"custom", *schema["nutrition_modes"]},
        "trends": set(schema["trend_metrics"]),
        "import-data": trackers | modes,
    }, refused("download", "?") | refused("import", ".", "--source", "?")


def check(guide, run):
    """Everything the guide leaves out or makes up, and what was compared."""
    rows, sources = tables(guide)
    help_ = read_help(run)
    everywhere = help_[""]["flags"].intersection(*(known["flags"] for known in help_.values()))
    choices, real_sources = listed_choices(run)
    errors = [f"No row for {name}" for name in help_ if name not in rows]
    errors += [f"No such command: {name}" for name in rows if name not in help_]
    for name in sorted(help_.keys() & rows.keys()):
        known, row = help_[name], rows[name]
        title = name or "nutriterm"
        shown = set(FLAG.findall(row))
        wanted = known["flags"] - (everywhere if name else set())
        errors += [f"{title}: {flag} is missing" for flag in sorted(wanted - shown)]
        errors += [f"{title}: no such option {flag}" for flag in sorted(shown - known["flags"])]
        for value in sorted(known["choices"] | choices.get(name, set())):
            if f"`{value}`" not in row:
                errors.append(f"{title}: `{value}` is missing")
        if name:
            usage = row.split("`")[1].split("--")[0]
            given = len(re.findall(r"\b[A-Z][A-Z_]*\b", usage))
            if given != known["arguments"]:
                errors.append(f"{title}: {given} arguments instead of {known['arguments']}")
    errors += [f"No row for the food source {name}" for name in sorted(real_sources - sources)]
    errors += [f"No such food source: {name}" for name in sorted(sources - real_sources)]
    # Options named in the text between the tables.
    prose = re.sub(r"(?ms)^```.*?^```|^\|.*?$", "", guide)
    real = set().union(*(known["flags"] for known in help_.values()))
    for code in re.findall(r"`([^`\n]+)`", prose):
        name = command(shlex.split(code), help_)
        allowed = help_[name]["flags"] | help_[""]["flags"] if name else real
        if code.startswith("nutriterm ") and not name or set(FLAG.findall(code)) - allowed:
            errors.append(f"No such command or option: {code}")
    return errors, f"{len(help_) - 1} commands and {sum(len(k['flags'] - everywhere) for k in help_.values())} options"


def command(words, names):
    """The command in a line, which options for every command may precede."""
    line = " ".join(words) + " "
    found = [name for name in names if name and re.search(rf"(^|\s){re.escape(name)}\s", line)]
    return max(found, key=len, default="")


def examples(guide):
    blocks = re.findall(r"(?ms)^```sh\n(.*?)^```", guide)
    return [line for block in blocks for line in block.splitlines() if line.startswith("nutriterm ")]


def try_examples(lines, run):
    """Run each as printed, then check that they did what the guide says."""
    if not lines:
        return ["The guide has no examples"]
    errors = []
    for line in lines:
        args = shlex.split(line)[1:]
        if "--online" in args or {"download", "sync", "mcp"} & set(args):
            errors.append(f"{line}\n  can't run here. Describe it in a table instead")
            continue
        done = run(*args, check=False)
        if done.returncode:
            errors.append(f"{line}\n  {done.stderr.strip()}")
        elif args[0] == "--json" and json.loads(done.stdout)["schema_version"] != 1:
            errors.append(f"{line}\n  has another schema_version")
    if errors:
        return errors

    def logged(*args):
        entries = json.loads(run("--json", *args).stdout)["entries"]
        return [(entry["meal"], entry["food_name"], entry["gram_weight"]) for entry in entries]

    strawberries = ("Breakfast", "Strawberries, raw", 200)
    crackers = ("Snacks", "Example crackers", 25)
    for args, expected in {
        ("list",): [strawberries, crackers],
        ("--config", "restored/restore.toml", "list"): [strawberries, crackers],
        ("list", "--date", "2026-05-10"): [],  # The import was only a preview.
    }.items():
        if sorted(logged(*args)) != expected:
            errors.append(f"After the examples, {' '.join(args)} has {logged(*args)}")
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("binary", type=Path)
    parser.add_argument("guide", type=Path, nargs="?", default=GUIDE)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    guide = args.guide.read_text(encoding="utf-8")
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp).resolve()
        (home / "export").mkdir()
        (home / "export/diary.csv").write_text(
            "date,meal,food,grams,calories\n2026-05-10,Lunch,Soup,250,120\n", encoding="utf-8")
        env = dict(HOME=tmp, PATH=os.defpath, NUTRITERM_DATA_DIR=str(home / "diary"))

        def run(*parts, check=True):
            return subprocess.run([binary, *parts], env=env, cwd=home, check=check, timeout=120,
                                  capture_output=True, encoding="utf-8", stdin=subprocess.DEVNULL)

        errors, compared = check(guide, run)
        lines = examples(guide)
        errors += try_examples(lines, run)
    if errors:
        raise SystemExit("\n".join(errors))
    print(f"{args.guide.name} matches {compared}, and {len(lines)} examples work")


if __name__ == "__main__":
    main()

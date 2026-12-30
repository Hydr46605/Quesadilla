"""Check the shipped UI vocabulary without a running bot or credentials."""

import json
import re
from pathlib import Path

HERE = Path(__file__).resolve().parent
APP = HERE.parent / "src" / "app"
TOKEN = re.compile(r"/[a-z]+|\{[a-z_]+\}|\d+|Matador|Discord|Quesadilla|default\b|none\b|q_")


def vocabulary():
    keys = set()
    for path in APP.rglob("*.rs"):
        if "test" in path.stem:
            continue
        source = path.read_text(encoding="utf-8")
        for literal in re.findall(r'\btr\(\s*("(?:[^"\\]|\\.)*")', source):
            keys.add(json.loads(literal))
        # The permission tables supply both strings to tr at runtime.
        if path.name == "roles.rs" or path == APP / "guard" / "verify" / "access.rs":
            keys.update(re.findall(r'Mask::[A-Z_]+,\s*"([^"]+)",', source))
    return keys


def unique(pairs):
    data = dict(pairs)
    if len(data) != len(pairs):
        raise ValueError("Duplicate translation key")
    return data


def tokens(text):
    return sorted(TOKEN.findall(text))


def main():
    keys = vocabulary()
    problems = []
    files = sorted(HERE.glob("*.json"))
    language = (APP / "language.rs").read_text(encoding="utf-8")
    expected = set(re.findall(r'catalog!\("([a-z]+)"\)', language))
    if not expected or not keys:
        raise ValueError("Missing catalog declarations or sources")
    if expected != {path.stem for path in files}:
        raise ValueError("Catalog filenames must match the embedded languages")
    for path in files:
        labels = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique)
        for key in sorted(keys ^ labels.keys()):
            problems.append((path.name, "missing" if key in keys else "obsolete", key))
        for key, value in labels.items():
            if not value.strip() or value.startswith("\n") != key.startswith("\n"):
                problems.append((path.name, "blank or misplaced newline", key))
            if tokens(key) != tokens(value):
                problems.append((path.name, "check tokens", key, value))
    for problem in problems:
        print(*problem, sep=": ")
    if problems:
        raise SystemExit(1)
    print(f"{len(keys)} labels in each of {len(files)} catalogs")


if __name__ == "__main__":
    main()

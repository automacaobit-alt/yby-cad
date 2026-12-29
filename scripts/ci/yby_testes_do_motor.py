#!/usr/bin/env python3
"""Leave only the engine tests a CI job will run, so building them fits in the machine's memory.

usage: yby_testes_do_motor.py <src folder> <regex> [--list]

Building all of the engine's unit tests (over 12,000) exhausts a 16 GB runner, which then drops
out. A test whose full name (`cmd::joints::tests::name`) does not match <regex>, the same one the
job gives nextest, loses its `#[test]`: the compiler still checks it but builds no code for it.
Only for a throwaway checkout: it edits the sources. With --list it edits nothing and prints the
names it would keep.
"""

import re
import sys
from pathlib import Path

MOD = re.compile(r"^(\s*)(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*([;{])")
PATH = re.compile(r'^\s*#\[path\s*=\s*"([^"]+)"\]')
FN = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)")
MACRO = re.compile(r"^(\s*)macro_rules!")


def visit(file, module, folder, keep, plan):
    """Record in `plan` the `#[test]` lines of `file` to drop, then follow its modules."""
    lines = file.read_text(encoding="utf-8").split("\n")
    drop, names = plan.setdefault(file, (set(), []))
    inline = []  # (indent, name) of the `mod x {` blocks around this line
    macro = None  # the indent of the macro_rules! around this line
    path = None
    tests = []
    for number, line in enumerate(lines):
        if macro is not None:
            if line.startswith(macro + "}"):
                macro = None
            continue
        if found := MACRO.match(line):
            macro = found[1]
            continue
        if inline and line.startswith(inline[-1][0] + "}"):
            inline.pop()
            continue
        if found := PATH.match(line):
            path = found[1]
            continue
        if line.strip() == "#[test]":
            tests.append(number)
            continue
        if found := MOD.match(line):
            indent, name, kind = found.groups()
            inner = [part for _, part in inline]
            if kind == "{":
                if "}" not in line:
                    inline.append((indent, name))
            else:
                if path:
                    target = (file.parent if not inner else folder.joinpath(*inner)) / path
                    below = target.parent
                else:
                    base = folder.joinpath(*inner)
                    target = base / f"{name}.rs"
                    below = base / name
                    if not target.exists():
                        target = base / name / "mod.rs"
                if target.exists():
                    visit(target, [*module, *inner, name], below, keep, plan)
            path = None
            continue
        if tests and (found := FN.match(line)):
            name = "::".join([*module, *(part for _, part in inline), found[1]])
            if keep.search(name):
                names.append(name)
            else:
                drop.update(tests)
            tests = []


def main():
    source, keep = Path(sys.argv[1]), re.compile(sys.argv[2])
    plan = {}
    visit(source / "lib.rs", [], source, keep, plan)
    kept = [name for _, names in plan.values() for name in names]
    if "--list" in sys.argv[3:]:
        print("\n".join(sorted(kept)))
        return
    dropped = 0
    for file, (drop, _) in plan.items():
        if drop:
            lines = file.read_text(encoding="utf-8").split("\n")
            for number in drop:
                lines[number] = lines[number].replace("#[test]", "#[allow(dead_code)]")
            file.write_text("\n".join(lines), encoding="utf-8", newline="\n")
            dropped += len(drop)
    print(f"{len(kept)} tests kept, {dropped} left out of the build")
    if not kept:
        sys.exit("no test matches: the names or the expression changed")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
# If a copy of the MPL was not distributed with this file, You can obtain one at
# https://mozilla.org/MPL/2.0/.

# The default design tokens of the library (ELGSPEC-0047.R2): src/view/design-tokens.json is a compact copy of the
# token file of the specification (assets/views/design-tokens.json there), and src/view/default_tokens.inc is the C++
# that builds the default token set from it.
#
#   python3 tools/design-tokens.py                       writes the .inc from the copy
#   python3 tools/design-tokens.py --check               fails if the .inc is not up to date, or if the copy differs
#                                                        from the specification's file, when that is found
#   python3 tools/design-tokens.py --check --spec FILE   the same, with that file (it must exist)
#   python3 tools/design-tokens.py --sync [--spec FILE]  makes the copy from the specification's file, then the .inc
#
# The specification's file is looked for in spec/ (the submodule), where it may not be checked out: then --check says so
# and compares nothing.

import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
COPY = ROOT / "src" / "view" / "design-tokens.json"
GENERATED = ROOT / "src" / "view" / "default_tokens.inc"
SPEC_FILE = ROOT / "spec" / "assets" / "views" / "design-tokens.json"

KINDS = ("colour", "fill", "opacity", "length", "font_size", "font_weight", "shadow")
NAME = re.compile(r"^[a-z0-9_]+(\.[a-z0-9_]+)*$")
COLOUR = re.compile(r"^#[0-9A-Fa-f]{6}$")
SHADOW_FIELDS = ("x", "y", "blur", "color", "opacity")

LICENSE = """// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/."""


class Invalid(Exception):
    pass


def number(value, what):
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise Invalid(f"{what}: not a number: {value!r}")
    return float(value)


def check_colour(value, what):
    if not isinstance(value, str) or not COLOUR.match(value):
        raise Invalid(f"{what}: not a colour #RRGGBB: {value!r}")
    return value.upper()


def check_opacity(value, what):
    value = number(value, what)
    if not 0 <= value <= 1:
        raise Invalid(f"{what}: opacity outside 0 to 1: {value}")
    return value


def check_value(kind, value, what):
    """The value of a token of `kind` in one color scheme, in a form that two files can be compared in."""
    if kind == "colour":
        return check_colour(value, what)
    if kind == "fill":
        if not isinstance(value, list) or not value:
            raise Invalid(f"{what}: a fill needs layers")
        if not all(isinstance(layer, dict) for layer in value):
            raise Invalid(f"{what}: a layer is an object with base and opacity")
        return [(check_colour(layer.get("base"), what), check_opacity(layer.get("opacity"), what)) for layer in value]
    if kind == "opacity":
        return check_opacity(value, what)
    if kind in ("length", "font_size"):
        return number(value, what)
    if kind == "font_weight":
        weight = number(value, what)
        if weight != int(weight) or not 100 <= weight <= 900:
            raise Invalid(f"{what}: a font weight is an integer from 100 to 900: {value}")
        return int(weight)
    raise Invalid(f"{what}: unknown kind {kind!r}")


def parse(document):
    """The tokens of a token file as (name, kind, light, dark) in a comparable form; raises Invalid."""
    seen = set()
    tokens = []
    for token in document.get("tokens", []):
        name = token.get("name")
        what = f"token {name!r}"
        if not isinstance(name, str) or not NAME.match(name):
            raise Invalid(f"{what}: not a name of lowercase letters, digits, _ and .")
        if name.split(".")[0] == "app":
            raise Invalid(f"{what}: the first part app is for tokens of an app")
        if name in seen:
            raise Invalid(f"{what}: twice")
        seen.add(name)
        kind = token.get("kind")
        if kind not in KINDS:
            raise Invalid(f"{what}: unknown kind {kind!r}")
        if kind == "shadow":
            if any(field not in token for field in SHADOW_FIELDS):
                raise Invalid(f"{what}: a shadow has {', '.join(SHADOW_FIELDS)}")
            value = {
                "x": number(token["x"], what), "y": number(token["y"], what), "blur": number(token["blur"], what),
                "color": check_colour(token["color"], what), "opacity": check_opacity(token["opacity"], what),
            }
            tokens.append((name, kind, value, value))
        elif "value" in token and ("light" in token or "dark" in token):
            raise Invalid(f"{what}: value, or light and dark, not both")
        elif "value" in token:
            value = check_value(kind, token["value"], what)
            tokens.append((name, kind, value, value))
        elif "light" in token and "dark" in token:
            tokens.append((name, kind, check_value(kind, token["light"], what), check_value(kind, token["dark"], what)))
        else:
            raise Invalid(f"{what}: it needs value, or light and dark")
    return tokens


def load(path):
    with open(path, encoding="utf-8") as file:
        return json.load(file)


def compact(document):
    """The copy: the version and the tokens, one token a line, without what describes the file."""
    lines = []
    for token in document["tokens"]:
        keep = {key: value for key, value in token.items() if key != "note"}
        lines.append(" " + json.dumps(keep, separators=(", ", ": ")))
    return '{"version": %s, "tokens": [\n%s\n]}\n' % (json.dumps(document.get("version", "")), ",\n".join(lines))


def literal(value):
    text = repr(float(value))
    if text.endswith(".0"):
        text = text[:-1]
    return text + "f"


def rgb(hexcolour):
    return "rgb(0x%s, 0x%s, 0x%s)" % (hexcolour[1:3], hexcolour[3:5], hexcolour[5:7])


def cpp_value(kind, value):
    if kind == "colour":
        return rgb(value)
    if kind == "fill":
        return "{" + ", ".join("{%s, %s}" % (rgb(base), literal(opacity)) for base, opacity in value) + "}"
    if kind in ("opacity", "length", "font_size"):
        return literal(value)
    if kind == "font_weight":
        return str(value)
    return "{%s, %s, %s, %s, %s}" % (literal(value["x"]), literal(value["y"]), literal(value["blur"]),
                                     rgb(value["color"]), literal(value["opacity"]))


def generate(tokens):
    lines = [LICENSE, "",
             "// The default token set, made by tools/design-tokens.py from design-tokens.json: not to be edited.",
             "// Included in the function that fills the builder `b`; `rgb` makes a color from bytes.", ""]
    for name, kind, light, dark in tokens:
        arguments = [cpp_value(kind, light)]
        if dark != light:
            arguments.append(cpp_value(kind, dark))
        lines.append('b.%s("%s", %s);' % (kind, name, ", ".join(arguments)))
    return "\n".join(lines) + "\n"


def main(argv):
    arguments = list(argv)
    mode = "write"
    spec = None
    explicit = False
    while arguments:
        argument = arguments.pop(0)
        if argument == "--check":
            mode = "check"
        elif argument == "--sync":
            mode = "sync"
        elif argument == "--spec" and arguments:
            spec = pathlib.Path(arguments.pop(0))
            explicit = True
        else:
            print(__doc__ or "usage: design-tokens.py [--check | --sync] [--spec FILE]")
            return 2
    spec = spec or SPEC_FILE
    try:
        if mode == "sync":
            if not spec.exists():
                print(f"design-tokens: {spec} not found")
                return 1
            document = load(spec)
            parse(document)
            COPY.write_text(compact(document), encoding="utf-8")
        tokens = parse(load(COPY))
        text = generate(tokens)
        if mode == "check":
            if not GENERATED.exists() or GENERATED.read_text(encoding="utf-8") != text:
                print(f"design-tokens: {GENERATED.relative_to(ROOT)} is not up to date: run python3 tools/design-tokens.py")
                return 1
            if spec.exists():
                if parse(load(spec)) != tokens:
                    print(f"design-tokens: {COPY.relative_to(ROOT)} differs from {spec}: run python3 tools/design-tokens.py --sync")
                    return 1
                print(f"design-tokens: {len(tokens)} tokens, the copy equals {spec}")
            elif explicit:
                print(f"design-tokens: {spec} not found")
                return 1
            else:
                print(f"design-tokens: {len(tokens)} tokens; the specification's file ({spec.relative_to(ROOT)}) is not "
                      "checked out: the copy was not compared with it")
            return 0
        GENERATED.write_text(text, encoding="utf-8")
        print(f"design-tokens: wrote {GENERATED.relative_to(ROOT)}, {len(tokens)} tokens")
        return 0
    except Invalid as error:
        print(f"design-tokens: {error}")
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

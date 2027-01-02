"""Write the licences of the libraries inside the Rust baic program, for the packages that carry it.

    python3 ide/scripts/third_party.py OUT

The list and the texts come from the crates that Cargo.lock names for the systems we build. One file serves
every system, so a package can name a library that only another system's program has.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NAME = "THIRD-PARTY-NOTICES.txt"
TARGETS = (
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-unknown-linux-musl",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-musl",
    "aarch64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "aarch64-pc-windows-msvc",
)
LICENSE_FILE = re.compile(r"(licen[cs]e|copying|copyright|notice|unlicense)", re.IGNORECASE)
RULE = "=" * 80
MIT = """Permission is hereby granted, free of charge, to any person obtaining
a copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be
included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""
# Linked in by the compiler, so Cargo.lock does not name them.
TOOLCHAIN = {
    "musl (some Linux programs)": "Copyright © 2005-2020 Rich Felker, et al.\n\n" + MIT,
    "Rust standard library": "Copyright (c) The Rust Project Contributors\n\n" + MIT,
}


def metadata():
    command = ["cargo", "metadata", "--format-version", "1", "--locked"]
    for target in TARGETS:
        command += ["--filter-platform", target]
    done = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, check=True)
    return json.loads(done.stdout)


def linked(data):
    """The packages from a registry that the program is built from; build and test tools are left out."""
    packages = {package["id"]: package for package in data["packages"]}
    nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
    waiting = [package["id"] for package in data["packages"] if package["name"] == "baic"]
    seen = set()
    while waiting:
        current = waiting.pop()
        if current in seen:
            continue
        seen.add(current)
        for dependency in nodes[current]["deps"]:
            if any(kind["kind"] is None for kind in dependency["dep_kinds"]):
                waiting.append(dependency["pkg"])
    return sorted(
        (packages[i] for i in seen if packages[i]["source"]),
        key=lambda p: (p["name"], p["version"]),
    )


def texts(package):
    folder = Path(package["manifest_path"]).parent
    found = sorted(
        path for path in folder.rglob("*") if path.is_file() and LICENSE_FILE.match(path.name)
    )
    return [
        path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
        for path in found
    ]


def notices(data):
    apache = (ROOT / "LICENSE").read_text(encoding="utf-8").strip()
    packages = linked(data)
    if not packages:
        raise SystemExit("found no libraries: is the baic package still called baic?")
    lines, users = [], {}
    for package in packages:
        name = f"{package['name']} {package['version']}"
        license_name = package["license"] or ""
        found = texts(package)
        if not found:
            # The package ships no text. Apache-2.0 has one text for everybody; MIT needs the author's own.
            if "Apache-2.0" not in license_name:
                raise SystemExit(
                    f"{name} ({license_name or 'no licence named'}) has no licence text; add it by hand"
                )
            found = [apache]
        lines.append(
            f"- {name}: {license_name or 'see its text'}, {package['repository'] or 'crates.io'}"
        )
        for text in found:
            users.setdefault(text, []).append(name)
    for name, text in TOOLCHAIN.items():
        lines.append(f"- {name}: MIT")
        users.setdefault(text, []).append(name)
    parts = [
        "The baic program contains these libraries. Their licences follow the list.",
        "\n".join(lines),
    ]
    parts += [
        f"{RULE}\n{', '.join(dict.fromkeys(names))}\n{RULE}\n\n{text}"
        for text, names in users.items()
    ]
    return "\n\n".join(parts) + "\n"


def write(out):
    out.write_text(notices(metadata()), encoding="utf-8", newline="\n")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    write(Path(sys.argv[1]))

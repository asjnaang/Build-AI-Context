#!/usr/bin/env python3
"""Make one wheel per system: the universal wheel with that system's Rust program in it.

    python3 python/platform_wheels.py dist/build_ai_context-X.Y.Z-py3-none-any.whl ARTIFACTS OUT

ARTIFACTS holds what rust-build.yml uploads: one folder per target, each with a maturin wheel. The program
and the system's wheel tag come from that wheel, the licences of its libraries from the file beside it.
Standard library only.
"""

import base64
import csv
import hashlib
import io
import re
import sys
import zipfile
from pathlib import Path

EXECUTABLE = 0o100755 << 16
NOTICES = "THIRD-PARTY-NOTICES.txt"


def program_of(wheel: Path) -> tuple[str, bytes]:
    with zipfile.ZipFile(wheel) as archive:
        for name in archive.namelist():
            if re.search(r"\.data/scripts/baic(\.exe)?$", name):
                return name.rsplit("/", 1)[1], archive.read(name)
    raise SystemExit(f"{wheel.name} holds no baic program")


def add_program(universal: Path, rust_wheel: Path, out: Path) -> Path:
    tags = rust_wheel.name.removesuffix(".whl").split("-", 2)[2]
    python, abi, platforms = tags.split("-")
    target = out / f"{universal.name.removesuffix('-py3-none-any.whl')}-{tags}.whl"
    name, program = program_of(rust_wheel)
    notices = rust_wheel.with_name(NOTICES)
    if not notices.is_file():
        raise SystemExit(f"{notices} is missing: the program's libraries need their licences")
    with zipfile.ZipFile(universal) as old, zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as new:
        record_name = next(n for n in old.namelist() if n.endswith(".dist-info/RECORD"))
        rows = []

        def add(info: zipfile.ZipInfo, data: bytes) -> None:
            new.writestr(info, data, zipfile.ZIP_DEFLATED)
            digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode()
            rows.append([info.filename, f"sha256={digest}", len(data)])

        for info in old.infolist():
            data = old.read(info)
            if info.filename == record_name:
                continue
            if info.filename.endswith(".dist-info/WHEEL"):
                kept = [
                    line
                    for line in data.decode().splitlines()
                    if line and not line.startswith(("Tag:", "Root-Is-Purelib:"))
                ]
                kept.append("Root-Is-Purelib: false")
                kept += [f"Tag: {python}-{abi}-{platform}" for platform in platforms.split(".")]
                data = ("\n".join(kept) + "\n").encode()
            add(info, data)
        entry = zipfile.ZipInfo(f"build_ai_context/bin/{name}", (1980, 1, 1, 0, 0, 0))
        entry.external_attr = EXECUTABLE
        entry.create_system = 3
        add(entry, program)
        add(zipfile.ZipInfo(f"build_ai_context/bin/{NOTICES}", (1980, 1, 1, 0, 0, 0)), notices.read_bytes())
        text = io.StringIO()
        csv.writer(text, lineterminator="\n").writerows([*rows, [record_name, "", ""]])
        new.writestr(zipfile.ZipInfo(record_name, (1980, 1, 1, 0, 0, 0)), text.getvalue())
    return target


def main() -> int:
    universal, artifacts, out = (Path(arg) for arg in sys.argv[1:4])
    if not universal.name.endswith("-py3-none-any.whl"):
        raise SystemExit("the first argument must be the universal wheel")
    out.mkdir(parents=True, exist_ok=True)
    rust_wheels = sorted(artifacts.rglob("*.whl"))
    if not rust_wheels:
        raise SystemExit(f"no wheels in {artifacts}")
    for rust_wheel in rust_wheels:
        print(add_program(universal, rust_wheel, out).name)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

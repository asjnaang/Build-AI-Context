"""Check an IDE release archive before passing it to a publisher."""

import argparse
import io
import json
import re
import tomllib
import xml.etree.ElementTree as ET
from pathlib import Path, PurePosixPath
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[2]
PRIVATE_PATH = re.compile(rb"(?:/Users/[^/\s]+/|/home/(?:runner/work|[^/\s]+)/(?:[^/\s]+/)*[^\s]+)")
CREDENTIAL = re.compile(rb"-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----\r?\n[A-Za-z0-9+/]{32,}|(?:ghp_|github_pat_)[A-Za-z0-9_]{32,}")
# A phrase of every licence text in use, so that a name alone ("MIT") does not pass.
LICENSE_WORDS = re.compile(
    r"Permission is hereby granted|Permission to use, copy, modify|Apache License.{0,40}Version 2.0"
    r"|Redistribution and use in source and binary forms|free and unencumbered software"
    r"|Permission is granted to anyone to use this software|Mozilla Public License Version 2.0"
)


def inspect(archive):
    for info in archive.infolist():
        if info.is_dir():
            continue
        name = PurePosixPath(info.filename).name
        if name == ".env" or name.startswith(".env.") or name.endswith((".pem", ".p12", ".key")):
            raise ValueError(f"Unexpected credential file in archive: {name}")
        data = archive.read(info)
        if PRIVATE_PATH.search(data) or CREDENTIAL.search(data):
            raise ValueError(f"Unexpected private data in archive member: {name}")
        if name.endswith(".jar"):
            with ZipFile(io.BytesIO(data)) as jar:
                inspect(jar)


def check_license(read, folder):
    """The package has the project's license and notice (vsce renames LICENSE to LICENSE.txt)."""
    texts = {}
    for name in ("LICENSE", "LICENSE.txt", "NOTICE"):
        try:
            texts[name.partition(".")[0]] = read(f"{folder}/{name}").decode()
        except KeyError:
            pass
    license_text, notice = texts.get("LICENSE", ""), texts.get("NOTICE", "")
    if "Apache License" not in license_text or "Copyright" not in notice:
        raise ValueError("The archive lacks the Apache license or the notice")


def needed_libraries(root):
    """Names of the libraries that the Rust program's own manifests ask for, and every (name, version) in Cargo.lock."""
    needed = set()
    for manifest in root.glob("crates/*/Cargo.toml"):
        dependencies = tomllib.loads(manifest.read_text(encoding="utf-8")).get("dependencies", {})
        needed |= {name for name, how in dependencies.items() if "path" not in how}
    lock = tomllib.loads((root / "Cargo.lock").read_text(encoding="utf-8"))
    return needed, {(package["name"], package["version"]) for package in lock["package"]}


def check_notices(text, root=ROOT):
    """Every library is listed, is the one in Cargo.lock, and has the words of a licence."""
    listed = re.findall(r"^- (\S+) (\d\S*): ", text, re.MULTILINE)
    licensed = set()
    _, *parts = re.split(r"^={80}\n(.+)\n={80}\n\n", text, flags=re.MULTILINE)
    for users, licence in zip(parts[::2], parts[1::2], strict=True):
        if LICENSE_WORDS.search(" ".join(licence.split())):
            licensed |= set(users.split(", "))
    needed, locked = needed_libraries(root)
    problems = {
        "not listed": needed - {name for name, _ in listed},
        "not in Cargo.lock": {" ".join(one) for one in set(listed) - locked},
        "no licence text": {" ".join(one) for one in listed} - licensed,
    }
    wrong = [f"{what}: {', '.join(sorted(names))}" for what, names in problems.items() if names]
    if wrong:
        raise ValueError(f"The licences of the engine's libraries are not complete ({'; '.join(wrong)})")


def check_engine_licenses(archive):
    """A package that carries the Rust engine carries the licences of the libraries inside it."""
    for name in archive.namelist():
        if name.endswith("bin/SHA256SUMS"):
            notices = name.replace("SHA256SUMS", "THIRD-PARTY-NOTICES.txt")
            if notices not in archive.namelist():
                raise ValueError("The archive has an engine without the licences of its libraries")
            check_notices(archive.read(notices).decode())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("version")
    args = parser.parse_args()
    with ZipFile(args.archive) as archive:
        inspect(archive)
        check_engine_licenses(archive)
        if args.archive.suffix == ".vsix":
            manifest = json.loads(archive.read("extension/package.json"))
            identity = (manifest["publisher"], manifest["name"], manifest["version"])
            if identity != ("asjnaang", "baic", args.version) or manifest.get("author") != {"name": "Build AI Context"}:
                raise ValueError("Unexpected VS Code identity, version or contact metadata")
            check_license(archive.read, "extension")
        else:
            descriptors = []
            for member in archive.namelist():
                if member.endswith(".jar"):
                    with ZipFile(io.BytesIO(archive.read(member))) as jar:
                        if "META-INF/plugin.xml" in jar.namelist():
                            descriptors.append(ET.fromstring(jar.read("META-INF/plugin.xml")))
                            check_license(jar.read, "META-INF")
            if len(descriptors) != 1:
                raise ValueError("Expected one JetBrains plugin descriptor")
            descriptor = descriptors[0]
            vendor = descriptor.find("vendor")
            if (
                descriptor.findtext("id") != "com.asjnaang.buildaicontext"
                or descriptor.findtext("version") != args.version
                or vendor is None
                or vendor.text != "Build AI Context"
                or vendor.get("email") is not None
            ):
                raise ValueError("Unexpected JetBrains identity, version or contact metadata")


if __name__ == "__main__":
    main()

"""Check an IDE release archive before passing it to a publisher."""

import argparse
import io
import json
import re
import xml.etree.ElementTree as ET
from pathlib import Path, PurePosixPath
from zipfile import ZipFile

PRIVATE_PATH = re.compile(rb"(?:/Users/[^/\s]+/|/home/(?:runner/work|[^/\s]+)/(?:[^/\s]+/)*[^\s]+)")
CREDENTIAL = re.compile(rb"-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----\r?\n[A-Za-z0-9+/]{32,}|(?:ghp_|github_pat_)[A-Za-z0-9_]{32,}")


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


def check_engine_licenses(archive):
    """A package that carries the Rust engine carries the licences of the libraries inside it."""
    for name in archive.namelist():
        if name.endswith("bin/SHA256SUMS"):
            notices = name.replace("SHA256SUMS", "THIRD-PARTY-NOTICES.txt")
            if notices not in archive.namelist() or b"- serde " not in archive.read(notices):
                raise ValueError("The archive has an engine without the licences of its libraries")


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

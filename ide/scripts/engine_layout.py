"""Stage the Rust baic binaries into the plugin packages, and smoke-test a packaged layout.

The plugins carry the engine as ``bin/<key>/baic[.exe]`` with ``bin/SHA256SUMS`` beside it. Before starting it a
plugin checks the SHA-256, copies the binary to a folder named for the plugin version, sets the exec bit (zip
extraction drops it) and starts it from there, so an update never overwrites a running or locked exe.
``bin/THIRD-PARTY-NOTICES.txt`` holds the licences of the libraries inside the engine.
``smoke`` does those steps on a real VSIX or JetBrains zip, then runs the ``baic serve`` handshake.
"""

import argparse
import hashlib
import json
import os
import platform
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path
from zipfile import ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import third_party  # noqa: E402

# bin folder key -> (Rust triple, VS Code target). Alpine VS Code targets reuse the static musl builds.
PLATFORMS = {
    "darwin-arm64": ("aarch64-apple-darwin", "darwin-arm64"),
    "darwin-x64": ("x86_64-apple-darwin", "darwin-x64"),
    "linux-x64": ("x86_64-unknown-linux-musl", "linux-x64"),
    "linux-arm64": ("aarch64-unknown-linux-musl", "linux-arm64"),
    "windows-x64": ("x86_64-pc-windows-msvc", "win32-x64"),
    "windows-arm64": ("aarch64-pc-windows-msvc", "win32-arm64"),
}
PROTOCOL = 1


class LayoutError(Exception):
    pass


def exe_name(key):
    return "baic.exe" if key.startswith("windows-") else "baic"


def host_key():
    system = {"Darwin": "darwin", "Linux": "linux", "Windows": "windows"}.get(platform.system())
    machine = platform.machine().lower()
    arch = {"x86_64": "x64", "amd64": "x64", "arm64": "arm64", "aarch64": "arm64"}.get(machine)
    if system is None or arch is None:
        raise LayoutError(f"baic has no engine for {platform.system()} {platform.machine()}")
    return f"{system}-{arch}"


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def stage(artifacts, dest, keys):
    """Copy ``<artifacts>/baic-<triple>/baic[.exe]`` to ``<dest>/<key>/`` and write ``<dest>/SHA256SUMS``."""
    if dest.exists():
        shutil.rmtree(dest)
    lines = []
    for key in keys:
        triple, _ = PLATFORMS[key]
        name = exe_name(key)
        source = artifacts / f"baic-{triple}" / name
        if not source.is_file():
            raise LayoutError(f"missing build for {key}: {source}")
        target = dest / key / name
        target.parent.mkdir(parents=True)
        shutil.copyfile(source, target)
        target.chmod(0o755)
        lines.append(f"{sha256(target)}  {key}/{name}\n")
    (dest / "SHA256SUMS").write_text("".join(lines), encoding="utf-8")
    notices = artifacts / f"baic-{PLATFORMS[keys[0]][0]}" / third_party.NAME
    if not notices.is_file():
        raise LayoutError(f"missing licences of the engine's libraries: {notices}")
    shutil.copyfile(notices, dest / third_party.NAME)


def find_bin(root):
    found = sorted(path.parent for path in root.rglob("SHA256SUMS") if path.parent.name == "bin")
    if len(found) != 1:
        raise LayoutError(f"expected one bin/SHA256SUMS in the package, found {len(found)}")
    return found[0]


def install(bin_dir, key, versions_root, version):
    """Check the packaged binary and copy it to ``<versions_root>/<version>/<key>/``; return the copy."""
    name = exe_name(key)
    packaged = bin_dir / key / name
    if not packaged.is_file():
        carried = sorted(path.name for path in bin_dir.iterdir() if path.is_dir())
        raise LayoutError(f"this package has no baic engine for {key} (it carries: {', '.join(carried) or 'none'})")
    sums = {}
    for line in (bin_dir / "SHA256SUMS").read_text(encoding="utf-8").splitlines():
        digest, _, member = line.partition("  ")
        sums[member] = digest
    expected = sums.get(f"{key}/{name}")
    if expected is None or sha256(packaged) != expected:
        raise LayoutError(f"the baic engine for {key} does not match its checksum")
    target = versions_root / version / key / name
    if not (target.is_file() and sha256(target) == expected):
        target.parent.mkdir(parents=True, exist_ok=True)
        partial = target.with_name(name + ".partial")
        shutil.copyfile(packaged, partial)
        os.replace(partial, target)
    target.chmod(target.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return target


def _send(stream, message):
    body = json.dumps(message).encode("utf-8")
    stream.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    stream.flush()


def _receive(stream):
    length = None
    while True:
        line = stream.readline()
        if not line:
            raise LayoutError("baic serve closed its output")
        line = line.strip()
        if not line:
            break
        name, _, value = line.partition(b":")
        if name.strip().lower() == b"content-length":
            length = int(value)
    if length is None:
        raise LayoutError("baic serve sent a message without Content-Length")
    return json.loads(stream.read(length))


class Server:
    def __init__(self, binary):
        flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
        self.process = subprocess.Popen(
            [str(binary), "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, creationflags=flags
        )
        self.next_id = 0

    def call(self, method, params=None):
        self.next_id += 1
        message = {"jsonrpc": "2.0", "id": self.next_id, "method": method}
        if params is not None:
            message["params"] = params
        _send(self.process.stdin, message)
        reply = _receive(self.process.stdout)
        if reply.get("id") != self.next_id or "error" in reply:
            raise LayoutError(f"{method} failed: {reply}")
        return reply["result"]

    def initialize(self):
        result = self.call("initialize", {"protocol": PROTOCOL, "client": "layout-smoke"})
        if result.get("protocol") != PROTOCOL:
            raise LayoutError(f"unexpected protocol in {result}")
        return result

    def close(self):
        self.call("shutdown")
        _send(self.process.stdin, {"jsonrpc": "2.0", "method": "exit"})
        code = self.process.wait(timeout=10)
        if code != 0:
            raise LayoutError(f"baic serve exited with {code}")


def smoke(archive, key, version, work):
    """Extract a package, install its engine for ``key`` and run the handshake twice across a version change."""
    extracted = work / "extracted"
    with ZipFile(archive) as package:
        package.extractall(extracted)
    bin_dir = find_bin(extracted)
    packaged = bin_dir / key / exe_name(key)
    if os.name != "nt" and packaged.is_file() and os.access(packaged, os.X_OK):
        raise LayoutError("expected zip extraction to drop the exec bit")
    versions = work / "engines"
    first = install(bin_dir, key, versions, version)
    server = Server(first)
    try:
        engine = server.initialize()["engine"]
        # An update installs beside the running engine instead of over it (a running exe is locked on Windows).
        second = install(bin_dir, key, versions, version + "-next")
        if os.name == "nt":
            try:
                shutil.copyfile(second, first)
            except PermissionError:
                pass
            else:
                raise LayoutError("expected the running engine to be locked on Windows")
        updated = Server(second)
        updated.initialize()
        updated.call("ping")
        updated.close()
        server.call("ping")
    finally:
        if server.process.poll() is None:
            server.close()
    return engine


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    stage_cmd = commands.add_parser("stage", help="copy built binaries into a plugin bin folder")
    stage_cmd.add_argument("artifacts", type=Path)
    stage_cmd.add_argument("dest", type=Path)
    stage_cmd.add_argument("keys", nargs="+", choices=sorted(PLATFORMS))
    smoke_cmd = commands.add_parser("smoke", help="install and start the engine from a VSIX or plugin zip")
    smoke_cmd.add_argument("archive", type=Path)
    smoke_cmd.add_argument("--key", default=None, help="bin folder key (default: this machine)")
    smoke_cmd.add_argument("--version", default="0.0.0-smoke")
    smoke_cmd.add_argument("--expect-missing", action="store_true", help="pass only if the package lacks the key")
    local_cmd = commands.add_parser("stage-host", help="copy this machine's own build into a plugin bin folder")
    local_cmd.add_argument("build", type=Path, help="folder that holds baic, such as target/release")
    local_cmd.add_argument("dest", type=Path)
    commands.add_parser("host-key", help="print the bin folder key for this machine")
    target_cmd = commands.add_parser("vscode-target", help="print the VS Code target for a key")
    target_cmd.add_argument("key", choices=sorted(PLATFORMS))
    args = parser.parse_args(argv)
    try:
        if args.command == "stage":
            stage(args.artifacts, args.dest, args.keys)
        elif args.command == "stage-host":
            key = host_key()
            with tempfile.TemporaryDirectory() as work:
                folder = Path(work) / f"baic-{PLATFORMS[key][0]}"
                folder.mkdir()
                shutil.copy2(args.build / exe_name(key), folder / exe_name(key))
                third_party.write(folder / third_party.NAME)
                stage(Path(work), args.dest, [key])
            print(f"{args.dest}: {key}")
        elif args.command == "host-key":
            print(host_key())
        elif args.command == "vscode-target":
            print(PLATFORMS[args.key][1])
        else:
            key = args.key or host_key()
            with tempfile.TemporaryDirectory() as work:
                try:
                    engine = smoke(args.archive, key, args.version, Path(work))
                except LayoutError as error:
                    if args.expect_missing and "has no baic engine" in str(error):
                        print(f"{args.archive.name}: refused as expected: {error}")
                        return 0
                    raise
                if args.expect_missing:
                    raise LayoutError(f"{args.archive.name} unexpectedly carries an engine for {key}")
                print(f"{args.archive.name}: {key} engine {engine} installed, started and updated")
    except LayoutError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

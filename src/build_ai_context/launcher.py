"""The `baic` command: the Rust engine when this installation has one that starts, else the Python engine.

Wheels for common systems carry the Rust program in `bin/`. Security software may refuse to run it, and a
system without such a wheel gets none, so the Python engine stays complete and takes over.

BAIC_ENGINE=python always uses the Python engine, BAIC_ENGINE=rust never falls back to it.
"""

import os
import subprocess
import sys
from collections.abc import Sequence
from pathlib import Path

# Options only the Python engine has, or answers for the installed package.
PYTHON_OPTIONS = {"--update-headers", "--version"}
RUST_COMMANDS = {"mcp", "serve"}
# The first start of a program can wait for a security scan.
START_SECONDS = 30


def rust_program() -> Path:
    name = "baic.exe" if os.name == "nt" else "baic"
    return Path(__file__).with_name("bin") / name


def why_not(program: Path) -> str | None:
    """Why the program cannot run here, or None when it can."""
    if not program.is_file():
        return "this installation has none"
    try:
        done = subprocess.run(
            [program, "--version"],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=START_SECONDS,
        )
    except subprocess.TimeoutExpired:
        return f"it did not start within {START_SECONDS} seconds"
    except OSError as error:
        return error.strerror or str(error)
    if done.returncode < 0:
        return f"the system stopped it (signal {-done.returncode})"
    if done.returncode:
        return f"it ended with status {done.returncode}"
    return None


def run_rust(program: Path, args: Sequence[str]) -> int:
    if os.name != "nt":
        sys.stdout.flush()
        os.execv(program, [str(program), *args])
    # Windows has no exec that keeps the console, so wait. The program answers Ctrl+C itself.
    process = subprocess.Popen([program, *args])
    while True:
        try:
            return process.wait()
        except KeyboardInterrupt:
            continue


def main() -> int:
    args = sys.argv[1:]
    engine = os.environ.get("BAIC_ENGINE", "").strip().lower()
    rust_only = bool(args) and args[0] in RUST_COMMANDS
    if rust_only or (engine != "python" and not PYTHON_OPTIONS.intersection(args)):
        program = rust_program()
        problem = why_not(program)
        if problem is None:
            try:
                return run_rust(program, args)
            except OSError as error:
                problem = error.strerror or str(error)
        if rust_only or engine == "rust":
            print(f"baic: the Rust engine cannot run: {problem}.", file=sys.stderr)
            return 1
        if program.is_file():
            print(
                f"baic: the Rust engine cannot run: {problem}. Using the Python engine, which is "
                "slower on large folders and lists no UI identifiers. "
                "BAIC_ENGINE=python skips this check.",
                file=sys.stderr,
            )

    from build_ai_context.cli import interactive_main

    return interactive_main()

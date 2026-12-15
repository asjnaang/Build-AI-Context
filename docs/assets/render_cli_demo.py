#!/usr/bin/env python3
"""Draw docs/assets/cli-export.svg from a real `baic` run.

Usage: python3 docs/assets/render_cli_demo.py [PROJECT_DIR]

Runs `baic PROJECT_DIR --non-interactive --categories python` from this checkout's
source, replaces the absolute project path with `.`, and writes the output as a
terminal-style SVG. Rerun it after a CLI output change. Standard library only.
"""
import html
import os
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
OUT = REPO / "docs" / "assets" / "cli-export.svg"
ARGS = [".", "--non-interactive", "--categories", "python"]


def run(project: Path) -> list[str]:
    env = dict(os.environ, PYTHONPATH=str(REPO / "src"), COLUMNS="300")
    code = "import sys; from build_ai_context.cli import interactive_main as m; sys.argv=['baic', *sys.argv[1:]]; m()"
    out = subprocess.run([sys.executable, "-c", code, *ARGS], cwd=project, env=env,
                         capture_output=True, text=True, check=True).stdout
    lines, real = [], str(project.resolve())
    for line in out.splitlines():
        lines.append(line.replace(real, ".").replace("/private" + real, ".").rstrip())
    return ["$ baic " + " ".join(ARGS), *lines]


def svg(lines: list[str]) -> str:
    ch, lh, pad, bar = 8.4, 20, 18, 30
    width = int(pad * 2 + ch * max(len(line) for line in lines))
    height = bar + pad * 2 + lh * len(lines)
    rows = []
    for i, line in enumerate(lines):
        color = "#7ee787" if line.startswith("$") else "#e6edf3"
        if line.startswith("[BAIC]"):
            color = "#8b949e"
        rows.append(f'<text x="{pad}" y="{bar + pad + 14 + i * lh}" fill="{color}">{html.escape(line).replace(" ", "&#160;")}</text>')
    dots = "".join(f'<circle cx="{18 + i * 20}" cy="15" r="6" fill="{c}"/>'
                   for i, c in enumerate(("#ff5f57", "#febc2e", "#28c840")))
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
            f'viewBox="0 0 {width} {height}" role="img" aria-label="Terminal output of a baic export">'
            f'<rect width="100%" height="100%" rx="8" fill="#0d1117"/>{dots}'
            f'<g font-family="ui-monospace,SFMono-Regular,Menlo,Consolas,monospace" font-size="14" '
            f'xml:space="preserve" style="white-space:pre">{"".join(rows)}</g></svg>\n')


if __name__ == "__main__":
    project = Path(sys.argv[1] if len(sys.argv) > 1 else REPO)
    OUT.write_text(svg(run(project)), encoding="utf-8")
    print(OUT.relative_to(REPO))

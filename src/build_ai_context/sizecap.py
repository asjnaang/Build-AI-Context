"""Keep every generated text or JSON output at or under the upload size cap.

An output that fits is written unchanged. A larger one is cut into self-describing
parts: each repeats the header, adds ``part: i/N`` (text) or ``"part": {"index", "count"}``
(JSON), and every part but the last holds between ``MIN_PART_BYTES`` and
``MAX_OUTPUT_BYTES`` bytes of UTF-8.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path
from typing import Any, Dict, List, Optional, Sequence, Tuple

MAX_OUTPUT_BYTES = 19_900_000
MIN_PART_BYTES = 19_700_000
# --no-split: no size limit, so every output stays whole.
NO_LIMIT = sys.maxsize
_PART_DIGITS = 999_999

TextSections = Sequence[Tuple[str, Sequence[str]]]
JsonSections = Sequence[Tuple[str, Sequence[Any]]]


def _nbytes(text: str) -> int:
    return len(text.encode("utf-8"))


def _limits(max_bytes: Optional[int], min_bytes: Optional[int]) -> Tuple[int, int]:
    high = MAX_OUTPUT_BYTES if max_bytes is None else max_bytes
    low = MIN_PART_BYTES if min_bytes is None else min_bytes
    return high, min(low, high)


def render_unsplit(header: Sequence[str], sections: TextSections) -> str:
    """Render header lines, then each section as a blank line, its heading and its blocks."""
    lines: List[str] = list(header)
    for heading, blocks in sections:
        lines.extend(["", heading])
        lines.extend(blocks)
    return "\n".join(lines)


def _split_block(block: str, limit: int) -> List[str]:
    """Cut an oversized multi-line block at line ends, repeating its first line."""
    lines = block.split("\n")
    head = lines[0]
    pieces: List[str] = []
    current = [head]
    size = _nbytes(head)
    for line in lines[1:]:
        cost = _nbytes(line) + 1
        if len(current) > 1 and size + cost > limit:
            pieces.append("\n".join(current))
            current, size = [head], _nbytes(head)
        current.append(line)
        size += cost
    pieces.append("\n".join(current))
    return pieces


def split_text(
    header: Sequence[str],
    sections: TextSections,
    max_bytes: Optional[int] = None,
    min_bytes: Optional[int] = None,
) -> List[str]:
    """Return the output as one string if it fits, else as size-capped parts."""
    high, low = _limits(max_bytes, min_bytes)
    whole = render_unsplit(header, sections)
    if _nbytes(whole) <= high:
        return [whole]

    base = _nbytes("\n".join(header)) + 1 + len(f"part: {_PART_DIGITS}/{_PART_DIGITS}")
    piece_limit = max(1, min(high - base - 64, high - low - 64))
    parts: List[List[Tuple[int, str]]] = []
    current: List[Tuple[int, str]] = []
    size = base
    open_section: Optional[int] = None
    for index, (heading, blocks) in enumerate(sections):
        heading_cost = 2 + _nbytes(heading)
        for block in blocks:
            pieces = _split_block(block, piece_limit) if _nbytes(block) > piece_limit else [block]
            for piece in pieces:
                cost = 1 + _nbytes(piece) + (0 if open_section == index else heading_cost)
                if current and size + cost > high:
                    parts.append(current)
                    current, size, open_section = [], base, None
                    cost = 1 + _nbytes(piece) + heading_cost
                current.append((index, piece))
                size += cost
                open_section = index
    if current or not parts:
        parts.append(current)

    rendered: List[str] = []
    total = len(parts)
    for number, part in enumerate(parts, 1):
        lines = list(header) + [f"part: {number}/{total}"]
        last: Optional[int] = None
        for index, piece in part:
            if index != last:
                lines.extend(["", sections[index][0]])
                last = index
            lines.append(piece)
        rendered.append("\n".join(lines))
    return rendered


def _item_cost(item: Any, indent: int = 4) -> int:
    """Bytes ``item`` adds as one element of an ``indent=2`` JSON list nested ``indent`` deep."""
    text = json.dumps(item, indent=2)
    return len(text) + indent * (text.count("\n") + 1) + 2


def _split_item(item: Any, limit: int) -> List[Any]:
    """Cut a catalog entry with very many symbols into entries for the same path."""
    if not (isinstance(item, dict) and isinstance(item.get("symbols"), list)):
        return [item]
    pieces: List[Any] = []
    symbols: List[Any] = []
    shell = {key: value for key, value in item.items() if key != "symbols"}
    size = _item_cost({**shell, "symbols": []})
    for symbol in item["symbols"]:
        cost = _item_cost(symbol, indent=8)
        if symbols and size + cost > limit:
            pieces.append({**shell, "symbols": symbols})
            symbols, size = [], _item_cost({**shell, "symbols": []})
        symbols.append(symbol)
        size += cost
    pieces.append({**shell, "symbols": symbols})
    return pieces


def split_json(
    header: Dict[str, Any],
    sections: JsonSections,
    max_bytes: Optional[int] = None,
    min_bytes: Optional[int] = None,
) -> List[str]:
    """Return ``json.dumps(indent=2)`` output whole if it fits, else as valid JSON parts."""
    high, low = _limits(max_bytes, min_bytes)
    keys = [key for key, _items in sections]

    def render(head: Dict[str, Any], bodies: Dict[str, List[str]]) -> str:
        # Assemble exactly what json.dumps(indent=2) prints, reusing each item's text once.
        shell = json.dumps({**head, **{key: f"\x00{index}" for index, key in enumerate(keys)}}, indent=2)
        for index, key in enumerate(keys):
            body = bodies.get(key) or []
            value = "[\n" + ",\n".join(body) + "\n  ]" if body else "[]"
            shell = shell.replace(f'"\\u0000{index}"', value, 1)
        return shell + "\n"

    def item_text(item: Any) -> str:
        return "\n".join("    " + line for line in json.dumps(item, indent=2).split("\n"))

    texts = {key: [item_text(item) for item in items] for key, items in sections}
    whole = render(header, texts)
    if len(whole) <= high:
        return [whole]

    reserve = {"index": _PART_DIGITS, "count": _PART_DIGITS}
    base = len(render({**header, "part": reserve}, {})) + 4 * len(keys)
    piece_limit = max(1, min(high - base - 64, high - low - 64))
    parts: List[Dict[str, List[str]]] = []
    current: Dict[str, List[str]] = {}
    size = base
    for key, items in sections:
        for item, text in zip(items, texts[key]):
            pieces = (
                [item_text(piece) for piece in _split_item(item, piece_limit)]
                if len(text) + 2 > piece_limit
                else [text]
            )
            for piece in pieces:
                cost = len(piece) + 2
                if current and size + cost > high:
                    parts.append(current)
                    current, size = {}, base
                current.setdefault(key, []).append(piece)
                size += cost
    if current or not parts:
        parts.append(current)

    total = len(parts)
    return [
        render({**header, "part": {"index": number, "count": total}}, part)
        for number, part in enumerate(parts, 1)
    ]


def part_paths(path: Path, count: int) -> List[Path]:
    """Name parts ``<stem>_part01of03<suffix>``; a single part keeps the original name."""
    if count <= 1:
        return [path]
    width = max(2, len(str(count)))
    return [
        path.with_name(f"{path.stem}_part{index:0{width}d}of{count:0{width}d}{path.suffix}")
        for index in range(1, count + 1)
    ]


def write_parts(path: Path, parts: Sequence[str]) -> List[Path]:
    """Write each part as UTF-8 and return the written paths in order."""
    paths = part_paths(path, len(parts))
    for target, content in zip(paths, parts):
        if target.is_symlink():
            raise ValueError(f"{target} is a link. Remove it and try again.")
        target.write_bytes(content.encode("utf-8"))
    return paths

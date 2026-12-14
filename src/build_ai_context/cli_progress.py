"""Terminal progress for long-running CLI export stages."""

from __future__ import annotations

from collections.abc import Iterator
from contextlib import contextmanager
from time import monotonic

try:
    from rich.progress import BarColumn, Progress, SpinnerColumn, TextColumn, TimeElapsedColumn
except ImportError:  # pragma: no cover - Rich is optional at runtime
    BarColumn = Progress = SpinnerColumn = TextColumn = TimeElapsedColumn = None


class ProgressStage:
    """A live stage whose updates can be determinate or indeterminate."""

    def __init__(self, label: str, progress=None, task_id: int | None = None):
        self.label = label
        self.progress = progress
        self.task_id = task_id
        self.summary = ""

    def describe(self, detail: str) -> None:
        """Update the live description without claiming a measurable total."""
        if self.progress is not None:
            self.progress.update(self.task_id, description=f"{self.label} · {detail}")

    def update(self, completed: int, total: int, detail: str) -> None:
        """Report measured progress; a single item stays indeterminate."""
        display_total = total if total > 1 else None
        display_completed = completed if display_total is not None else 0
        count = f"{completed}/{total}" if total > 1 else ""
        description = " · ".join(part for part in (self.label, count, detail) if part)
        if self.progress is not None:
            self.progress.update(
                self.task_id,
                total=display_total,
                completed=display_completed,
                description=description,
            )

    def complete(self, summary: str = "") -> None:
        """Set the short completion detail shown in the log."""
        self.summary = summary


class ExportProgress:
    """Render live Rich progress on a TTY and concise stage logs elsewhere."""

    def __init__(self, console=None):
        self.console = console

    @contextmanager
    def stage(self, label: str, total: int | None = None) -> Iterator[ProgressStage]:
        started = monotonic()
        live = bool(self.console is not None and self.console.is_terminal and Progress is not None)
        progress = None
        if live:
            progress = Progress(
                SpinnerColumn(),
                TextColumn("{task.description}"),
                BarColumn(),
                TimeElapsedColumn(),
                console=self.console,
                transient=True,
            )
            progress.start()
            task_id = progress.add_task(label, total=total if total and total > 1 else None)
            stage = ProgressStage(label, progress, task_id)
        else:
            print(f"[BAIC] {label}…")
            stage = ProgressStage(label)

        try:
            yield stage
        except BaseException:
            if progress is not None:
                progress.stop()
            elapsed = monotonic() - started
            print(f"[BAIC] {label} stopped after {elapsed:.1f}s")
            raise
        else:
            if progress is not None:
                progress.stop()
            elapsed = monotonic() - started
            summary = f" · {stage.summary}" if stage.summary else ""
            print(f"[BAIC] {label} complete{summary} · {elapsed:.1f}s")

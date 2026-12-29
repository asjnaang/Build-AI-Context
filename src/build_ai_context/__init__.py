"""
build_ai_context - Export source code into AI-friendly text bundles.

This package provides tools to export source code and project files into
AI-friendly bundle text files with a compact manifest for easy AI analysis.
"""

from importlib.metadata import version
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from build_ai_context.exporter import CodeExporter, ExportConfig, ExportResult

__version__ = version("build-ai-context")

__all__ = [
    "CodeExporter",
    "ExportConfig",
    "ExportResult",
    "__version__",
]


def __getattr__(name: str):
    """Load the Python engine on first use: the `baic` command often runs without it."""
    if name in ("CodeExporter", "ExportConfig", "ExportResult"):
        from build_ai_context import exporter

        return getattr(exporter, name)
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")

"""File links are never exported or written through. Cases are shared with both IDE engines."""

import json
from pathlib import Path

from pytest import fixture, raises, skip

from build_ai_context.filetree import generated_files_dir, update_gitignore
from build_ai_context.scanner import resolve_scan_scope, scan_supported_files
from build_ai_context.sizecap import write_parts
from build_ai_context.update_source_file_headers import walk_and_update

CASES = json.loads(
    (Path(__file__).resolve().parents[1] / "ide/testdata/link-cases.json").read_text(encoding="utf-8")
)


def link(path: Path, target: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    try:
        path.symlink_to(target)
    except OSError:
        skip("this system does not allow file links")


@fixture
def workspace(tmp_path):
    root, outside = tmp_path / "project", tmp_path / "outside"
    for base, files in ((root, CASES["files"]), (outside, CASES["outside"])):
        base.mkdir()
        for name, text in files.items():
            (base / name).write_text(text, encoding="utf-8")
    for name, target in CASES["links"].items():
        link(root / name, target.replace("{outside}", str(outside)))
    return root, outside


def test_links_are_not_exported(workspace):
    root, _ = workspace
    for force in ([], CASES["force"]):
        files, skipped = scan_supported_files(root, True, force_ignored_paths=force)
        assert [str(f.rel_path) for f in files] == CASES["exported"]
        assert skipped["symbolic_link"] == CASES["skipped_links"] + CASES["broken_links_the_cli_also_counts"]


def test_linked_gitignore_is_not_written_through(workspace):
    root, outside = workspace
    (root / ".gitignore").unlink()
    link(root / ".gitignore", str(outside / "rules"))
    update_gitignore(root)
    assert (outside / "rules").read_text(encoding="utf-8") == CASES["outside"]["rules"]


def test_naming_a_link_does_not_export_it(workspace):
    root, _ = workspace
    named = ["outside.md", "env.md", str(root / "docs/relative.md"), "folder/private.txt"]
    for force in ([], named):
        files, _ = scan_supported_files(
            root, True, force_ignored_paths=force, only_paths=resolve_scan_scope(named, root)
        )
        assert files == []


def test_a_linked_output_folder_is_refused(workspace):
    root, outside = workspace
    before = sorted(outside.iterdir())
    link(root / ".gen_files", str(outside))
    with raises(ValueError, match="is a link"):
        generated_files_dir(root)
    assert sorted(outside.iterdir()) == before


def test_headers_are_not_written_through_a_link(workspace):
    root, outside = workspace
    (outside / "lib.py").write_text("x = 1\n", encoding="utf-8")
    link(root / "lib.py", str(outside / "lib.py"))
    walk_and_update(root, [], False)
    assert (outside / "lib.py").read_text(encoding="utf-8") == "x = 1\n"


def test_links_with_the_name_of_an_export_are_refused(workspace):
    root, outside = workspace
    before = sorted(outside.iterdir())
    generated = generated_files_dir(root)
    link(generated / "export_1", str(outside))
    link(generated / "export_2/baic_prompt.md", str(outside / "new.md"))
    for name in ("export_1", "export_2"):
        with raises(ValueError, match="link"):
            generated_files_dir(root, name)
    assert generated_files_dir(root, "export_3") == generated / "export_3"
    link(generated / "tree.txt", str(outside / "tree.txt"))
    with raises(ValueError, match="is a link"):
        write_parts(generated / "tree.txt", ["text"])
    assert sorted(outside.iterdir()) == before

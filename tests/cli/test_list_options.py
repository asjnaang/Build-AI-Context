"""Options that take several values: spaces separate them, and commas too, except in keywords."""

import pytest

from build_ai_context.cli import build_parser


@pytest.mark.parametrize(
    ("option", "values", "wanted"),
    [
        ("--categories", ["python,typescript", "web_ui,"], ["python", "typescript", "web_ui"]),
        ("--force-include-formats", [".rs, .sqlite3", "zip"], [".rs", ".sqlite3", "zip"]),
        ("--keywords", ["add(a, b)", "def login"], ["add(a, b)", "def login"]),
    ],
)
def test_values_are_split(option, values, wanted):
    args = build_parser().parse_args([".", option, *values])
    assert getattr(args, option[2:].replace("-", "_")) == wanted


@pytest.mark.parametrize("option", ["--categories", "--force-include-formats"])
def test_a_list_of_nothing_is_an_error(option, capsys):
    with pytest.raises(SystemExit):
        build_parser().parse_args([".", option, ","])
    assert f"argument {option}: no value given" in capsys.readouterr().err

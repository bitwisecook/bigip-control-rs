"""The rules of docs/design/example-comments.md that a program can check."""

from __future__ import annotations

import re
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
HASH = ("#",)
SLASH = ("//", "/*", "*")
MARKS = {
    **dict.fromkeys((".py", ".rb", ".tcl"), HASH),
    **dict.fromkeys(
        (".c", ".cpp", ".go", ".h", ".hpp", ".java", ".js", ".kt", ".mjs", ".mts", ".rs", ".swift", ".ts"),
        SLASH,
    ),
}
LINES_FOR_EACH_COMMENT = 25
LONGEST_SENTENCE = 25
SMALL = 15


def examples() -> list[Path]:
    """Each example in the repository, without the programs that only the lab runs."""
    listed = subprocess.run(
        ["git", "ls-files"], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout.splitlines()
    return [
        path
        for path in map(Path, listed)
        if path.suffix in MARKS
        and {"examples", "Examples", "example"} & set(path.parts)
        and not path.name.startswith("live_")
    ]


def comments(path: Path) -> tuple[int, list[str]]:
    """The number of lines with text, and the text of each comment after the head of the file."""
    marks = MARKS[path.suffix]
    lines = [line.strip() for line in (ROOT / path).read_text().splitlines()]
    blocks: list[list[str]] = []
    follows = False
    for line in lines:
        is_comment = line.startswith(marks)
        if is_comment:
            if not follows:
                blocks.append([])
            blocks[-1].append(re.sub(r"^(#+|//[/!]?|/?\*+/?)\s?", "", line))
        follows = is_comment
    if lines and lines[0].startswith(marks):
        del blocks[0]
    texts = [re.sub(r"```.*?(```|$)", "", " ".join(block)) for block in blocks]
    return sum(map(bool, lines)), texts


@pytest.mark.parametrize("path", examples(), ids=str)
def test_comments_walk_the_reader_through_an_example(path: Path) -> None:
    size, found = comments(path)
    if size > SMALL:
        assert len(found) >= max(1, size // LINES_FOR_EACH_COMMENT), "add a comment before each step"


@pytest.mark.parametrize("path", examples(), ids=str)
def test_comments_use_short_sentences_and_no_contractions(path: Path) -> None:
    _, found = comments(path)
    for text in found:
        assert not re.search(r"\b\w+(n't|'ll|'re|'ve)\b|\b(e\.g|i\.e|etc)\.", text), text
        for sentence in re.split(r"(?<=[.:?!])\s", text):
            assert len(sentence.split()) <= LONGEST_SENTENCE, sentence

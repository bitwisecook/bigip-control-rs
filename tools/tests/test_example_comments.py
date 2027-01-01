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
        (
            ".c",
            ".cpp",
            ".go",
            ".h",
            ".hpp",
            ".java",
            ".js",
            ".kt",
            ".mjs",
            ".mts",
            ".rs",
            ".swift",
            ".ts",
        ),
        SLASH,
    ),
}
LINES_FOR_EACH_COMMENT = 25
LONGEST_SENTENCE = 25
SMALL = 15
SMALL_BLOCK = 8
FENCES = {
    **dict.fromkeys(("python", "ruby", "tcl"), HASH),
    **dict.fromkeys(
        (
            "c",
            "cpp",
            "go",
            "java",
            "javascript",
            "js",
            "kotlin",
            "rust",
            "swift",
            "ts",
            "typescript",
        ),
        SLASH,
    ),
}


def files() -> list[Path]:
    listed = subprocess.run(
        ["git", "ls-files"], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout.splitlines()
    return list(map(Path, listed))


def manuals() -> list[Path]:
    """Each page with guidance for a caller. A design or a review is not one."""
    return [
        path
        for path in files()
        if path.suffix == ".md" and (path.parts[0] != "docs" or path.parts[1] == "guides")
    ]


def examples() -> list[Path]:
    """Each example in the repository, without the programs that only the lab runs."""
    return [
        path
        for path in files()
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
        assert len(found) >= max(1, size // LINES_FOR_EACH_COMMENT), (
            "add a comment before each step"
        )


@pytest.mark.parametrize("path", examples(), ids=str)
def test_comments_use_short_sentences_and_no_contractions(path: Path) -> None:
    _, found = comments(path)
    for text in found:
        assert not re.search(r"\b\w+(n't|'ll|'re|'ve)\b|\b(e\.g|i\.e|etc)\.", text), text
        for sentence in re.split(r"(?<=[.:?!])\s", text):
            assert len(sentence.split()) <= LONGEST_SENTENCE, sentence


@pytest.mark.parametrize("path", manuals(), ids=str)
def test_code_blocks_of_a_manual_have_comments(path: Path) -> None:
    text = (ROOT / path).read_text()
    for block in re.finditer(r"^( *)```(\w+)[^\n]*\n(.*?)^\1```", text, re.DOTALL | re.MULTILINE):
        lines = [line.strip() for line in block[3].splitlines() if line.strip()]
        # A saved configuration is not a program.
        if block[2] not in FENCES or len(lines) <= SMALL_BLOCK or lines[0].startswith("ltm "):
            continue
        marks = (*FENCES[block[2]], '"""')
        assert any(line.startswith(marks) for line in lines), block[3]

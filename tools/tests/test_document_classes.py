# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

from pathlib import Path
import shutil
import subprocess
import sys

import pytest

TOOL = Path(__file__).resolve().parents[1] / "generate-document-classes.py"


@pytest.mark.skipif(not shutil.which("rustfmt"), reason="rustfmt is not installed")
def test_the_rust_types_of_the_document_are_current():
    subprocess.run([sys.executable, TOOL, "--check"], check=True)

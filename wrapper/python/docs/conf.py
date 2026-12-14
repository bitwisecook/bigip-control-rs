# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

project = "BIG-IP Python bindings"
extensions = ["sphinx.ext.autodoc"]

extensions.append("sphinx.ext.autosummary")
autosummary_generate = True

exclude_patterns = ["_templates"]
templates_path = ["_templates"]

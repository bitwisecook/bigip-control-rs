# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

project = "BIG-IP Python bindings"
extensions = ["sphinx.ext.autodoc", "sphinx.ext.autosummary"]
autosummary_generate = True

exclude_patterns = ["_templates"]
templates_path = ["_templates"]

# Link to the shared catalogues locally when this manual is part of the site.
def configure_catalogue_links(app, config):
    root = config.bigip_manual_root
    config.rst_epilog = "\n".join(
        f".. _{name}: {root}{path}" for name, path in {
            "All language manuals": "index.html",
            "Python management guide": "wrapper/rendered/python.html",
            "Adaptor, estate and application walkthrough": "wrapper/rendered/python/layers.html",
            "iControl REST routes": "wrapper/rendered/python-reference/rest/index.html",
            "tmsh topics": "wrapper/rendered/python-reference/tmsh/index.html",
            "Managed object examples": "wrapper/rendered/python-reference/objects/index.html",
            "iRule profiling examples": "wrapper/rendered/python/profiling.html",
        }.items()
    )


def setup(app):
    app.add_config_value("bigip_manual_root", "https://bitwisecook.github.io/bigip-control-rs/", "env")
    app.connect("config-inited", configure_catalogue_links)

# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

project = "BIG-IP Python bindings"
extensions = ["sphinx.ext.autodoc", "sphinx.ext.autosummary"]
autosummary_generate = True

exclude_patterns = ["_templates"]
templates_path = ["_templates"]

# The published site sets bigip_manual_root to a relative path. A separate build links to the web.
def configure_catalogue_links(app, config):
    root = config.bigip_manual_root
    config.rst_epilog = "\n".join(
        f".. _{name}: {root}{path}" for name, path in {
            "All language manuals": "index.html",
            "Python management guide": "bindings/python/docs/index.html",
            "Adaptor, estate and application walkthrough": "bindings/python/docs/layers.html",
            "iControl REST routes": "reference/python/rest/index.html",
            "tmsh topics": "reference/python/tmsh/index.html",
            "Managed object examples": "reference/python/objects/index.html",
            "iRule profiling examples": "bindings/python/docs/profiling.html",
        }.items()
    )


def setup(app):
    app.add_config_value("bigip_manual_root", "https://bitwisecook.github.io/bigip-control-rs/", "env")
    app.connect("config-inited", configure_catalogue_links)

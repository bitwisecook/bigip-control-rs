# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

project = "BIG-IP Python bindings"
extensions = ["sphinx.ext.autodoc", "sphinx.ext.autosummary", "sphinx.ext.graphviz"]
graphviz_output_format = "svg"
autosummary_generate = True

# Give classes distinct filenames on case-insensitive filesystems. Keep the
# function URLs used by the published guides.
autosummary_filename_map = {
    "bigip_control.profile.Replay": "bigip_control.profile.Replay-class",
    "bigip_control.driver.declared.Applications": "bigip_control.driver.declared.Applications-class",
    "bigip_control.driver.declared.Check": "bigip_control.driver.declared.Check-class",
    "bigip_control.driver.declared.Plan": "bigip_control.driver.declared.Plan-class",
}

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


# These names are imported for type checks only. Sphinx reads the annotations at run time, and
# without the names it takes "Object" and "Observation" as text that fits more than one class.
def add_type_names():
    import bigip_control
    from bigip_control.model import _kinds

    for name in ("FieldState", "Key", "Observation", "Transaction"):
        setattr(_kinds, name, getattr(bigip_control, name))


def setup(app):
    add_type_names()
    app.add_config_value("bigip_manual_root", "https://bitwisecook.github.io/bigip-control-rs/", "env")
    app.connect("config-inited", configure_catalogue_links)

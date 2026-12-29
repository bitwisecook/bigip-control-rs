{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

{% set base = native_coverage.get("implementation", {}).get(fullname) %}
{% if base %}
{{ base.context }} See :class:`{{ base.public }}` for a public example.

{% endif %}
{% set entry = native_coverage.entities.get(fullname, {}) %}
{% include "autosummary/family-purpose.rst" %}
.. autoclass:: {{ objname }}
   :members:
   :show-inheritance:
   :undoc-members:
   :member-order: bysource
{% if entry.get("inherited_members") %}   :inherited-members: {{ entry.inherited_members }}
{% endif %}
{% include "autosummary/family-context.rst" %}

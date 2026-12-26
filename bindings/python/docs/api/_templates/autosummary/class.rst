{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

{% set base = native_coverage.get("implementation", {}).get(fullname) %}
{% if base %}
{{ base.context }} See :class:`{{ base.public }}` for a public example.

{% endif %}
{% include "autosummary/family-purpose.rst" %}
.. autoclass:: {{ objname }}
   :members:
   :show-inheritance:
   :undoc-members:
   :member-order: bysource

{% include "autosummary/family-context.rst" %}

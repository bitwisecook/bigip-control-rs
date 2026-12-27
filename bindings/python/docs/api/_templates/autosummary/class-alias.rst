{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

.. py:class:: {{ objname }}

{% if module == 'bigip_control.adaptor' %}
   Import this type from ``bigip_control.adaptor``.

   See the :class:`{{ objname }} reference <{{ native_coverage.aliases[fullname] }}>`
   for its methods, call styles and examples.
{% else %}
   This import gives the same class as :class:`{{ native_coverage.aliases[fullname] }}`.
   See that reference for the fields, error-handling examples and execution context.
{% endif %}

{% set guide = native_coverage.get("owning_guides", {}).get(fullname) %}
{% if guide %}{% include "autosummary/owning-entry.rst" %}{% endif %}

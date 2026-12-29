{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

{% include "autosummary/family-purpose.rst" %}
.. auto{{ objtype }}:: {{ objname }}
{% if objtype == "exception" %}   :members:
   :undoc-members:
   :member-order: bysource

{% set entity = native_coverage.entities.get(fullname, {}) %}
{% for field in entity.get("public_fields", []) %}
.. py:attribute:: {{ objname }}.{{ field.name }}
   :type: {{ field.type }}

   {{ field.text }}

{% endfor %}
{% endif %}

{% include "autosummary/family-context.rst" %}

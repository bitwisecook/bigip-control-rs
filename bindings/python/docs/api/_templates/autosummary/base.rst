{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

{% include "autosummary/family-purpose.rst" %}
.. auto{{ objtype }}:: {{ objname }}
{% if objtype == "exception" %}   :members:
   :undoc-members:
   :member-order: bysource
{% endif %}

{% include "autosummary/family-context.rst" %}

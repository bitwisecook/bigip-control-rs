{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

{% include "autosummary/family-purpose.rst" %}
.. autoclass:: {{ objname }}
   :members:
   :show-inheritance:
   :undoc-members:
   :member-order: bysource

{% include "autosummary/family-context.rst" %}

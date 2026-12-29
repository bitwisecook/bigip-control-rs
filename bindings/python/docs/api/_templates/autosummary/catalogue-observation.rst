{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

{% set entry = generated_observations[fullname] %}
:doc:`Python API reference </index>` / :doc:`{{ entry.module }} <{{ entry.index }}>` / ``{{ objname }}``

Use ``{{ entry.name }}`` to inspect a ``{{ entry.kind }}`` :term:`observation`.
This type holds data from a view. Catalogue access for this kind is
``{{ entry.access }}``.
{% if entry.review is defined %}

{{ entry.review.context }}
{% endif %}

.. autoclass:: {{ objname }}
   :members:
   :undoc-members:
   :member-order: bysource

System context
--------------

.. graphviz:: /diagrams/{{ entry.diagram }}.dot
   :name: {{ entry.diagram }}-diagram
   :caption: Find {{ entry.name }} and read ``{{ entry.property }}`` from a view.
   :alt: Device.load supplies a view. View.get selects the object by key. The field reads a value from that object.

{% if entry.previous_heading is defined %}
.. raw:: html

   <span id="{{ entry.previous_heading }}"></span>

{% endif %}
{% if entry.review is defined %}
{{ ("Read " ~ entry.property) | escape | underline }}
{% else %}
{{ ("Read ``" ~ entry.property ~ "``") | escape | underline }}
{% endif %}

{% if entry.review is defined %}
{{ entry.review.effect }}

{% endif %}
First load the object by key. Then get it from the view. A field uses the
record already in the view. It does not get a fresh value from BIG-IP.
The reason in the observation determines the error on typed access.

* ``bigip.view.not-loaded`` identifies an unread field when the load did
  not request it or truncated its result.
* ``bigip.view.not-readable`` identifies a failed field read.
* ``bigip.view.not-visible`` identifies a field the account cannot see.
* ``bigip.view.not-provided`` identifies an unsupported field or a field the
  source omitted at an unknown default.

Use another :meth:`Device.load <bigip_control.Device.load>` call to request
fresh evidence for the fields you need.

.. rst-class:: inline-example

Worked example
--------------

{% if entry.review is defined %}
{{ entry.review.usage }}

{% endif %}
Use this code after the view contains a ``{{ entry.kind }}`` key named
``{{ entry.path }}``. It reads ``{{ entry.field }}`` through the Python property
``{{ entry.property }}``.

.. code-block:: python
   :name: {{ entry.diagram }}-python-example
   :class: linked-api-example

   from {{ entry.module }} import {{ entry.name }}

   observed = view.get({{ entry.name }}, "{{ entry.path }}")
   if observed is not None:
       print(observed.{{ entry.property }})

Run the :download:`complete example </examples/catalogue_observation.py>` to
supply one field from a partial synthetic source. No HTTP request leaves the
fixture.

.. code-block:: shell

   {{ entry.command }}

.. code-block:: text

   {{ entry.expected }}

Next use
--------

* :meth:`Choose the fields to read <bigip_control.Device.load>`
* :meth:`Look up an object in a view <bigip_control.View.get>`
* `Read the model design <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/layers.md#views-indexes-and-queries>`_
* `Use typed classes in the Python manual <../../bindings/python/docs/adaptor.html#typed-classes-for-each-kind>`_
* :doc:`Glossary </glossary>`

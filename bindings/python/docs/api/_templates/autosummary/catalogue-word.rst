{{ fullname | escape | underline }}

.. currentmodule:: {{ module }}

{% set entry = generated_words[fullname] %}
:doc:`Python API reference </index>` / :doc:`{{ entry.module }} <{{ entry.index }}>` / ``{{ objname }}``

Use this string enum to interpret
:attr:`{{ entry.owner_name }}.{{ entry.field }} <{{ entry.owner }}.{{ entry.field }}>`
on an :term:`observation`.

.. py:class:: {{ objname }}(value: str)

   Each member value is the string used by BIG-IP.

.. py:attribute:: {{ objname }}.is_known
   :type: bool

   True if the current catalogue contains the value.

Catalogue values
-----------------

{% for name, value in entry['values'].items() %}
.. py:attribute:: {{ objname }}.{{ name }}
   :value: "{{ value }}"

{% endfor %}
System context
--------------

.. graphviz:: /diagrams/{{ entry.diagram }}.dot
   :name: {{ entry.diagram }}-diagram
   :caption: Classify a recorded value from ``{{ entry.owner_name }}.{{ entry.field }}``.
   :alt: The observed field supplies a string. The generated enum retains it and reports whether the catalogue knows it.

Reading a value
---------------

A device can return a string that this version of the catalogue does not
contain. The enum preserves that string and ``is_known`` is false. Use this
flag before interpreting a value. Constructing the enum does not read or
change a device.

Worked example
--------------

The example constructs {{ entry.name }} from a known catalogue value and from
a synthetic unknown value. See ``classify()`` in the
:download:`complete example </examples/catalogue_word.py>`.

.. code-block:: python
   :name: {{ entry.diagram }}-python-example
   :class: linked-api-example

   from {{ entry.module }} import {{ entry.name }}

   assert {{ entry.name }}({{ entry.known_literal }}).is_known
   assert not {{ entry.name }}({{ entry.unknown_literal }}).is_known

.. code-block:: shell

   {{ entry.command }}

.. code-block:: text

{% for line in entry.expected.splitlines() %}
   {{ line }}
{% endfor %}
Next use
--------

* :attr:`Read the owning field <{{ entry.owner }}.{{ entry.field }}>`
* `Read typed objects in the Python manual <../../bindings/python/docs/adaptor.html#typed-classes-for-each-kind>`_
* `See the model's state and origin <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/layers.md#state-and-origin>`_
* :doc:`Glossary </glossary>`

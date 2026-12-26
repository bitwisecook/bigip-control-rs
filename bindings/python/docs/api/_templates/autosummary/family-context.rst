{% set entity = native_coverage.entities.get(fullname) %}
{% if entity and entity.effect %}
{% set family = native_coverage.families[entity.family] %}
{% set filename = family.source.split("/")[-1] %}
{% set diagram = family.get("diagrams", {}).get(entity.diagram, {}) %}
{% set namespace = api_filenames.get(fullname, fullname) | replace(".", "-") | replace("_", "-") | lower %}
System context
--------------

.. graphviz:: /diagrams/{{ entity.diagram }}.dot
   :name: {{ namespace }}-{{ entity.diagram }}-diagram
   :caption: {{ diagram.get("caption", family.diagram_caption) }}
   :alt: {{ diagram.get("alt", family.diagram_alt) }}

{{ entity.effect_title | escape | underline }}

{{ entity.effect }}

{% if entity.get("calls") %}
Method effects
--------------

.. list-table::
   :header-rows: 1

   * - Method
     - Effect and result
{% for call in entity.calls %}
   * - :meth:`{{ call.method }} <{{ fullname }}.{{ call.method }}>`
     - {{ call.effect }}
{% endfor %}

{% endif %}
Glossary terms include {% for term in entity.terms %}:term:`{{ term }}`{% if not loop.last %}, {% endif %}{% endfor %}.

.. rst-class:: inline-example

Worked example
--------------

{{ entity.usage }}

Run the :download:`full example </examples/{{ filename }}>` with the installed
Python binding.

.. code-block:: shell

   python3 {{ family.source }}

.. literalinclude:: /examples/{{ filename }}
{% if entity.snippet %}   :pyobject: {{ entity.snippet }}
{% endif %}   :name: {{ namespace }}-{{ entity.example }}
   :class: linked-api-example
   :caption: {{ entity.get("example_caption", family.example_caption) }}
   :language: python

Expected output

.. code-block:: text

{% for line in family.expected.splitlines() %}
   {{ line }}
{% endfor %}

Related design and guides
-------------------------

{% if entity.get("architecture") %}
* `See the package architecture <https://github.com/bitwisecook/bigip-control-rs/blob/main/docs/design/workspace.md#directories-and-dependency-direction>`_
{% endif %}
* `{{ family.design_title }} <https://github.com/bitwisecook/bigip-control-rs/blob/main/{{ family.design }}>`_
{% if entity.get("secondary_design") %}
* `{{ entity.secondary_design.title }} <https://github.com/bitwisecook/bigip-control-rs/blob/main/{{ entity.secondary_design.path }}>`_
{% endif %}
* `{{ entity.get("manual_title", family.manual_title) }} <../../{{ entity.get("manual", family.manual) }}>`_
{% for link in entity.get("related", family.related) %}
* :obj:`{{ link.action }} <{{ link.target }}>`
{% endfor %}
* :doc:`Glossary </glossary>`
{% endif %}

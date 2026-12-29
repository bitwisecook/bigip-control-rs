{% set entity = native_coverage.entities.get(fullname) %}
{% if entity and entity.effect %}
{% set family = native_coverage.families[entity.family] %}
{% set filename = family.source.split("/")[-1] %}
{% set diagram = family.get("diagrams", {}).get(entity.diagram, {}) %}
{% set namespace = api_filenames.get(fullname, fullname) | replace(".", "-") | replace("_", "-") | lower %}
{% macro legacy_fragment(fragment) %}
{% if entity.legacy_generated_effect %}
.. raw:: html

   <span id="{{ fragment }}"></span>

{% endif %}
{% endmacro %}
System context
--------------

{{ legacy_fragment(namespace ~ "-diagram") }}
.. graphviz:: /diagrams/{{ entity.diagram }}.dot
   :name: {{ namespace }}-{{ entity.diagram }}-diagram
   :caption: {{ diagram.get("caption", family.diagram_caption) }}
   :alt: {{ diagram.get("alt", family.diagram_alt) }}

{{ legacy_fragment(entity.legacy_generated_effect) }}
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

{% if family.get("inputs") %}
Download the :download:`full example </examples/{{ filename }}>` and its inputs.
Save them in one directory and run the example with the installed Python binding.

{% for input in family.inputs %}* :download:`{{ input.split("/")[-1] }} </examples/{{ input.split("/")[-1] }}>`
{% endfor %}
{% else %}
Run the :download:`full example </examples/{{ filename }}>` with the installed
Python binding.
{% endif %}

.. code-block:: shell

   {{ family.command }}

{{ legacy_fragment(namespace ~ "-python-example") }}
.. literalinclude:: /examples/{{ filename }}
{% if entity.snippet %}   :pyobject: {{ entity.snippet }}
{% endif %}   :name: {{ namespace }}-{{ entity.example }}
   :class: linked-api-example
   :caption: {{ entity.get("example_caption", family.example_caption) }}
   :language: python

{% if family.get("output_excerpt") %}First lines of output
{% else %}Expected output
{% endif %}

.. code-block:: text

{% for line in family.get("output_excerpt", family.expected).splitlines() %}
   {{ line }}
{% endfor %}

{{ legacy_fragment("next-use") }}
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

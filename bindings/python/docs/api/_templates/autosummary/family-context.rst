{% set entity = native_coverage.entities.get(fullname) %}
{% if entity and entity.effect %}
{% set family = native_coverage.families[entity.family] %}
{% set filename = family.source.split("/")[-1] %}
{% set namespace = fullname | replace(".", "-") | replace("_", "-") | lower %}
System context
--------------

.. graphviz:: /diagrams/{{ entity.diagram }}.dot
   :name: {{ namespace }}-{{ entity.diagram }}-diagram
   :caption: {{ family.diagram_caption }}
   :alt: {{ family.diagram_alt }}

Operation and result
--------------------

{{ entity.effect }}

Glossary terms include {% for term in entity.terms %}:term:`{{ term }}`{% if not loop.last %}, {% endif %}{% endfor %}.

Worked example
--------------

{{ entity.usage }}

Run the :download:`full example </examples/{{ filename }}>` with the installed
Python binding.

.. code-block:: shell

   python3 {{ family.source }}

.. literalinclude:: /examples/{{ filename }}
   :name: {{ namespace }}-{{ entity.example }}
   :class: linked-api-example
   :caption: {{ family.example_caption }}
   :language: python

Expected output

.. code-block:: text

{% for line in family.expected.splitlines() %}
   {{ line }}
{% endfor %}

Related design and guides
-------------------------

* `{{ family.design_title }} <https://github.com/bitwisecook/bigip-control-rs/blob/main/{{ family.design }}>`_
* `{{ family.manual_title }} <../../{{ family.manual }}>`_
* :doc:`Glossary </glossary>`
{% endif %}

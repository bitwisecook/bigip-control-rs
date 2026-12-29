{% set identifier = objname.lower() %}
{% set family = native_coverage.families["qualify-pool"] %}
{% set filename = family.source.split("/")[-1] %}

.. _python-owning-{{ identifier }}-calls:

Call choices
------------

{{ guide.decision }}

.. list-table::
   :header-rows: 1

   * - Method
     - Call style and effect
{% for call in guide.calls %}
   * - :meth:`{{ call.method }} <{{ fullname }}.{{ call.method }}>`
     - {{ call.effect }}
{% endfor %}

.. graphviz:: /diagrams/{{ guide.diagram }}.dot
   :name: python-owning-{{ identifier }}-diagram
   :caption: Select a step to open its reference.
   :alt: {{ guide.get("diagram_alt", family.diagram_alt) }}

{% for term in guide.terms %}:term:`{{ term }}`{% if not loop.last %} · {% endif %}{% endfor %}

.. _python-owning-{{ identifier }}-fixture:

Fixture excerpt
---------------

Download the :download:`full qualification fixture </examples/{{ filename }}>`.
Run it from its directory with the installed SDK.

.. code-block:: shell

   python3 {{ filename }}

.. literalinclude:: /examples/{{ filename }}
   :pyobject: {{ guide.snippet }}
   :start-at: {{ guide.first_line }}
   :end-at: {{ guide.last_line }}
   :dedent:
   :name: python-owning-{{ identifier }}-example
   :class: linked-api-example
   :language: python

.. code-block:: text

{% for line in family.expected.splitlines() %}   {{ line }}
{% endfor %}

:ref:`See the related example <{{ guide.example }}>` ·
`Run admission and waits <../../docs/design/async-calls.html#run-admission-and-caller-waits>`_

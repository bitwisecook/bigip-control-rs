{% set entity = native_coverage.entities.get(fullname) %}
{% if entity and entity.effect %}
{% set family = native_coverage.families[entity.family] %}
:doc:`Python API reference </index>` / {{ family.title }} / ``{{ objname }}``

{{ entity.context }}

{% if entity.get("architecture") %}
`Method effects <#method-effects>`__ · `System context <#system-context>`__ · `Worked example <#worked-example>`__

{% for property in entity.get("primary_properties", []) %}:attr:`{{ property }} <{{ fullname }}.{{ property }}>`{% if not loop.last %} · {% endif %}{% endfor %}

{% endif %}
{% endif %}

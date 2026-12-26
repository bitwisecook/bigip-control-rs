{% set entity = native_coverage.entities.get(fullname) %}
{% if entity and entity.effect %}
{% set family = native_coverage.families[entity.family] %}
:doc:`Python API reference </index>` / {{ family.title }} / ``{{ objname }}``

{{ entity.context }}

{% endif %}

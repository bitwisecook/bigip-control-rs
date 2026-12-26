{% set entity = native_coverage.entities.get(fullname) %}
{% if entity and entity.effect %}
{{ entity.context }}

{% endif %}

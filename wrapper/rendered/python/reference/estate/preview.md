# Python offline estate preview

[Python estate](index.md) · [Estate preview protocol](../../../protocol/estate-preview.md)

Use the versioned binding with an estate manifest and optional observed
identities and values.

```python
from f5orchestrator import invoke

response = invoke("estate_preview", {"manifest": manifest, "observed": observations})
```

The result envelope carries dependency-ordered steps. Each has an object ID,
prerequisites, proposed action, activation flag and optional reason.
Missing observations block dependent changes.

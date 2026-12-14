# Python offline estate preview

[Python estate](index.md) · [Estate preview protocol](../../../protocol/estate-preview.md)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../layers/estate-topology.svg)

Use the versioned binding with an estate manifest and optional observed
identities and values.

[Complete script and inputs](../../estate-deployment.md)

The result envelope carries dependency-ordered steps. Each has an object ID,
prerequisites, proposed action, activation flag and optional reason.
Missing observations block dependent changes.

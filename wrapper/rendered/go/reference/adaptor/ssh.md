# Go tmsh driver over SSH

[Go adaptor](index.md) · [tmsh command pages](../../../go-reference/tmsh/index.html)

Use `bigip.ReadDriver{Kind: bigip.SSHDriver}` with `Host`, `Username`,
`Password` and `KnownHosts`. `Port` defaults to 22. SSH is the live tmsh
read carrier. The REST utility carrier requires a POST, which the current
transport blocks.

[Complete tmsh virtual-server script](../../../go-reference/tmsh/topics/ltm/ltm_virtual.html)

Pass it to [Observe](observe.md) for a supported managed list projection.

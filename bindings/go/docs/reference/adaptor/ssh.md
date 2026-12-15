# Go tmsh driver over SSH

[Go adaptor](index.md) · [tmsh command pages](../../../../../reference/go/tmsh/index.html)

Use `bigip.ReadDriver{Kind: bigip.SSHDriver}` with `Host`, `Username`,
`Password` and `KnownHosts`. `Port` defaults to 22. SSH is the live tmsh
read carrier. The REST utility carrier requires a POST, which the current
transport blocks.

Set `BIGIP_HOST`, `BIGIP_USERNAME`, `BIGIP_PASSWORD` and `BIGIP_KNOWN_HOSTS`.

<!-- example: tmsh Go -->

Pass it to [Observe](observe.md) for a supported managed list projection.

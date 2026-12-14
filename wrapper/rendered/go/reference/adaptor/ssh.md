# Go tmsh driver over SSH

[Go adaptor](index.md) · [tmsh command pages](../../../tcl-reference/tmsh/index.html)

Use `bigip.ReadDriver{Kind: bigip.SSHDriver}` with `Host`, `Username`,
`Password` and `KnownHosts`. `Port` defaults to 22. SSH is the live tmsh
read carrier. The REST utility carrier requires a POST, which the current
transport blocks.

```go
driver := bigip.ReadDriver{
    Kind: bigip.SSHDriver, Host: "ltm.example.net",
    Username: "reader", Password: password, KnownHosts: knownHosts,
}
```

Pass it to [Observe](observe.md) for a supported managed list projection.

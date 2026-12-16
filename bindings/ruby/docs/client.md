# BigIP::Client

[Ruby manual](index.md#api-reference)

Runs operations in the `bigip-control-bridge` executable.

## new

`BigIP::Client.new(executable: "bigip-control-bridge")`

## invoke

`client.invoke(operation, input)`

Returns the result of the operation. Its hashes have string keys. If the bridge rejects
the operation, the call raises [BindingError](binding-error.md). If the subprocess fails,
the call raises `IOError`.

The [manual](index.md) has a request example.

# BigIP::Client

[Ruby manual](index.md#api-reference)

Calls the installed `bigip-control-bridge` executable.



## new

`BigIP::Client.new(executable: "bigip-control-bridge")`

## invoke

`client.invoke(operation, input)`

Returns the operation result with string keys.


See the [request example](index.md). A rejected operation raises [BindingError](binding-error.md).

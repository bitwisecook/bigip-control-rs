# BigIP::Client

[Ruby manual](../ruby.md#api-reference)

Calls the installed `bigip-control-bridge` executable.



## new

`BigIP::Client.new(executable: "bigip-control-bridge")`

## invoke

`client.invoke(operation, input)`

Returns the operation result with string keys.


See the [request example](../ruby.md). A rejected operation raises [BindingError](binding-error.md).

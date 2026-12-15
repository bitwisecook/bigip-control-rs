# BigIP::BindingError

[Ruby manual](index.md#api-reference)

A `StandardError` raised when an offline operation is rejected.
Use the inherited `message` and the [protocol error code](../../protocol/docs/README.md#errors).

## new

`BigIP::BindingError.new(code, message)`

## code

The machine-readable rejection identifier.

```ruby
require "bigip"

begin
  BigIP::Client.new.invoke("monitor_policy", "min 2 of { /Common/tcp }")
rescue BigIP::BindingError => error
  warn "#{error.code}: #{error.message}"
end
```

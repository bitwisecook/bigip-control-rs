# BigIP::BindingError

[Ruby manual](index.md#api-reference)

A subclass of `StandardError`. A call raises it if the library refuses an operation of the
binding protocol.
The inherited `message` has the diagnostic. `code` is a
[protocol error code](../../protocol/docs/README.md#errors).

## new

`BigIP::BindingError.new(code, message)`

## code

The rejection code, as a string.

```ruby
require "bigip"

begin
  BigIP::MonitorPolicy.parse("min 2 of { /Common/tcp }")
rescue BigIP::BindingError => error
  warn "#{error.code}: #{error.message}"
end
```

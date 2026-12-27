# BigIP::BindingError

[Ruby manual](index.md#api-reference)
· [Native BindingError](../../../ruby-api/BigIP/BindingError.html)
· [Binding protocol errors](../../protocol/docs/README.md#errors)

Ruby raises a `BigIP::BindingError` when a binding protocol call
returns an error. Read its namespaced code and keep the original
record when it is available. For a checked transaction, inspect the
[adaptor error and run](checked-execution.md) before you decide how to
continue.

<a id="ruby-binding-error-layers"></a>

<!-- diagram: linked control-layers -->

![The binding turns a protocol refusal into an exception for the Ruby caller.](../../../docs/guides/control-layers.svg)

## new

`BigIP::BindingError.new(code, message, record = nil)` constructs
the exception. Most callers receive an instance from the binding.

## code

The rejection code as a string. Use it for control flow. The inherited
`message` contains a diagnostic for a person.

## record

The original error fields as a frozen hash, or `nil` if no error record
was supplied. A direct REST call over your exchange can have the
exchange exception as its Ruby `cause`.

## Inspect a refused monitor expression

This parser runs synchronously. It makes no device request. The
expression asks for two monitor successes while naming one monitor.

<a id="read-the-binding-error-code"></a>

<!-- example-links: dynamic-ruby-protocol-refusal -->

```ruby
require "bigip"

begin
  BigIP::MonitorPolicy.parse("min 2 of { /Common/tcp }")
rescue BigIP::BindingError => error
  puts error.code
  record = error.record
  puts record.fetch("code")
end
```

Save the code as `monitor-refusal.rb` and run `ruby monitor-refusal.rb`
after installing the gem. Expect `bigip.protocol.invalid-request`
on both lines. Compare the [valid monitor example](../../protocol/docs/monitor-policy.md#example).

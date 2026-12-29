# Invoke one offline operation in C++

<a id="bigipinvoke"></a>

Use `bigip::invoke()` to run a JSON binding protocol request in your
process. Use the
[native adaptor](check-a-change.md) for a typed transaction.

[Native function](../../../c-family-api/namespacebigip.html#a0f63ed3838200d521a107945ba19c616) ·
[Protocol response](../../protocol/docs/README.md#response)

## Pass one request

<a id="cpp-bridge-signature"></a>

```cpp
std::string bigip::invoke(std::string_view request, const char *executable = nullptr);
```

Pass a UTF-8 JSON request for protocol version 1. Leave the legacy second
argument unset or pass an empty string. A non-empty value is rejected
with `BIGIP_INVALID_ARGUMENT` and the wrapper throws `std::runtime_error`.

## Read the result or error

Decode the returned `std::string`. The reply can contain a protocol
`error` in place of its `result`. The returned string owns its data.

A request with an embedded NUL throws `std::invalid_argument`. A failure to produce a native reply throws `std::runtime_error`.

The [complete C++ example](index.md#run-one-bridge-request) shows the
offline monitor request and the compile prerequisites.

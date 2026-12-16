# bigip::invoke

[Cpp manual](index.md#api-reference)

```cpp
std::string bigip::invoke(std::string_view request, const char *executable = nullptr);
```

Give the function a UTF-8 JSON request for protocol version 1. The second
argument is the path of bigip-control-bridge. Without it, the function finds the
program in `PATH`.

The function returns the JSON reply. If the bridge rejected the operation, the
reply contains the error. If the request contains a NUL byte, the function
throws `std::invalid_argument`. If the process fails or its reply is not
readable, it throws `std::runtime_error`.

The [example](index.md) shows how to compile and link the POSIX C transport.

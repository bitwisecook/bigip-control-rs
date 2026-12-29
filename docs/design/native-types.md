# Native types

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Object model](object-model.md) · [Shared catalogue](shared-catalogue.md) · [Application schema](application-schema.md) · [Public API](api/README.md)

Every value that a binding returns or accepts uses a type that its language already has, or a type that is built on it. This applies to every field, not only to addresses. It also applies to collections, objects and errors.

```python
limit = fastl4.idle_timeout                     # timedelta, or a Keyword such as "indefinite"
if isinstance(limit, timedelta):
    closes_at = datetime.now(UTC) + limit

cert.expiration_date - datetime.now(UTC) < timedelta(days=30)
vs.destination in ip_network("10.2.0.0/16")
vs.destination.port in range(80, 1024)
```

Plain text and plain numbers are the last alternative. A field has one of those types only after a review confirms that no more precise type fits.

## Read a native value through the model

The catalogue identifies the field and the model preserves its value and observation state. The Python binding gives the caller standard values where they have the required meaning. Keep absent, unset and unread evidence distinct when a decision depends on it.

<a id="native-types-flow-diagram"></a>

<!-- diagram: linked projection-flow -->

![A native reply and catalogue definitions enter the object model. The binding projects a typed view.](../guides/projection-flow.svg)

[Parse a Python endpoint](../../bindings/python/docs/endpoint.md#parse-an-ipv6-listener) · [Read objects with the Python adaptor](../../bindings/python/docs/adaptor.md#read-an-object-and-follow-its-links) · [Diagram source](../guides/projection-flow.dot)

<a id="native-types-worked-example"></a>

Run the SCF example with the Python binding installed. It prints a listener, the referenced pool and monitor settings, and the DNS objects.

```bash
python bindings/python/examples/adaptor/archive.py scf fixtures/archive-objects.scf
```

## How to select a type

Use the first rule that fits.

1. **Use the native type** without changes when it holds the full value. A duration is a `timedelta` in Python and a `time.Duration` in Go.
2. **Extend the native type** when BIG-IP adds something and the language lets you extend it. A Python port is an `int` with a name for `0`. A Python object path is a `str` with a partition, so it also operates as a key: `pools["/Common/blue"]`.
3. **Wrap the native type** when you cannot extend it. The Java types `InetAddress` and `Duration` are closed. Go, Rust and C++ normally use a struct. Supply the usual conversions of the language in both directions.
4. **Label the native type** in TypeScript. A port is an ordinary number at run time, and the compiler refuses to mix it with a ratio. Never extend `Number` or `String`, because `===` then fails and port `0` counts as true.

## Values

| Value | Python | Ruby | Tcl | TypeScript |
|---|---|---|---|---|
| Yes or no | `bool` | `true`, `false` | `1`, `0` | `boolean` |
| Fixed choice | `StrEnum` | Symbol | String | Union of strings |
| Duration | `timedelta` | Seconds, as an `Integer` or `Rational` | `300 seconds`, as `clock add` takes | `Temporal.Duration` |
| Point in time | `datetime` with a time zone | `Time` | Clock seconds | `Temporal.Instant` |
| Port | Extends `int` | `Integer` | Integer | Labelled `number` |
| Port range | `range` | `Range` | Two-item list | Object with `first` and `last` |
| Size, rate, percentage | Extend `int` | `Integer` | Integer | Labelled `number` |
| 64-bit counter | `int` | `Integer` | Integer | `bigint` |
| Path, hostname, URL, version, code | Extend `str` | Extend `String` | String | Labelled `string` |
| MAC address | Extends `bytes` | Extends `String` | String | Labelled `string` |
| Not set | `None` | `nil` | Empty string | `undefined` |

| Value | Rust | Go | Java | C++ |
|---|---|---|---|---|
| Yes or no | `bool` | `bool` | `Boolean` | `bool` |
| Fixed choice | Open `enum` | String type with constants | Sealed interface over an `enum` | Class with named constants |
| Duration | `Duration` | `time.Duration` | `Duration` | `std::chrono` duration |
| Point in time | `SystemTime` | `time.Time` | `Instant` | `system_clock::time_point` |
| Port | Wraps `u16` | `uint16` type | Record | Struct |
| Port range | `RangeInclusive` | Struct | Record | Struct |
| Size, rate, percentage | Wrap `u64` or `u8` | `uint64` or `uint8` type | Records | Structs |
| 64-bit counter | `u64` | `uint64` | Unsigned record | `std::uint64_t` |
| Path, hostname, URL, version, code | Wrap `str` | String types | Records | Wrap `std::string` |
| MAC address | Wraps `[u8; 6]` | `[6]byte` type | Record | Wraps `std::array` |
| Not set | `Option` | Zero, with `IsSet` | `null` | `std::optional` |

C uses `bool`, `enum`, `uint16_t`, `struct timespec` and `time_t`. Accessors return a status, which shows when a field is not set or holds a keyword.

Plain JavaScript gets the same run-time values as TypeScript, but the compiler does not examine them. `Temporal` is a part of Node.js 26. Node.js 22 and 24 do not have it, so programs there must have a polyfill.

### Addresses

| Language | IP address | Self IP address | Destination |
|---|---|---|---|
| Python | Extends `IPv4Address` or `IPv6Address` | Extends `IPv4Interface` or `IPv6Interface` | Extends the address type and adds `port` |
| Tcl | A string that `::ip::` commands accept | Object with `ip`, `prefix` and `network` | Object with `ip` and `port` |
| Rust | Converts to `std::net::IpAddr` | Address and prefix length | Converts to `SocketAddr` |
| Go | Embeds `netip.Addr` | Embeds `netip.Prefix` | Embeds `netip.AddrPort` |
| Java | Contains an `InetAddress` | Contains an `InetAddress` and prefix length | Converts to `InetSocketAddress` |
| Ruby | Extends `IPAddr` | Contains the host address and an `IPAddr` network | Extends `IPAddr` and adds `port` |
| JavaScript, TypeScript | Supplied immutable class | Supplied class | Converts to `net.SocketAddress` in Node.js |
| C, C++ | `sockaddr_storage`, with a value class in C++ | Address and prefix length | `sockaddr_storage` |

`ip` always returns the plain native address. The other parts are separate properties. This agrees with the Python type `IPv4Interface`, which is an `IPv4Address` with a network and an `ip` property. In Python, that interface is never equal to the plain address. A destination here obeys the same rule, so compare `vs.destination.ip` instead.

- **Route domains.** `10.0.0.1%5` and `10.0.0.1` are different addresses on a BIG-IP. Thus they are never equal, and they have different hashes. A test for an address in a network ignores the route domain.
- **Equal destinations.** Two destinations are equal if the folder, the address, the route domain and the port number are equal. The spelling does not count, so port `any` equals port `0`. A destination without a route domain does not equal one with `%0`, because the partition can have a different default.
- **Native parsers and `%5`.** Native parsers do not agree on `%5`. For example, the Tcl command `::ip::normalize` removes it from an IPv4 address and rejects it on IPv6. Remove it before you call them, and keep it as `route_domain`.
- **Text.** The text of a value is its full BIG-IP form, which includes the route domain, port or prefix.
- **Hostnames.** A destination is an IPv4, IPv6 or hostname type. If you ask a hostname destination for its `ip`, you get an [error](shared-catalogue.md#when-a-link-cannot-be-followed). Read `hostname` instead. REST reports the address of a hostname pool member as `any6`, so look for a hostname first.
- **No name lookup.** Never look up a name during a read. The Java method `InetAddress.getByName` looks up its input if the input is not an address.
- **Port ranges.** A Python `range` does not include its last number, so ports 80 to 443 are `range(80, 444)`.
- **Ports.** The separator before a port depends on the text in front of it. A name or IPv4 address uses `:`, as in `node6:443`. An IPv6 address uses `.`, as in `2001:db8::11.443`. Port `0` means any port.
- **Host bits.** The Ruby class `IPAddr` changes `10.0.0.1/24` into `10.0.0.0`. Thus a self IP must hold its host address separately.

### Number or keyword

Many numeric fields also accept a word. The idle timeout of a FastL4 profile can be a number of seconds, `immediate` or `indefinite`. Return the number or the word, never a special number such as `-1`.

| Language | Form |
|---|---|
| Python | `timedelta \| Keyword`, for `isinstance` or `match` |
| TypeScript | `Temporal.Duration \| string` |
| Ruby, Tcl | The number, or the word as a symbol or string |
| Rust | `OrKeyword::Value` or `OrKeyword::Keyword`, for `match` |
| Java | Sealed interface, for `switch` |
| Go | Struct with a `Get` method, which returns the value and says if it is one |
| C++ | `std::variant` |

### Secrets and text in another language

- **Secrets** have their own type. It never shows its contents in text, logs, JSON or the default view of a debugger. It holds a [reference](api/operations.md#secrets-and-sessions), and only a secret field accepts it.
- **Expressions, iRules and regular expressions** stay as text with their dialect. The BIG-IP dialects are different from those of each language. Thus never compile such a text without an explicit request. Supply an explicit conversion.
- **URLs** stay as text with an explicit conversion. Access policies let you put variables such as `%{session.server.network.name}` in a URL. The Java type `URI` rejects them.
- **Certificates and keys** are links to files. The standard libraries of Go, Java, Ruby and Node.js have a certificate type. In those languages, the contents of the file convert to that type.

## What a type of our own must do

If a type is only partly native, it causes errors that nobody sees. The table shows what the obvious version of a type does wrong.

| Language | Obvious version | What goes wrong |
|---|---|---|
| Python | Extend `IPv4Address` and add `port` | Two ports on one address are equal. If you copy or pickle the value, or add `1` to it, the port is lost. |
| Python | Extend `str` for versions and define only `<` | `>` continues to compare as text |
| Ruby | Extend `IPAddr` and add `port` | Two ports on one address are equal |
| Go | Embed `netip.AddrPort` and add a route domain | Text and JSON omit the route domain and give no error |
| Go | Use `net.HardwareAddr` | You cannot compare it or use it as a map key |
| Java | Use `int` for a 32-bit count | 4,294,967,295 becomes -1 |

Thus each type must obey these rules:

- **Compare, sort and hash** with all its parts. Replace every inherited comparison, not only one.
- **Copy and serialise** without the loss of a part. This includes `pickle` in Python, `MarshalText` in Go, `Marshal` in Ruby and `toJSON` in JavaScript.
- **Convert to and from text** exactly, with the usual functions of the language. Examples are `str()`, `Display` and `FromStr`, or `String()`.
- **Keep its parts through arithmetic**, or return the plain native type.
- **Operate with the standard library** of its language. For example, you can add a duration to a date, sort versions and use a path as a key.

## Collections and objects

| Part | Native behaviour |
|---|---|
| Collections | Python `Mapping` and `Sequence`, Ruby `Enumerable`, JavaScript iterables, Rust iterators, Go `iter.Seq2`, Java `SequencedMap` and streams, C++ ranges, Tcl `foreach` and `dict for` |
| Nested blocks | A class for each block, such as `ProfileHttpExplicitProxy`. A field gives one block, a list, or a map by name, with typed fields and links at each depth. A block belongs to its object, so `used_by` of a target gives the object and the path `explicit-proxy.tunnel-name`. The library only reads blocks. If a source leaves out a block, the block is there and its fields are errors of the type "not provided" |
| Selection by kind | Python `match`, Rust `match`, Java `switch`, Ruby `case`, Go type switches |
| Sessions | Python `with`, Java `try` with resources, Ruby blocks, Go `Close`, destructors in Rust and C++ |
| Errors | The [error types](shared-catalogue.md#when-a-link-cannot-be-followed) of each language |

## Where the types come from

Types are part of the [catalogue](shared-catalogue.md#sources), so every binding agrees on them.

```yaml
kind: ltm/profile/fastl4
fields:
  idle-timeout:
    type: duration
    unit: seconds
    keywords: [immediate, indefinite]
    summary: How long a connection can be idle before it is removed.
```

The type information of BIG-IP is sufficient for only about half of the fields. BIG-IP stores almost a third of them as text or a bare number, but their meaning is more precise. Examples are a number of seconds and a hostname. About a quarter are only text or plain numbers. Units come mainly from the public help text. The name of a field is only a hint, so a person confirms the type.

If a field changes from text to a duration in a later version, programs that use it fail. Thus a field with a type that nobody reviewed returns an `Unreviewed` value. That value holds the text, and the reference page of the field says so. A later change to the correct type is then a compatible change.

[`describe`](shared-catalogue.md#coverage-by-operation) reports how many fields of each kind nobody reviewed. The build lists every text or integer field that has no review, and fails if their number increases.

## How to read values

Get types from the catalogue, not from the JSON.

- **Numbers and Booleans** can arrive as text, such as `"8"`. One Boolean can be `true`, `"yes"` or `"enabled"`, and some settings are two fields, `enabled` and `disabled`. Return one Boolean. Tcl does not accept `enabled` as a Boolean, so return `1`.
- **Dates** use at least five formats, and some have no time zone. For those, use the time zone that is configured on the device. If that zone is unknown, fail with the state "not loaded".
- **Dates that mean never.** Some fields use 1 January 1970 to mean never. The catalogue marks those fields, and they return the empty value.
- **Unset addresses** can read as `any6`.
- **Field names** can be different between REST and tmsh, because REST renames a field that conflicts with one of its own.

### Values that do not fit

One unexpected value never causes the read of an object to fail. You can continue to print the object and use its other fields.

| State | Result |
|---|---|
| Not set | The empty value of the language |
| Not loaded | An error that says so |
| New choice or keyword | An ordinary value of that type, which holds the new word |
| Any other value that does not fit | An error, `Not recognised`, with the field and its original text |

A choice type can hold an unknown word. A plain `timedelta` or `bool` cannot, so it must not guess. The same unexpected value gives the same result in every binding. Each language uses its own error type:

| Language | Error |
|---|---|
| Python | `ValueError` |
| Ruby | `ArgumentError` |
| JavaScript | `RangeError` |
| Java | `IllegalArgumentException` |
| C++ | `std::invalid_argument` |
| Rust | `Err` |
| Tcl | Error code `BIGIP VALUE` |

In Go, the plain accessors return only a value. They give zero, and then `Err` on the object reports every field that did not fit. `Rows.Err` in `database/sql` does the same. The [checked form](shared-catalogue.md#when-a-link-cannot-be-followed) returns the error directly.

`raw` gives the original text of any field in every language.

## How to write values

A [spec or an edit](shared-catalogue.md#how-to-make-changes) accepts the same types that a read returns. It also accepts the plain native types that they are built on.

- **Units.** A duration field accepts a duration, not a bare number.
- **No rounded values.** 1,500 milliseconds is an error on a field that stores full seconds. C++ rejects it at compile time. This rule also finds `SetIdleTimeout(300)` in Go, which compiles as 300 nanoseconds.
- **Mixed types.** A port field accepts a plain `443`, but it does not accept a percentage. Compiled languages and TypeScript find this error before the program runs, and Python finds it when you set the field. Ruby, Tcl and plain JavaScript use ordinary numbers for both, so they can examine only the limits.
- **Limits.** The binding examines a port, a percentage or a documented range when you set it.
- **New choices.** A word that is not in the catalogue must have an explicit constructor. Thus a spelling error does not become a new choice.

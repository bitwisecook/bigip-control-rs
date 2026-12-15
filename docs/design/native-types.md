# Native types

**Proposed design** · [Object model](object-model.md) · [Shared catalogue](shared-catalogue.md) · [Application schema](application-schema.md) · [Public API](api/README.md) · [Workspace](workspace.md)

Every value that a wrapper returns or accepts uses a type its language already has, or one built on it. This covers every field, not only addresses. It also covers collections, objects and errors.

```python
limit = fastl4.idle_timeout                     # timedelta, or a Keyword such as "indefinite"
if isinstance(limit, timedelta):
    closes_at = datetime.now(UTC) + limit

cert.expiration_date - datetime.now(UTC) < timedelta(days=30)
vs.destination in ip_network("10.2.0.0/16")
vs.destination.port in range(80, 1024)
```

Plain text and plain numbers are the last choice. A field has one of those types only after a review confirms that nothing more precise fits.

## Choosing the type

Take the first rule that fits.

1. **Use the native type as it is** when it holds the whole value. A duration is a `timedelta` in Python and a `time.Duration` in Go.
2. **Extend it** when BIG-IP adds something and the language allows it. A Python port is an `int` with a name for `0`. A Python object path is a `str` with a partition, so it still works as a key: `pools["/Common/blue"]`.
3. **Wrap it** when it cannot be extended. Java's `InetAddress` and `Duration` are closed. Go, Rust and C++ normally use a struct. Offer the language's usual conversions in both directions.
4. **Label it** in TypeScript. A port is an ordinary number at run time, and the compiler refuses to mix it with a ratio. Never extend `Number` or `String`, because `===` stops working and port `0` counts as true.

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

C uses `bool`, `enum`, `uint16_t`, `struct timespec` and `time_t`. Accessors return a status, which says when a field is not set or holds a keyword.

Plain JavaScript gets the same run-time values as TypeScript, without the compiler's checks.

### Addresses

| Language | IP address | Self IP address | Destination |
|---|---|---|---|
| Python | Extends `IPv4Address` or `IPv6Address` | Extends `IPv4Interface` or `IPv6Interface` | Extends the address type, adding `port` |
| Tcl | A string that `::ip::` commands accept | Object with `ip`, `prefix` and `network` | Object with `ip` and `port` |
| Rust | Converts to `std::net::IpAddr` | Address and prefix length | Converts to `SocketAddr` |
| Go | Embeds `netip.Addr` | Embeds `netip.Prefix` | Embeds `netip.AddrPort` |
| Java | Contains an `InetAddress` | Contains an `InetAddress` and prefix length | Converts to `InetSocketAddress` |
| Ruby | Extends `IPAddr` | Contains the host address and an `IPAddr` network | Extends `IPAddr`, adding `port` |
| JavaScript, TypeScript | Supplied immutable class | Supplied class | Converts to `net.SocketAddress` in Node.js |
| C, C++ | `sockaddr_storage`, with a value class in C++ | Address and prefix length | `sockaddr_storage` |

`ip` always returns the plain native address. The other parts are separate properties. This follows Python's own `IPv4Interface`, which is an `IPv4Address` with a network and an `ip` property. Python never treats that interface as equal to the plain address, and neither does a destination here. Compare `vs.destination.ip` instead.

- **Route domains.** `10.0.0.1%5` and `10.0.0.1` are different addresses on a BIG-IP, so they are never equal and have different hashes. Testing whether an address is in a network ignores the route domain. Native parsers handle `%5` inconsistently. For example, Tcl's `::ip::normalize` drops it from an IPv4 address and rejects it on IPv6. Remove it before calling them and keep it as `route_domain`.
- **Text.** Converting a value to text gives its full BIG-IP form, including route domain, port or prefix.
- **Hostnames.** A destination is an IPv4, IPv6 or hostname type. Asking a hostname destination for its `ip` is an [error](shared-catalogue.md#when-a-link-cannot-be-followed). Read `hostname` instead. REST reports the address of a hostname pool member as `any6`, so check for a hostname first. Never look a name up while reading. Java's `InetAddress.getByName` does that when it is given anything but an address.
- **Port ranges.** Python's `range` leaves out its last number, so ports 80 to 443 are `range(80, 444)`.
- **Ports.** The separator before a port depends on the text in front of it. A name or IPv4 address uses `:`, as in `node6:443`. An IPv6 address uses `.`, as in `2001:db8::11.443`. Port `0` means any port.
- **Host bits.** Ruby's `IPAddr` turns `10.0.0.1/24` into `10.0.0.0`, so a self IP must hold its host address separately.

### Number or keyword

Many numeric fields also accept a word. The idle timeout of a FastL4 profile can be a number of seconds, `immediate` or `indefinite`. Return one or the other, never a special number such as `-1`.

| Language | Form |
|---|---|
| Python | `timedelta \| Keyword`, for `isinstance` or `match` |
| TypeScript | `Temporal.Duration \| string` |
| Ruby, Tcl | The number, or the word as a symbol or string |
| Rust | `OrKeyword::Value` or `OrKeyword::Keyword`, for `match` |
| Java | Sealed interface, for `switch` |
| Go | Struct whose `Get` returns the value and whether it is one |
| C++ | `std::variant` |

### Secrets and text in another language

- **Secrets** have a type of their own that never shows its contents in text, logs, JSON or a debugger's default view. It holds a [reference](api/operations.md#secrets-and-sessions), and only a secret field accepts it.
- **Expressions, iRules and regular expressions** stay as text with their dialect. BIG-IP's dialects differ from each language's own, so never compile one silently. Offer an explicit conversion.
- **URLs** stay as text with an explicit conversion. Access policies allow variables such as `%{session.server.network.name}` in a URL, which Java's `URI` rejects.
- **Certificates and keys** are links to files. Where the standard library has a certificate type, as in Go, Java, Ruby and Node.js, the file's contents convert to it.

## What a type of our own must do

A type that is only partly native causes quiet mistakes. These all came from building the obvious version first.

| Language | Obvious version | What goes wrong |
|---|---|---|
| Python | Extend `IPv4Address` and add `port` | Two ports on one address are equal. Copying, pickling or adding `1` loses the port. |
| Python | Extend `str` for versions and define only `<` | `>` still compares as text |
| Ruby | Extend `IPAddr` and add `port` | Two ports on one address are equal |
| Go | Embed `netip.AddrPort` and add a route domain | Text and JSON silently leave the route domain out |
| Go | Use `net.HardwareAddr` | It cannot be compared or used as a map key |
| Java | Use `int` for a 32-bit count | 4,294,967,295 becomes -1 |

So each type must:

- **Compare, sort and hash** using all its parts. Replace every inherited comparison, not only one.
- **Copy and serialise** without losing a part. This includes Python's `pickle`, Go's `MarshalText`, Ruby's `Marshal` and `toJSON` in JavaScript.
- **Convert to and from text** exactly, through the usual route, such as `str()`, `Display` and `FromStr`, or `String()`.
- **Keep its parts through arithmetic**, or return the plain native type.

## Collections and objects

| Part | Native behaviour |
|---|---|
| Collections | Python `Mapping` and `Sequence`, Ruby `Enumerable`, JavaScript iterables, Rust iterators, Go `iter.Seq2`, Java `SequencedMap` and streams, C++ ranges, Tcl `foreach` and `dict for` |
| Choosing by kind | Python `match`, Rust `match`, Java `switch`, Ruby `case`, Go type switches |
| Sessions | Python `with`, Java `try` with resources, Ruby blocks, Go `Close`, destructors in Rust and C++ |
| Errors | Each language's own [error types](shared-catalogue.md#when-a-link-cannot-be-followed) |

## Where the types come from

Types are part of the [catalogue](shared-catalogue.md#sources), so every wrapper agrees on them.

```yaml
kind: ltm/profile/fastl4
fields:
  idle-timeout:
    type: duration
    unit: seconds
    keywords: [immediate, indefinite]
    summary: How long a connection can be idle before it is removed.
```

BIG-IP's own type information settles only about half of the fields. Nearly a third are stored as text or a bare number but mean something more precise, such as seconds or a hostname. The remaining quarter really are text or plain numbers. Units come mainly from the public help text. A field's name is only a hint, so a person confirms it.

Changing a field from text to a duration later would break programs that use it. A field whose type has not been reviewed therefore returns an `Unreviewed` value that holds the text, and its reference page says so. Giving it a proper type is then not a breaking change. [`describe`](shared-catalogue.md#coverage-by-operation) reports how many fields of each kind are still unreviewed.

## Reading

Take types from the catalogue, not from the JSON.

- **Numbers and Booleans** can arrive as text, such as `"8"`. One Boolean can be `true`, `"yes"` or `"enabled"`, and some settings are two fields, `enabled` and `disabled`. Return one Boolean. Tcl does not accept `enabled` as a Boolean, so return `1`.
- **Dates** use at least five formats, and some have no time zone. Use the device's configured zone for those, and fail as not loaded if it is unknown. Some fields use 1 January 1970 to mean never. The catalogue marks them, and they return the empty value.
- **Unset addresses** can read as `any6`.
- **Field names** can differ between REST and tmsh, because REST renames a field that clashes with one of its own.

### Values that do not fit

Reading an object never fails because of one odd value. Printing it and using its other fields still work.

| State | Result |
|---|---|
| Not set | The language's empty value |
| Not loaded | An error that says so |
| New choice or keyword | An ordinary value of that type, holding the new word |
| Anything else that does not fit | An error, `Not recognised`, with the field and its original text |

A choice type can hold a word it has never seen. A plain `timedelta` or `bool` cannot, so it must not guess. The error is a `ValueError` in Python, an `ArgumentError` in Ruby, a `RangeError` in JavaScript, an `IllegalArgumentException` in Java, a `std::invalid_argument` in C++ and an `Err` in Rust. Tcl uses the error code `BIGIP VALUE`.

Go's plain accessors return only a value. They give zero, and `Err` on the object then reports every field that did not fit, as `Rows.Err` does in `database/sql`. The [checked form](shared-catalogue.md#when-a-link-cannot-be-followed) returns the error directly.

`raw` gives the original text of any field in every language.

## Writing

A [spec or an edit](shared-catalogue.md#making-changes) accepts the same types that reading returns, and the plain native types they are built on.

- **Units.** A duration field accepts a duration, not a bare number.
- **No rounding.** 1,500 milliseconds is an error on a field that stores whole seconds. C++ rejects it when compiling. This also catches `SetIdleTimeout(300)` in Go, which compiles as 300 nanoseconds.
- **Mix-ups.** A plain `443` is accepted for a port, but a percentage is not. Compiled languages and TypeScript catch this before the program runs, and Python when the field is set. Ruby, Tcl and plain JavaScript use ordinary numbers for both, so they can only check the limits.
- **Limits.** Check a port, percentage or documented range when it is set.
- **New choices.** A word that is not in the catalogue needs an explicit constructor, so a spelling mistake is not taken for a new choice.

## Evidence from a prototype

The rules above were tested with a throwaway generator and one small set of value types for each language.

| Language | Scope | Result |
|---|---|---|
| Python, TypeScript | All 1,050 kinds, 12,400 value fields | Type checks pass, and mixing units is rejected |
| Go, Rust, Java | The same kinds and fields, with setters in Go and Rust | Compile in under 10 seconds. Go and Rust reject a size where a duration belongs. |
| Ruby, Tcl, C++, C | A few value types | The same cases pass |

Each language passed its values to its own standard library and repeated the cases in [the table of mistakes](#what-a-type-of-our-own-must-do) that apply to it. Python ran on the oldest version that CI uses. Java, C++, C and Go were built for theirs.

The field types in this test were partly guessed from names, so it proves that the approach scales, not that each type is right. Dates without a time zone, port ranges outside Python and Ruby, open choices in C++, native collections and Tcl 9 addresses have not been tested.

## Checks

- **Own library.** In each wrapper, every type passes through its own standard library. For example, add a duration to a date, sort versions and use a path as a key.
- **Nothing lost.** Copy, serialise, hash and print each type. Change one part at a time and confirm that the values differ.
- **Must be rejected.** Try a size where a duration belongs, a percentage where a port belongs and a bare number for a duration. Each is rejected by the compiler, or by the spec or edit where the language keeps the types apart.
- **Odd values.** A new keyword, an unknown choice, a wrong Boolean and a date with no zone give the same result in every wrapper.
- **No plain types by accident.** The build lists every text or integer field that has no review, and fails if the number grows.

## Open decision

`Temporal` is built into Node.js 26, but CI still tests Node.js 18, which lacks it. Either require a version that has it, or add a polyfill as the JavaScript wrapper's only run-time dependency. Requiring the newer version is simpler.

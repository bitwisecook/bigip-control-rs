# Change a program from `bigip-control-v3` to `bigip-control-v4`

In v4, a view gives typed objects. In v3, some languages gave the facts of an object for
the same call. Those facts now have the name `observation`.

The table comes from one program for each language: read the ratio of a pool member,
change it, and revert. A program that uses more of the SDK can need more changes.

| Language | v3 | v4 |
| --- | --- | --- |
| Python | `view.get(key).parts[name].field("ratio")` | `view.observation(key).parts[name].field("ratio")`. `get` gives a typed object |
| Java, Kotlin | `view.get(key)` | `view.observation(key)`. `get` takes a class and a name |
| Ruby | `device.load(keys: [key]).fetch(key).parts` | `device.load(key).observation(key).parts`. `fetch` takes a class and a name |
| JavaScript, TypeScript | `Adaptor.open(drivers, { providers: Providers.journal(path).credentials(password) })` | `Adaptor.open(drivers, { journal: path, credentials: password })`. There is no export `Providers` |
| Rust | Rust 1.100.1 or later | Rust 1.101 or later. An older toolchain stops with a message that says so |
| C, C++, Go, Swift, Tcl | | No change for this program |

These changes apply to each language:

- A field that the source can't give is an error with a code `bigip.view.*`. In v3 it was
  an absent value.
- The name of the type of a list entry is singular, such as `PoolMember`.
- The state of an iApps LX block has the code `bigip.preview.state`. In v3 it was
  `bigip.preview.changed`.

On Linux, the Go package needs a Go release that links a static Rust library. Go
1.26.11 and Go 1.27.4 refuse it. Use Go 1.26.12, Go 1.27.5 or a later version.

The [object lifecycle](object-lifecycle.md) guide describes observations. The
[language manuals](../../bindings/README.md) describe the typed objects.

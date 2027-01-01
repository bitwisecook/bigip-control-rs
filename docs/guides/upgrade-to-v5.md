# Change a program from `bigip-control-v4` to `bigip-control-v5`

The version v5 has no tag yet. This page collects what changes for a program on the
main branch.

## All languages

- The rate limit of a node, a member and a virtual server is a number or the word
  `disabled`. In v4 it was a text.
- A nested block is an object with typed fields and links. In v4 it was a text or a
  map.
- A point in time has its own type. A time that is not set is no value.
- The destination of a monitor has its own type.
- A preview says `bigip.preview.absent` if you delete an object that the device does
  not have. In v4 the preview was empty.
- A load does not use the answers of a cache. A program that can use an earlier answer
  asks for it with `load_kept`, or the name of that call in its language.
- Two open adaptors cannot use one connection with different credentials functions.
  The second one fails to open, with `bigip.credentials.shared`. In v4 it used the
  function of the first adaptor. Make one connection for each adaptor, or give both the
  same providers.
- A refused login is not retryable, and the SDK sends it one time for each request. In
  v4 a wrong password over SSH went to the device three times, which can lock the
  account.
- A preview or an unfinished run of v4 can be stale. Let each run end before you change
  the version.

## Java and Kotlin

- `onboardingPreview` and `onboardingChanges` of a device give records with typed fields.
  In v4 they gave JSON text.

## Node.js

The calls of a view have the names of the other languages.

| v4 | v5 |
| --- | --- |
| `Pool.find(view, path)` | `view.get(Pool, path)` |
| `Pool.allIn(view)` | `view.all(Pool)` |
| `view.get(key)` | `view.observation(key)` |

`view.get` gives `undefined` only if the device does not have the object. If the load
did not read the object, you get a `NotLoadedError`.

## Rust

- `SshError::Archive` has fields. They keep the complete copy of a UCS that the SDK
  cannot read.
- A load of a `Device` can use a cache in front of its driver. Use `load_fresh` for a
  read from the device.

The [upgrade to v4](upgrade-to-v4.md) lists the changes before this version.

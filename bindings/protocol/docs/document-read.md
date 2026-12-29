# document_read

[Protocol reference](README.md)

This operation reads a document of an engine, such as an AS3 declaration. It gives the class of each block and the target of each link, and it checks the
document against the types of the engine. It needs no device.

## Input

| Field | Value |
|---|---|
| `engine` | `as3`, `do` (Declarative Onboarding), `fast`, `iapps`, `iapps-lx` or `declarative-api` |
| `class` | Optional: the class of a document that is only one object, such as `Pool` |
| `document` | The document as JSON |

## Output

| Field | Value |
|---|---|
| `engine`, `version` | The engine, and the version that the types are from |
| `blocks` | For each block that has a class: its JSON pointer in `path`, and the ID of its `class` |
| `links` | For each link: its JSON pointer in `path`, the `name` that the document gives, and the `target` |
| `findings` | What does not follow the types |

The ID of a class is its name, such as `Pool`. A block without a name of its own has the ID of
its place, such as `SelfIp.peers`. A word after `:` selects a variant, as in `Monitor:http`.
A block with an unknown class is not in `blocks`.

`in` of a target tells what the link leads to:

| `in` | More fields |
|---|---|
| `document` | The `path` and the `class` of the object. `expected` is false if the link cannot lead to this class. |
| `device` | The `path` on the device, and the `kinds` that the object can have. `ltm/monitor/*` is each monitor. |
| `word` | None. The text is a word such as `none`, and not a name. |
| `missing` | None. The document does not have the object. |

A finding has `path`, `level`, `rule` and `text`. The level `error` is a value of a wrong type,
and `expected` has the correct types. The level `warning` can be correct for another version of
the engine. A finding never has a value of the document. If the name of an object is a secret,
such as an SNMP community, the path has `*` in its place.

## Example

```sh
printf '%s' '{"version":1,"operation":"document_read","input":{"engine":"do","document":{"class":"Device","schemaVersion":"1.47.0","Common":{"class":"Tenant","internal":{"class":"VLAN","interfaces":[{"name":"1.1"}]},"self":{"class":"SelfIp","address":"192.0.2.1/24","vlan":"internal"}}}}}' |
  cargo run --quiet --locked -p bigip-control-protocol --example requests -- /dev/stdin
```

The `result` of the reply:

```json
{"engine":"do","version":"1.47.0","blocks":[{"path":"","class":"Device"},{"path":"/Common","class":"Tenant"},{"path":"/Common/internal","class":"VLAN"},{"path":"/Common/internal/interfaces/0","class":"VLAN.interfaces"},{"path":"/Common/self","class":"SelfIp"}],"links":[{"path":"/Common/self/vlan","name":"internal","target":{"in":"document","path":"/Common/internal","class":"VLAN","expected":true}}],"findings":[]}
```

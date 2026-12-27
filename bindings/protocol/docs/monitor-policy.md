# monitor_policy

[Protocol reference](README.md)

## Input

A BIG-IP monitor expression as a JSON string. Each monitor has its full path.

| Expression | Mode |
|---|---|
| `/Common/tcp` | `all_of` |
| `/Common/tcp and /Common/https` | `all_of` |
| `min 1 of { /Common/tcp /Common/https }` | `at_least` |
| `none` | `disabled` |
| `default` | `inherit` |

## Output

`mode` is `inherit`, `disabled`, `all_of` or `at_least`. With `all_of` and
`at_least`, the result also has `monitors`, an array of full paths. With
`at_least`, it also has the integer `minimum`.

## Example

```sh
printf '%s' '{"version":1,"operation":"monitor_policy","input":"min 1 of { /Common/tcp /Common/https }"}' |
  cargo run --quiet --locked -p bigip-control-protocol --example requests -- /dev/stdin
```

```json
{"version":1,"result":{"mode":"at_least","minimum":1,"monitors":["/Common/tcp","/Common/https"]}}
```

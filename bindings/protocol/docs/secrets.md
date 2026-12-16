# Secrets

Everything above the driver has a **token**, which says *which* secret a field uses.
Only the **driver** has a **secret resolver**. It gets the value for one change, and
nothing above the driver has it.

| Layer | What it has |
| --- | --- |
| Application, estate, plan, adaptor | The token |
| Driver | The resolver, and the value for the time of one request |
| Device | The value, which it encrypts with its own master key |

## Give the driver a resolver

Every native language has these resolvers, with the same names and the same rules:

| Resolver | Where it looks for `checkout-probe` |
| --- | --- |
| `EnvSecretResolver` | The environment variable `CHECKOUT_PROBE` |
| `DotEnvSecretResolver` | `CHECKOUT_PROBE` in a `.env` file |
| `KeyValueSecretResolver` | The line `checkout-probe=` in a file |
| `ArgumentSecretResolver` | `--secret checkout-probe=` in the arguments of the program |
| `ChainSecretResolver` | Other resolvers, in order |

- **Environment and `.env`:** the name has capital letters, and `_` in place of each
  character that is not a letter or a digit. `kv/shop/api#key` is in `KV_SHOP_API_KEY`. An
  optional prefix, such as `SHOP_`, goes in front of the name.
- **`.env` file:** a line is `NAME=value`, also after `export`. A `#` starts a comment at
  the start of a line or after a space. Text in `'` is used as it is. Text in `"` can have
  `\n`, `\r`, `\t`, `\"`, `\\` and `\$`. A `$` has no special meaning, and a value is
  always on one line.
- **Key and value file:** the name is the exact text of the token. The value is all the
  text after the first `=`, without the spaces at its start and end. Quotes have no special
  meaning.
- **Arguments:** `--secret NAME=VALUE` or `--secret=NAME=VALUE`. Other users of the computer
  can see the arguments of a program, so use this only for a test.
- **Chain:** it asks the next resolver only if one does not have the secret. A resolver that
  fails stops the search, because the next one can have an old value.

If a name is there more than one time, the last one wins. An error in a file gives the
number of the line, and not its text. These resolvers refuse a token with a `version`.

## Write a resolver

For Vault, OpenBao or another store, write a class with one method, `resolve`, and use the
client library of the store. It gets a **lookup** and returns the value:

| Field of the lookup | Contents |
| --- | --- |
| `location` | Where the secret is, such as `kv/shop/probe#password` |
| `source` | The name of the source in the token, or empty text |
| `version` | The version to get. Without one, the store selects it. |
| `kind`, `settings`, `application` | These come from the [map of an agent](#serve-more-than-one-application). Without a map, they are empty. |

- If the store does not have the secret, return nothing. A chain then asks the next
  resolver.
- If the store cannot answer, raise an error. The library gives it to your program as the
  cause, and never puts it in a message.
- The driver calls the resolver one time for each token in a change. Give the call a
  timeout.

## Write a secret to a device

`write_secret` changes one field of an object that exists. It needs the component, the
object, the field and the token, for example `ltm monitor http`, `/Common/probe`,
`password` and `checkout-probe`.

1. It refuses a field that is not for a secret, because the device shows the value of such a
   field and puts it in its logs.
2. It reads the object, and makes sure that the same device answers before and after.
3. It sends the value in one request.
4. It reads the field again. The device must show text that starts with `$M$`, which it
   encrypted with its master key.

| State | Meaning |
| --- | --- |
| `encrypted` | The device shows encrypted text. |
| `not_shown` | The device accepted the change, but it does not show the field. An account below Resource Administrator sees only `****`. REST also ignores a field that the object does not have, so examine the name of the field. |

| Driver | How the value goes |
| --- | --- |
| iControl REST | In the body of one HTTPS request |
| tmsh over SSH | On the standard input of tmsh, and never in a command. First, the driver sends the option without a value: this changes nothing, and its error tells if the option exists. tmsh writes the value of an unknown option in clear to the logs of the device. |
| tmsh over REST | Refused, because the process list of the device would show the value |
| Archive | Refused |

`write_secret` does not save the configuration. It also does not use a transaction, because
the device gives the commands of a transaction, with their values, to its user until the
transaction is deleted.

## Serve more than one application

An agent that writes for more than one application also has a **map**. You maintain it on
the agent. It gives the source of each secret, and the applications that can use it.

```toml
[sources.vault-prod]
kind = "vault"
address = "https://vault.shop.example:8200"
role = "bigip-west"
token_file = "/run/agent/vault-token"
allow = [{ application = "shop", locations = ["kv/shop/*"] }]

[secrets.checkout-probe]
source = "vault-prod"
secret = "kv/shop/probe#password"
```

- `kind` selects the resolver. It gets the other fields of the source as text, in
  `settings`.
- `allow` is necessary. Without an entry, no application can use the source. In an
  entry, `*` agrees with any text, also with `/`.
- The map contains no secret. It refuses a field such as `password` or `token`.
  Use a field such as `token_file` or `token_env`, and read that file or variable
  in your resolver.
- A role or another identity belongs in the source. A plan cannot give one. If
  each application has its own role, make one source for each role.

An error in a map gives the line or the field. It does not repeat the text,
because the text can be a secret in the wrong place.

| Function of the agent | Use |
| --- | --- |
| `check` | Before the first write. It gets the value and discards it, because only a read shows that the source gives the secret. |
| `for_application` | Gives the resolver for the driver that writes for one application. In a chain, the next resolver is asked only if the source does not have the secret. |
| `get` | Gets a value. The resolver calls this itself. |

## Token

```json
{"password": {"secret": "checkout-probe"}}
{"password": {"source": "vault-prod", "secret": "kv/shop/probe#password", "version": "12"}}
```

| Form | Who knows the location |
| --- | --- |
| `secret` only | The resolver, or the map of the agent, which has an entry with this name. |
| `source` and `secret` | The plan gives the location. The map has only the source. |

A name can have only letters, digits, `.`, `_` and `-`. A path is not a name, so a
token with a path needs a `source`, also if the resolver does not use it.

Only the resolver reads the location. It can be a Vault path, the ARN of an AWS
secret or the URL of an Azure secret.

The `version` is optional in both forms. Without it, the map or the store
selects the version.

## Reasons

An error about a secret has one of these reasons:

| Reason | Meaning |
| --- | --- |
| `no_resolver` | The driver has no resolver, or the agent has none for this `kind`. |
| `not_found` | The resolver does not have the secret. |
| `resolver_failed` | The resolver failed. |
| `invalid_value` | The value is empty, is not text or starts with `$M$`. BIG-IP reads empty text as no password, and `$M$` as a value that it encrypted. |
| `unknown_secret` | The map has no secret with this name. |
| `unknown_source` | The map has no source with this name. |
| `not_allowed` | The `allow` list does not have this application with this location. |
| `invalid_location` | The location has an empty, `.` or `..` part. |
| `invalid_token` | The input is not a token. |
| `not_written` | The driver did not send the change, for example because the object does not exist. |
| `refused` | The device refused the change. |
| `uncertain` | The device possibly has the value. Read the object before you write again. |
| `unconfirmed` | The device accepted the value, but the read after the write failed. |
| `not_encrypted` | The device shows the value as clear text. Replace the secret at its source. |

The message has the token and the field. It never has the value, or the error of your
resolver. Most languages give that error separately, as the cause. C and Tcl do not.
A cause can repeat an answer from the store, so do not write it to a log.

The object that holds a value does not show it when you print it or save it as
JSON. Some languages cannot overwrite text in memory, so use bytes where the language
has them.

## Operations

| Operation | Input | Result |
| --- | --- | --- |
| `estate_secrets` | `manifest` | The tokens that the agent of each authority must supply |
| `secret_map` | The TOML text of a map, or its JSON form | The map in its JSON form |
| `secret_lookup` | `map`, `application` and `tokens` | For each token, a `lookup` or a `refusal` |
| `secret_write` | `driver`, `target`, `token` and `value` | The `state` |

Each native language has its resolvers in its own process, and gives the value only to
`secret_write`. The `target` has the fields `component`, `object` and `field`. The `detail`
of an error has `secret`, with the `reason` and the `delivery`. A program that starts the
bridge must send this request on the standard input.

The first three operations open no connection, so they are also available in a browser. A
browser cannot get or write a value, because a page is not a safe place for one.

## Rehearse with a map

A fixture target accepts each token. To include the maps in a check or a
rehearsal, add `agents` to the fixture. It has one map for each authority:

```json
{"agents": {"east": {"sources": {}, "secrets": {}}}}
```

The result is blocked if the agent of an authority does not permit a token. The
fixture does not call a resolver.

## Limits

- A deployment of an estate does not write to a device yet. Only `write_secret` does.
- The library has no client for a store.

[Rust](../../../crates/bigip-control/docs/index.md#use-secrets) ·
[Python](../../python/docs/index.md#use-secrets) ·
[Go](../../go/docs/index.md#use-secrets) ·
[Tcl](../../tcl/docs/index.md#use-secrets) ·
[Ruby](../../ruby/docs/index.md#use-secrets) ·
[JavaScript](../../js/README.md#use-secrets) ·
[TypeScript](../../js/typescript.md#use-secrets) ·
[C](../../c/docs/index.md#use-secrets) ·
[C++](../../cpp/docs/index.md#use-secrets) ·
[Java](../../java/docs/index.md#use-secrets) ·
[WebAssembly](../../wasm/README.md#find-the-source-of-each-secret) ·
[Design](../../../docs/design/secrets.md)

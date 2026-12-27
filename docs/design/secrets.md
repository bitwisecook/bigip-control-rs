# Secrets on BIG-IP

This page is part of the [design](workspace.md). Native bindings use tokens, resolvers and agent maps. A secret is a field of a [checked transaction](layers.md#edit-through-the-transaction). See the [binding workflow](../../bindings/protocol/docs/secrets.md), the [implementation status](#order-of-the-work) and the [device behaviour observed on BIG-IP 21.1](#what-a-device-does).

[Host providers](api/operations.md#secrets-and-sessions) · [Appliance adaptor](api/adaptor.md) · [Estate definition](estate-definition.md) · [Application schema](application-schema.md) · [Execution contracts](execution-contracts.md)

## Keep secret tokens at planning boundaries

Put the token in intent. Supply the resolver through the adaptor providers. The driver asks the resolver when it prepares an [admitted](../glossary.rst#term-Admission) operation that needs the secret. The plan and journal identify the token and operation.

<a id="secrets-flow-diagram"></a>

<!-- diagram: linked secret-flow -->

![A token passes to an admitted operation. The resolver supplies the value when the driver prepares the native request.](../guides/secret-flow.svg)

[Resolve a secret in Python](../../bindings/python/docs/index.md#use-secrets) · [Separation between providers and operations](api/operations.md#secrets-and-sessions) · [Diagram source](../guides/secret-flow.dot)

## Decisions

1. An intent, a plan, a snapshot, a digest and a journal contain a **token**. It says which secret to use, and never what its value is.
2. Only the **driver** calls a **secret resolver**. It gets the value for one write, immediately before that write. The program registers the resolver one time, in the providers of the adaptor, and the adaptor gives it to each driver that it opens. The adaptor, the agent, the orchestrator and the planner give the driver a token.
3. The resolver is code of the user, in the language of the program. The library supplies resolvers for environment variables, `.env` files, key and value files, and arguments.
4. **BIG-IP does the encryption.** The library never runs `f5mku`, never changes the master key, and never decrypts a value that the device encrypted.
5. The library refuses to write a secret to a field that BIG-IP keeps as clear text.
6. A private key is made on the device if possible. If the key must come from a store, it arrives encrypted with a passphrase that is used one time.
7. A rotation is an ordinary planned change, with stages, checks and a rollback.
8. The user maintains, beside the resolver, the map of an agent that serves more than one application.
9. The library puts no code on the device. iRules LX and iControl LX are not delivery methods.

## What the device protects

BIG-IP has a *unit key* that encrypts a *master key*. The master key encrypts passwords and passphrases in the configuration. They then start with `$M$`. This is Secure Vault, and `f5mku` is its tool. [F5: Secure Vault](https://techdocs.f5.com/en-us/bigip-16-0-0/big-ip-secure-vault-administration/what-is-secure-vault.html)

It does not protect all secrets. The pack gives each field one of these classes:

| Class | Examples | What BIG-IP stores | The library |
|---|---|---|---|
| `sealed` | Monitor password, RADIUS secret, key passphrase | `$M$` text | Writes it, then confirms that the device encrypted it |
| `key` | TLS private key | A file. With `security-type normal`, the default, it is [not encrypted](https://clouddocs.f5.com/cli/tmsh-reference/latest/modules/sys/sys_file_ssl-key.html). | Writes only an encrypted key, or uses a key that the device or an HSM made |
| `hashed` | Password of a local user | A hash | Writes it. Nothing can read it back. |
| `clear` | iRule, data group, iFile, iRules LX file, monitor send string | The text as it is | **Refuses it** |

A secret field with no known class is `clear`.

**One source for the classes.** The shared catalogue holds the class of each secret field, and how each source shows it: a REST field, a tmsh word, a line of an SCF. It also holds test vectors, which the offline tools of bigip-conf and the drivers of control both pass. The offline classification, rewrite and redaction of bigip-conf are for files only. They do not qualify a live writer, a holder of credentials, or the delivery of a callback, which each have their own tests.

Secure Vault has these limits:

- **Virtual Edition.** The unit key is a file in the same directory as the encrypted master key. A copy of the disk thus contains all that is necessary to decrypt every secret, and so does a UCS without a passphrase. Hardware keeps the unit key in EEPROM. On Virtual Edition, encrypt the disk and its snapshots outside the device, or keep the important keys in an HSM.
- **The disk.** Give a disk, a snapshot and a core file the same protection as the secrets themselves.
- **Administrators.** An administrator with a shell can decrypt each `$M$` value. Extensions from F5 [do this](https://github.com/F5Networks/f5-telemetry-streaming/blob/master/application/lib/utils/decryptConfValue.php).
- **Peers.** The members of a device group share the master key, but each member encrypts with its own salt. The `$M$` text of one secret is thus [different on each member](https://techdocs.f5.com/en-us/bigip-15-1-0/big-ip-secure-vault-administration/high-availablity-considerations/dsc-ha-same-master-key-techniques.html). Never compare this text.

## Where a private key comes from

Use the first row that is possible.

| Source | Where the key has been | Conditions |
|---|---|---|
| `hsm` | Only in the HSM. BIG-IP has a handle. | FIPS hardware or a network HSM |
| `device`, with ACME | Only on BIG-IP | BIG-IP 21.1 has an [ACME client](https://community.f5.com/t/automatic-certificate-management-with-acmev2-in-f5-big-ip/77193), and Vault PKI has an [ACME server](https://developer.hashicorp.com/vault/docs/secrets/pki/acme). Vault must reach port 80 for `http-01`. If BIG-IP also renews the certificate, the plan does not own its version. |
| `device`, with a signing request | Only on BIG-IP | All versions. The agent sends the request to the CA and installs the certificate. |
| `store` | In the store, in the agent, on BIG-IP | A key that other systems also use, or that the CA supplies |

**A key from the `device` is a clear file there.** The device makes it without a passphrase, also if the request asks for one. A backup and a copy of the disk then contain the clear key. A key from a `store` can stay encrypted on the disk, but it has been in more places. If the disk and the backups are not protected, use an HSM, or make the key in the agent and install it encrypted.

For a key from a `store`, the agent does these steps:

1. Make a random passphrase of 256 bits.
2. Encrypt the key with it, in memory, as PKCS #8 with AES-256. The device does not accept `scrypt`.
3. Upload the encrypted key, and install it with the passphrase. The key has `security-type password`, and Secure Vault encrypts the passphrase.
4. Give the same passphrase to the client SSL profile, which needs its own copy.
5. Overwrite the uploaded file with one byte, and confirm its size. The device keeps the file, and REST reports that it deleted the file but does not delete it.
6. Discard the passphrase. The store still has the original key.

Thus the upload directory, the key file and a backup never contain a clear key. This is also important after a deletion, because the device keeps the files of deleted keys for some time. This is how `f5mku` protects a private key: it protects the passphrase.

## Tokens

A token is a value of a field in an intent. It has two forms:

| Form | Who knows where the secret is |
|---|---|
| `{secret: checkout-probe}` | Only the resolver, or the map that the user maintains in the agent. |
| `{source: vault-prod, secret: "kv/shop/probe#password"}` | The intent gives the location. The agent has the source with that name. |

Use a name when one document must operate in more than one environment, or when the layout of the store is not for all readers of the plan. Use a source when the team that writes the intent also controls the location. The location can be a Vault path, the ARN of an AWS secret or an Azure URL. Only the resolver reads that text.

Each form can also have a `version`. With a version, a rotation is a change of the plan, and a rollback can name the previous version. Without one, the agent selects the version, and a rotation in the store does not change the plan.

A program with one resolver needs nothing more. An agent that serves more than one application has the rest in its map:

```toml
[sources.vault-prod]
kind = "vault"
address = "https://vault.shop.example:8200"
role = "bigip-west"
token_file = "/run/agent/vault-token"
allow = [{ application = "shop", locations = ["kv/shop/*"] }]

[sources.aws-prod]
kind = "aws-secrets-manager"
role = "arn:aws:iam::123456789012:role/bigip-agent"
allow = [{ application = "shop", locations = ["arn:aws:secretsmanager:*:secret:shop/*"] }]

[secrets.checkout-probe]
source = "vault-prod"
secret = "kv/shop/probe#password"
```

**The identity is in the source.** An intent selects a Vault role or an AWS IAM role by the name of a source. If each application has its own role, make one source for each role. The intent cannot give a role directly, because its author could then select an identity that has more permissions.

**The `allow` list is necessary.** Without it, the author of an intent can read each secret that the agent can read: they put the location in a field, and then look at the device. A source without the list permits nothing.

**The map contains no secret.** It can be in version control. It refuses a field such as `password` or `token`, and an account in a URL. A source gets its own credentials from a file, the environment or the identity of the host.

### How the three agree

The form of the token is the contract between the planner, the orchestrator, the agent and its driver. They compare it at three times, and each answer is without a value:

| When | Who asks | Question |
|---|---|---|
| Plan | The planner | Is each secret a token, in a field that the device protects? `Plan::secrets()` then lists the tokens for each agent. |
| Before the first write | The orchestrator asks each agent | `check_secret`: do you have this source or name, is it permitted for this application, and does the source give it now? |
| Before each write | The same | The same question again, because a map can change. |

An agent that does not know tokens refuses them. It thus never writes a token to a device as if the token were the password. The refusal names the token, so the user knows which entry to add to the map.

In a program with one process, all of them are in the same memory, and the token has little effect. The contract is the same, so an operator can move the agent to another machine and change no document.

**The other direction.** An observation also goes into the journal, so it must not contain a value or `$M$` text. The agent returns the token of its last write if the device still has that secret. For a value that it did not write, the agent can make a name, and keep the `$M$` text for a rollback itself. Two secrets with the same long value have `$M$` text with the same end, so this text can show that two objects share a password. If it can do neither, the object is not restorable, and the plan stops before the first write.

## The path of a value

```mermaid
flowchart LR
  subgraph planning[Planner and orchestrator]
    plan[Plan: tokens only]
  end
  subgraph site[Agent near the device]
    adaptor[Adaptor]
    subgraph driver[Driver]
      resolver[Resolver<br/>of the user]
      value[Value in memory]
    end
  end
  store[(Vault or other store)]
  subgraph device[BIG-IP]
    mcpd[mcpd] --> sealed[Encrypted field or key]
  end
  plan -- token --> adaptor
  adaptor -- token --> resolver
  resolver -- location --> store
  store -- value --> value
  value -- body of one HTTPS request --> mcpd
```

| Permitted | Not permitted |
|---|---|
| The body of an iControl REST request, with a verified TLS certificate | A connection with `verify_tls` off. A test fixture on this host can have a certificate that nobody signed, only when the test sets `BIGIP_REST_TEST_INSECURE=1`. A driver of the program sends a secret only when it says that it verifies the certificate. |
| The standard input of `tmsh` through SSH | A command line, a URL, a header, `util/bash`, or tmsh through REST |
| One request for each change that has a secret | A REST transaction |

**Command lines.** The audit log of the device hides the value of a secret field. But the process list and the system journal have the full command line. Thus a tmsh command with a secret goes to tmsh only as input over SSH, and qualification refuses it over REST. A merge sends its text as input over SSH, if the account has a shell. If the text has a secret that the device has not encrypted, qualification refuses the merge over REST and for a tmsh login shell, because both put the text in a command. The codec marks each step that holds a secret, from the catalogue. Code, such as an iRule, and text that the parser cannot read can hold a secret that no field name shows, so the codec marks them the same way. The driver sends what it gets, and knows nothing of secret fields.

**Exchanges of the program.** The library cannot see the TLS of an exchange that the program writes. Thus such an exchange gets a secret only when the program says that it verifies the certificate of the appliance: `verifies_tls` in Python, C++ and Ruby, `bigip_exchange_set_verifies_tls` in C, `TransportVerifiesTLS` in Go, `verifiesTls` in Java and JavaScript, and `-verify_tls` in Tcl. The default is false.

**Login is not protection.** A session that authenticated does not prove that its carrier protects a payload. Qualification checks the login and the protection of the secret payload as two separate facts.

**REST transactions.** The device gives the commands of a transaction, with their values in clear text, to its user. It does so also after the transaction is complete, until someone deletes the transaction. Thus qualification refuses a token, or a value in a secret field, in a REST transaction.

**The full path is qualified, before the switch.** Qualification looks at the command, the carrier, the logs and the audit, and what the device keeps or returns. One tmsh command without a secret can go through `exec`, standard input or a shell over REST, and each path qualifies differently for a secret. WAF through a shell uses a command line and needs its own evidence. Thus the planner selects the switch after it knows which steps hold a secret:

- A profile with a secret can be staged in a generation that was authorised, then switched by reference.
- A write of a secret in place needs its own evidence of the effect and of the inverse.
- A secret field goes through the same admission as every other field.

**Five things that are not the same.** A grant of a credential, a reference to a secret of the configuration, a sealed value for a rollback, the proof of a version from a provider, and a reference to content. Each has its own type.

- The resolver of the driver, in the worker, resolves the exact version that was authorised, for the principal, target, purpose and field of the admitted operation.
- A value that the process supplied in memory cannot be resumed by a remote worker. That worker needs a new grant.
- A resolver or a broker that the host injects can do a protected operation without giving the value to the caller.
- A shared login handle is a bearer credential. It is an opaque reference to a broker, with an expiry, revocation and the scope of a principal or authority, not a token in a document.
- Login credentials and UCS passphrases get the same protection as secrets of the configuration: no format, serialisation, equality, hash, exception stack or nested inspection shows them.
- The name of an `SnmpCommunity` of DO is the community string, which is a secret. A preview, a draft and a journal have only the number of communities, and names such as `hidden-1`. They have no hash, because a person can guess a short string and compare it.

**Redaction before anything is public.** A problem, an audit, a cause, a trace, an exception of a callback and an answer of the bridge are redacted before they leave the layer. A redacted message can still show a request through a foreign exception or its state. Thus a foreign exception of a driver or a resolver is the native cause only in the same process, for the handler of the program. Its text never goes into `message`, a log, the journal, an audit or an answer of the bridge: these keep only its class and its redacted text. The raw material stays behind a reference to evidence with its own authorisation. The same rules apply to archives, policy documents, command output and before-images.

**The bridge.** A value crosses a process boundary only in a protected path, never in a document. The target is a native callback of the binding, in the same process. Until the bindings have [native sessions](async-calls.md#what-changes-in-the-bindings-now), the bindings that use the bridge, as [the bindings](../../bindings/README.md) list them, send the value of a secret in the request on the standard input of the bridge. It is never in an argument, an environment variable, a file or a log, and each process has one request. This is a known gap. A compatibility process for Go without cgo keeps these limits.

**Files.** A file goes by the policy of its source and its sensitivity. A URL that the worker serves needs an approved origin that the device can reach, a short life, a token for one use and a digest. A check of the size is weaker evidence. A protected artefact needs a transfer path and a retention policy that suit it.

## Types

The types that are safe in a document live in `bigip-call`. The planner, a rehearsal and the browser can use them. `secret::tokens` finds each token in the fields of an object, and refuses a value that is not a token:

```rust
/// Serialises as `{"secret": "checkout-probe"}`, with an optional `source` and `version`.
pub struct SecretToken { /* private */ }

/// The sources, their `allow` lists and the named secrets. It has no value.
pub struct SecretMap { /* private */ }

/// What a resolver gets: the location, the version and the settings of the source.
pub struct SecretLookup { /* public fields */ }
```

`bigip-secrets` has the type that holds a value, and the resolvers. The value has no `Clone`, `Serialize`, `Deserialize` or `PartialEq`. `Debug` writes `SecretValue(hidden)`. The memory is cleared when the value is dropped. The planner and the orchestrator do not use this package.

```rust
pub struct SecretValue(Zeroizing<Vec<u8>>);

pub trait SecretResolver: Send + Sync {
    /// `None` if this resolver does not have the secret.
    fn resolve(&self, lookup: &SecretLookup) -> Result<Option<SecretValue>, ResolverError>;
}
```

`bigip-device` will have the type for text that the device encrypted:

```rust
/// The `$M$` text of one field, on one member. Only that device group can use it.
pub struct Sealed { /* private */ }
```

Three rules apply to these types:

- A digest of a password is not a version, because a person can guess the password and compare the digest.
- The driver refuses a value that is empty or starts with `$M$`. The device reads the first as no password, and the second as encrypted text.
- Managed languages cannot clear a string. Thus a resolver can also return `bytes`, `[]byte`, `byte[]` or `Uint8Array`, and the library clears its own copy.

### The resolver

The program gives the resolver to the adaptor, one time. Only a driver calls it:

```python
class VaultSecretResolver:                          # a class of the user
    def resolve(self, lookup):
        return read_vault(lookup.location, lookup.version)

with Adaptor.open(drivers, providers=Providers(secrets=VaultSecretResolver())) as adaptor:
    device = adaptor.device("east-a")
    with device.transaction() as tx:
        probe = tx.edit(ltm.MonitorHttp.key("/Common/probe"))
        probe.password = SecretToken("kv/shop/probe#password", source="vault")
        outcome = tx.commit()
    print(outcome.secrets)                          # encrypted or not_shown, for each field
```

The same interface serves each size of installation:

| Program | Resolver in the providers |
|---|---|
| A script for one device | `EnvSecretResolver`, or a class of the user |
| An agent for one application | The same. The tokens of the plan go to it. |
| An agent for more than one application | `SecretAgent.for_application(name)`. It finds the token in the map, applies the `allow` list, and then calls the resolver for that kind of source. |

`SecretAgent.check` gets the value and discards it. A store can show the metadata of a secret to an identity that cannot read the secret, so only a read proves that the write can get its value.

**Nothing or an error.** A resolver that does not have the secret returns nothing, and a chain asks the next one. A resolver that fails stops the chain. If it did not, a store that is not available could cause a write of an old value from a file. Across the ABI the outcomes are typed: found, absent, denied, unavailable and cancelled.

**Memory.** The library keeps a value in a buffer that it owns and clears. The ABI says who owns each buffer, when it moves and when it is destroyed. A managed runtime, or an HTTP client of the caller, can keep copies. Thus the promise that a test can verify is only that the library clears its own storage.

The library supplies no client for a store. The user already has one, with its own identity and renewal. The [provider contract](api/operations.md#secrets-and-sessions) adds leases for the durable agent.

An error has a [reason code](../../bindings/protocol/docs/secrets.md#reasons) and the token. Its message never contains the value or the text of the store.

**Languages.** Each language calls the resolver in its own process. The map, the rules for a value, the write and the check after it are in Rust only, so all languages give the same answer. A value crosses to Rust only in the request that writes it, and never comes back. A browser has the map and the lookup, but no resolver.

**A driver of the user.** The user can write a driver with another HTTP client. It is the transport in Rust, a class with a `send` method in Python, C++ and Java, a function in C, JavaScript and TypeScript, a command in Tcl, a block in Ruby, and an `http.RoundTripper` in Go. The library calls it in the same process. Ruby, JavaScript, TypeScript and Go use a native module for this, and the bridge for all other drivers. The resolver comes from the providers of the adaptor, and the library puts the value in the request. The text of an error in the driver stays out of the message, because it can contain the request.

## Adaptor

These functions are for one device. The first three only read.

| Function | Result |
|---|---|
| `key_store()` | Where the unit key is (`hardware`, `host`, `file`), an identity of the master key to compare with the peers, whether export of keys is on, and the fields that the device cannot decrypt |
| `secrets()` | Each secret on the device: object, field, class, source, users, and `sealed`, `clear` or `broken`. Never a value. |
| `check_secret(token, field)` | The class of the field, the limits of the connection, the state of the peers, and each blocker |
| `create_key(request)` | A key that the device or the HSM made, and its signing request |
| `install_certificate(key, chain)` | Refuses a certificate that does not match the key |
| `export_key(key, sink, grant)` | Gives a private key to a `SecretSink`. See [off the device](#off-the-device). |

```python
with Adaptor.open(drivers, providers=providers) as adaptor:
    device = adaptor.device("east-a")
    store = device.key_store()
    print(store.unit_key)                       # UnitKey.FILE on Virtual Edition
    for held in device.secrets():
        if held.state is not State.SEALED:
            print(held.object, held.field, held.state)
```

**A secret is a field.** A program sets a secret field of a transaction to a token, never to the value, and retires a secret by a clear or a delete in a transaction. The value thus exists only in the driver, and the caller cannot print it by accident. The outcome gives `encrypted` or `not_shown` for each secret field.

**Inputs of an iApp.** The inputs of a classic iApp or an iApps LX block are one secret document. The preview has only its token, and the template decides where each value goes. Thus the library cannot tell if a double quote or a backslash in an input reaches a field that BIG-IP stores wrongly, such as the password of an HTTP monitor. The preview says so in `warnings`. For a classic iApp, each plan with such inputs has the warning. For an iApps LX block, the template names its inputs, so only a plan with an input that has the name of a secret has it, for example `password`. An input of the type `JSON` can have a secret under another name, and then there is no warning. A warning blocks nothing. A program that has the value can check it before it gives the token.

**Confirmation.** After each write, the adaptor reads the field again. A field that shows `$M$` text is `encrypted`, and clear text is an error. Some fields are not shown. For these, a later step uses `sys crypto encrypted-attributes`, which lists each encrypted field and says if the current master key can decrypt it. The adaptor will read this list on every member.

**Which version is on the device?** A plan shows how it knows:

| Evidence | Used for | Effect |
|---|---|---|
| `proved` | A certificate and key, by public key | Compare as usual |
| `recorded` | A password that the journal says this library wrote, with no later change to the object | Treat as equal, and show the word `recorded` |
| `unknown` | All other cases | Write the version again. This is safe to repeat. |

**Reads.** Every ordinary read replaces a field of class `sealed`, `key` or `hashed` with `Opaque`. After a connection sent a secret, each error on it keeps its status and codes, and loses the text of the device. The device can repeat the value in a later answer, for example when a value is not valid for its field.

## Estate

The estate continues to [contain no credentials](estate-definition.md#all-items), and it gets no question about secrets. A plan has only tokens, so it is safe to store, send and review. The program gives the resolver to the driver of each agent:

```python
agent = SecretAgent(SecretMap.loads(Path("agent.toml").read_text()), {"vault": VaultSecretResolver()})
for authority, tokens in estate.secrets(manifest).items():   # what each map must contain
    for token in tokens:
        agent.check(manifest["application"], token)

driver = IControlRest(host, user, password, secrets=agent.for_application(manifest["application"]))
```

A rehearsal accepts each token. To include the maps, give the fixture a map for each authority in `agents`. The check is then blocked if an agent does not permit a token.

**Rules.** A [`Change`](estate-definition.md#rules-of-the-user) gets a list `secrets`, with the field, token and class of each secret. The device gets the fact `unit_key`. An organisation can then write its own policy:

```python
def payment_keys(change):
    return [f"{s.token} must come from hsm-prod" for s in change.secrets
            if s.token.reference.startswith("pay-") and s.token.source != "hsm-prod"]
```

The core has these rules:

| Fault | Example of the message |
|---|---|
| The field is `clear`. | `/Shop/auth-rule keeps its text in clear, so it cannot contain api-token` |
| The members have different master keys. | `edge-a and edge-b have different master keys` |
| The device has fields that it cannot decrypt. | `edge-b cannot decrypt 3 fields, so the next load of its configuration can fail` |
| The secret expires before the rollback window closes. | `db-monitor expires in 1 h, and the release can roll back for 24 h` |
| The connection does not verify TLS. | `the connection to edge-a does not verify its certificate` |

**Groups.** For a group with a configuration authority, the agent writes to one member. Config sync moves the secret, and the agent confirms it on each member. For `group -sync none`, the agent writes to each member, and all of them get the same version.

## Application

The [secret value](application-schema.md#values) does not change. An application gives a [token](#tokens):

```yaml
client-tls:
  kind: ltm/profile/client-ssl
  role: edge
  spec:
    certificate: {secret: checkout-tls}
```

Each agent maps the name for its environment. Staging and production thus use one document:

```toml
[secrets.checkout-tls]
source = "vault-pki"                   # the agent asks the device for the key
secret = "shop-prod"

[secrets.partner-tls]
source = "vault-prod"
secret = "kv/shop/partner-tls"
```

A Declarative API application takes the same tokens in its resource properties, and each token needs a version. The driver puts the value in the one request that it sends. BIG-IP does not report which version it has, so:

- a lost reply stays in doubt, also after a restart without a resolver, and the library does not send the request again
- an acknowledged write commits, and its readback lists the field as unconfirmed
- a new request with the same version sends the declaration again
- a replacement of an application with an encrypted field has no inverse, and the plan must accept it

### Rotation

**A certificate and key** get new objects, with the version in their names. The old pair does not change:

1. Create `checkout-tls.v13` beside `checkout-tls.v12`.
2. Change the link in the profile, one stage at a time.
3. Connect to each listener, and compare the served certificate with the public key in the facts.
4. Keep `v12` through the rollback window. A rollback changes the link back, and no secret moves.
5. Delete `v12`, then revoke it in the store.

**A password** changes in its place. The server must accept the old and the new password during the change. Before the write, the agent saves the `Sealed` text of the old value in the encrypted journal. A rollback acquires the previous version from the store. If the store no longer has it, the agent writes the `Sealed` text back to the same device group. If neither is possible, the step is [irreversible](planning.md#step-kinds), and an operator must approve it.

**A compromised secret** has its own release strategy. It does not wait for a rollback window, and it revokes the old version at the end of the last stage.

A credential that lives for minutes is not for device configuration, because each renewal is a change, a save and a sync. Use a version that lives longer than the rollback window.

## Off the device

| Need | Function |
|---|---|
| Remove a secret | `retire_secret`, after its last user is gone |
| Undo a change | `Sealed`, on the same device group only |
| Put an existing **password** in the store | Rotate it. The store makes a new value. There is no export, because it would need the master key. |
| Put an existing **private key** in the store | Issue a new certificate, with a key from the device. Only if that is not possible, use `export_key`. |

`export_key` has its own permission, and an approval that names the key and the destination. It streams to the sink and returns only a fingerprint. If `sys crypto allow-key-export` is `disabled`, it stops. It never changes that setting.

**Backups.** A UCS contains private keys and the keys for the trust between devices. On Virtual Edition, it also contains the unit key and the master key, so it must have a passphrase. The `.tar` file beside a saved configuration contains the same private keys, but not the master key. Through REST, a backup must have a passphrase. The request body contains it, and the answer repeats it. Through SSH, a passphrase would be on a command line. Thus that archive has no passphrase, and the library deletes it from the device after the copy, also if the copy fails.

## Code on the device

| | iRules LX | iControl LX (iApps LX) | Agent beside the device |
|---|---|---|---|
| Can give a secret to a TLS profile, monitor or AAA server | No. It gives values to an iRule only. | Yes, through local REST | Yes |
| The credential for the store is | Usually in a workspace file, as clear text | On each device. The extension must protect it. | In the identity system of the host |
| Encrypts with Secure Vault | No documented function | [Creates a temporary RADIUS object](https://github.com/F5Networks/f5-appsvcs-extension/blob/main/src/lib/tag/secretTag.js) to get `$M$` text, because BIG-IP has no direct API | Not necessary. The device encrypts the field. |
| If the store is not available | Connections wait, and then fail. The [default limit is 3 s](https://community.f5.com/kb/technicalarticles/irules-lx-sideband-connection---handling-timeouts/287491). | The old value stays | The old value stays |
| Two members | Each process has its own copy | Two writers for one configuration | One writer |
| Maintenance | [Node.js 6.9.1](https://techdocs.f5.com/en-us/bigip-21-1-0/big-ip-release-notes/upgrade-nodejs.html) in version 21.1 | An upgrade or a UCS restore [can lose the package](https://cdn.f5.com/product/bugtracker/ID929213.html) | Ordinary software |

An agent beside the device has the advantages of an extension: it can run in the site, open only outgoing connections, and renew without an operator. It uses the [agent protocol](execution-contracts.md#separate-orchestrator-and-agent-processes) that the design already has.

**A value that an iRule must have.** Sometimes an iRule must have a token, for example to sign a request. First, ask if the application can sign the request. If not, use this pattern:

- An internal virtual server connects to the store. Its server SSL profile has a client certificate, with a key that the device made. The store authenticates that certificate. Thus no credential is in the iRule or in the workspace.
- The iRule gets a token with a short life, and keeps it in memory only. It never writes it to a log, a data group or a static variable in the configuration.
- The application decides what happens to a request when there is no token.

The estate can describe and place these objects. The library does not supply the code.

## Providers

The core depends on no store. A resolver is code of the user, and the library supplies the five that need no store. This page thus has no list of stores: each store that has a client library, a command or a mounted file is possible.

Two optional packages can supply the usual cases later:

| Package | Covers |
|---|---|
| `bigip-secrets-vault` | HashiCorp Vault and OpenBao |
| `bigip-secrets-command` | Each store that has a command, such as 1Password, AWS, Azure, Google Cloud and CyberArk. The command gets the name and version, and writes the value to its standard output. |

## Order of the work

| Step | Contents | Writes to a device |
|---|---|---|
| 1, in the code | Tokens in plans. Refusal of a value in a secret field of a plan or an observation. `check_secret` between the orchestrator and its agents. Errors without the text of the device. Passphrase and deletion for backups. | No change to the configuration |
| 1, remaining | Field classes from the pack, in place of the names of the fields. `Opaque` in ordinary reads. Deletion of a backup and of each finished transaction through REST. | No change to the configuration |
| 2 | `key_store()` and `secrets()`, in all languages, and their rules in the estate | No |
| 3, in the code | The resolvers, the option of the driver and the map of the agent, in all languages. The tokens of a plan for each authority. The maps in a rehearsal. Drivers of the user in all languages that connect to a device. | No |
| 3, remaining | The two optional packages. | No |
| 4 | `create_key`, `install_certificate`, and rotation of a TLS pair | Yes |
| 5, in the code | Protected secret fields use checked REST transactions. | Yes |
| 5, remaining | The worker of the estate that uses it. The check on each member. The rollback with `Sealed`. The durable admission and the attributed proof of the other checked writes, for a secret field too. Tests with a dummy secret and a fixture transport show that qualification refuses an unprotected path before any send, and that a device error that repeats the value is redacted. | Yes |
| 6 | Keys from a `store`, then `export_key` | Yes |

Steps 1 and 2 are useful alone: they show which secrets of an estate have no protection.

## What a device does

These are results from BIG-IP 21.1, without a peer. The tests of `write_secret` ran on two builds of it, with the same results, and all the others on one. Each test wrote a literal that is easy to recognise, and then searched for it. Do the tests again on each main version that you use.

| Question | Result | Effect on the design |
|---|---|---|
| Which logs contain a secret after a write? | The audit log hides the value of a secret field, through REST and tmsh. It shows the text of iRules, data groups and monitor send strings, and a secret in a field that is not for a secret. The system journal has each command line. | Write only to a field for a secret. Use no command line. |
| Does a qkview contain secrets? | It has the text of `clear` fields. It has no value of a `sealed` field and no clear private key. | The class `clear` is correct. |
| Does REST give `$M$` text? | Yes. The text is different after each write. | `write_secret` can confirm the encryption. |
| Does the device accept its own `$M$` text? | Yes, on the same device. It refuses `$M$` text that it cannot decrypt. | `Sealed` can undo a change. |
| Does the device tell the user about a wrong field? | REST ignores an unknown field. It refuses the change only if there is no other field. tmsh refuses an unknown option, but writes its value in clear to the audit log, the system journal and the history of the user. | `write_secret` sends one field in each change. Through SSH, it first sends the option without a value, which tells if the option exists. It sends the value only after the answer that the value is missing. If the device accepts the option without a value, or the answer is lost, the run stops and says that the check may have changed the field. |
| Does `write_secret` encrypt the field? | Yes, for a monitor, a RADIUS server and an SMTP server, through REST and through SSH. The value was not in a log, an error, a history file or a list of processes. | Step 5 is correct for these kinds. |
| Does a driver of the user operate? | Yes, in each binding that connects to a device. Each driver read a pool and wrote a secret, and the device encrypted it. | The TLS library of the user must agree with the device. See [Native modules](../build-bindings.md#native-modules-for-your-own-driver). |
| Does `encrypted-attributes` show a new field? | Immediately. | `secrets()` can use it. |
| Is the master key visible? | `show sys crypto master-key` gives a hash of the current and the previous key. | `key_store()` can compare the members. |
| Which encrypted keys are accepted? | PKCS #8 with PBKDF2, and the older PEM encryption. Not `scrypt`. A client SSL profile needs its own passphrase. | See [Where a private key comes from](#where-a-private-key-comes-from). |
| Is an uploaded file deleted? | No. REST reports a deletion that does not occur. A new upload with the same name replaces the file. | The agent overwrites the file and confirms its size. |
| Can one transaction rotate a TLS pair? | Yes: the key, the certificate and the profile together. | Step 4 can use one transaction. |
| Does a transaction keep its values? | Yes, also after it is complete. | No token in a transaction. Delete each transaction. |
| Can REST delete a UCS? | Yes. | The library can delete a backup after the copy, through REST too. |
| Does the device write the passphrase of a UCS to a log? | No log or list of processes had it. The answer of REST has it. | The errors and the logs of the library do not contain that answer. |
| Does a saved configuration have private keys? | The text file does not. The `.tar` file beside it does. | Treat the `.tar` file as a backup. |

Open questions:

1. Is the hash of the master key equal on two members, and does a new encrypted field show on each member after a sync?
2. Does the ACME client operate with Vault PKI? Does it renew a certificate without a request, and what does it sync to the peer?

### Roles

Each test used an account with one role and permission for all partitions.

| Operation | Roles that can do it |
|---|---|
| Write a sealed field of a monitor that exists | Administrator, Resource Administrator, Manager, Application Editor |
| Confirm that it is encrypted | Administrator, Resource Administrator. The other roles see `****`, thus `outcome.secrets` gives `not_shown` for the field. |
| Install a key | Administrator, Resource Administrator, Certificate Manager. But only Administrator can upload the file, thus the test with the other two roles stopped at the absent file. |
| Read `encrypted-attributes` | Administrator, Resource Administrator |
| Read the hash of the master key | Administrator, Resource Administrator, Certificate Manager, Auditor |
| Save a UCS, use `bash` | Administrator |

Operator, Auditor and Guest cannot write a secret. An agent that only rotates the passwords of monitors can thus have the role Manager. An agent that must also confirm the encryption needs Resource Administrator.

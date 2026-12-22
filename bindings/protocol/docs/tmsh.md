# tmsh

[Offline protocol version 1](README.md) · [Manual index](../../README.md)

`tmsh_read` reads any component of tmsh, and `tmsh_change` changes the device. There is
no list of permitted components. If the software, licence or platform of the device does
not have a component, the error has the message of tmsh. Each native binding has the two
operations, over SSH and over iControl REST. An archive and a browser have none.

| Language | Read | Change |
| --- | --- | --- |
| Rust | `driver::tmsh::query::Query::run` | `tmsh::Writer` |
| Python | `Adaptor.tmsh` | `tmsh.Writer` |
| Go | `Adaptor.Tmsh` | `Adaptor.TmshWriter` |
| JavaScript, TypeScript | `TmshDriver.read` | `TmshDriver.writer` |
| Ruby | `TmshDriver#read` | `TmshDriver#writer` |
| Tcl | `Adaptor tmsh` | `Adaptor tmsh_run`, `tmsh_transaction`, `tmsh_merge` and `tmsh_edit` |
| Java | `TmshDriver.read` | `TmshDriver.writer` |
| C | `bigip_driver_tmsh_read` | `bigip_driver_tmsh_run`, `bigip_driver_tmsh_transaction` and `bigip_driver_tmsh_merge` |
| C++ | `Driver::read` | `Driver::writer` |

## Read a component

| Field of `query` | Meaning |
| --- | --- |
| `action` | `list` reads configuration, and all properties if there are no arguments. `show` reads the state or the statistics, with exact numbers. `help` reads the manual page. |
| `component` | For example `ltm pool`. A module such as `ltm` selects all its components, and `/` selects all modules. |
| `name` | One object. A pattern is refused. |
| `pattern` | The objects that agree with a pattern, such as `/Common/web*`. |
| `folder` | The objects in this folder and in the folders below it. |
| `arguments` | What follows the name, for example names of properties. |
| `without_defaults` | Leaves out the settings with a default value, as a saved configuration does. |

Without a name and a pattern, a query reads the objects in all folders.

The result has the `text` of tmsh, its `warnings`, and the `options` that the library
added. If the text is objects, `entries` has the `header`, `name`, `body` and `settings` of
each one. If it is a table or other text, `entries` is `null`. The text can contain
encrypted passwords, so do not write it to a log.

## Change a device

**Only the role of the account limits a change.** A program must make a writer
explicitly, except in Tcl, where each change has its own method.

| Change | Result |
| --- | --- |
| `run` | Sends one command, with any verb of tmsh. `save-to-file` writes the output of a `show` to a new file in `/shared`. tmsh accepts it only for some components, such as `sys connection`. |
| `transaction` | Sends commands that the device applies together or not at all. Each one must create, modify or delete one object. |
| `merge` | Merges configuration text. This is the way to send an iRule. |
| edit | Reads one object, gives its text to your function, and merges the result. It is not an operation, because each binding does it with a read and a `merge`. |

The mode `validate` finds the errors of a transaction or a merge, and changes nothing. The
mode `apply` makes the changes.

- The library sends each change one time. It does not read the objects before or after.
- It does not save the configuration. To save it, run `save` with the component
  `sys config`.
- The limit for one change is 30 seconds. Set a longer one for a long command, such as
  `install`.
- tmsh reports success also if no object agrees with a `pattern`. Read the objects with the
  same pattern first.
- An edit and a merge add and change settings. To remove a member of a list, run a `modify`
  with `delete` or `replace-all-with`.
- `from-editor` and `prompt-for-password` are refused, because tmsh then waits for a person.

### Arguments

A string is one name, option or value, and the library adds the necessary quotes. An array
is a list or a group of settings, which tmsh has in braces. This is
`modify ltm pool /Common/web members add { 192.0.2.1:80 { description "web server 1" } }`:

```json
{
  "verb": "modify", "component": "ltm pool", "name": "/Common/web",
  "arguments": ["members", "add", ["192.0.2.1:80", ["description", "web server 1"]]]
}
```

### Secrets

An argument can be a `SecretToken`, after an option such as `password`. The driver gets the
value from its resolver immediately before it sends the command. **Only SSH accepts a
secret**, because the process list of the device shows the commands that iControl REST runs.
For the same reason, do not put a secret in a merge over iControl REST.
[Rules for secrets](secrets.md)

### Delivery

A failed change has one of these values, and the message of the device or of the connection:

| Delivery | Meaning |
| --- | --- |
| `NotSent` | The device did not get the change. |
| `Answered` | The device refused the change. |
| `MaybeDelivered` | The result is not known. Read the objects before you send another change. |

The envelope has it in `error.detail.tmsh.delivery`. An error without this field is an
invalid request, which the library did not send.

## Device version

The tests on a device use BIG-IP 21.1.0.4. The library finds the options that a component
accepts, and does not select them by the version.

# Test data

The tests of every language use these files.

| Files | Contents |
| --- | --- |
| `objects/` | A checkout application as configuration text and as REST replies, the edits to it, and the expected report |
| `estate/` | An estate with two sites, its release plans and a rehearsal |
| `secrets/` | Files with test secrets, and the value that each resolver must find |
| `errors/` | What a program gets for each failure of each route, for the error tests of the bindings. `crates/control/tests/error_matrix.rs` writes it. |
| `overlays/` | Private catalogues with capabilities that no device has qualified, for `tools/test-overlay-fixtures.sh`. They are no evidence of a device. |
| `profiler/` | iRule traces, bytecode records and timing replies |
| `archives/` | A small UCS that `gpg --symmetric` encrypted. The passphrase is `dummy pass 1`. |
| `as3-deployment/` | A declaration, a request for FAST, and the replies of a device without the tenant. Each line of `replies.tsv` has the method, the path without the query, the status and the body. |
| `archive-objects.scf`, `checkout.scf` | Saved configurations for the archive readers |
| `lists.scf` | Fields that hold a list: words, numbers, networks, and an empty list |

## BIG-IP 21 output

These files have the format and the counters of real BIG-IP 21 output. The
names of the objects and the accounts are invented. The addresses are
reserved for documentation.

| Fixture | Contents |
| --- | --- |
| `rest-stats.jsonl` | Two iRule stats responses and one connection stats response |
| `fence-responses.txt` | Four errors: a name that already exists, an iRule that does not compile, an iRule that does not exist and a role without access |
| `profiler-responses.txt` | The error for a second iRule profiler |
| `tmsh-virtual.txt` | One virtual server from `tmsh list`, and a marker for the start of the next stanza |

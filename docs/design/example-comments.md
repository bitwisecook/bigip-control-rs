# Comments in examples

This page has the rules for the comments of every example: the files in an `examples` folder, and the code blocks in the manuals and guides. Library code has few comments, and these rules are not for it.

The reader is a programmer who knows the language and does not know this library. The comments take that reader through the example, one step at a time.

## Show the starting state, operation and result

The explanation belongs beside the operation that has the effect. Identify the source, the call and the resulting state in the first few lines. Link the public definition for a reader who needs the full contract.

<a id="example-comments-flow-diagram"></a>

<!-- diagram: linked observation-flow -->

![A concise example identifies its source, observations, draft and preview. If it executes a change, identify that step explicitly.](../guides/observation-flow.svg)

[Read the Python management guide](../../bindings/python/docs/index.md#read-the-checkout-configuration) · [Review an example with a fixture](../../bindings/python/docs/stack-examples.md#commit-and-revert-a-canary-on-simulated-devices) · [Diagram source](../guides/observation-flow.dot)

## Rules

1. **Start with the purpose.** The first comment tells what the program does, what it needs, and if it changes the device.
2. **Put one comment before each step.** A step is a group of lines with one result. Do not put a comment on each line.
3. **Tell what happens on the BIG-IP, and why.** Do not tell what the syntax does. The reader can see that a loop is a loop.
4. **Tell what the reader sees.** If a step prints a result, tell what the result means.
5. **Tell when a step reads from the device.** Tell also when it does not, because links and values come from the view.
6. **Tell which errors are normal,** and what the program does then.
7. **Use short sentences.** An instruction has a maximum of 20 words. A description has a maximum of 25 words.
8. **Put one instruction or one fact in each sentence.**
9. **Use the active voice and the present tense.** Write "The device refuses the change", not "The change will be refused".
10. **Use one word for one meaning.** Use the words in the table, and no other words for the same things.
11. **Use British spelling:** authorise, behaviour, catalogue, licence (noun).
12. **Do not use contractions, idioms or Latin abbreviations.** Write "for example", not "e.g.".

| Use | For | Do not use |
| --- | --- | --- |
| virtual server | an `ltm virtual` object | VIP, listener, vs |
| read | get data from the device | fetch, pull, grab |
| load | read a set of objects into a view | import, slurp |
| view | the objects of one load | snapshot, cache |
| follow | go from an object to a linked object | traverse, walk, dereference |
| change | write to the device | mutate, tweak, push |
| preview | show a change before the write | dry run, plan |
| make sure | verify a condition | ensure, check that |
| certificate and key | the two files of a pair | cert, privkey |

The style is that of ASD-STE100, Simplified Technical English. The names of BIG-IP and of this library are technical names, so you can use them.

## Model example

Each language has this example, with the same steps and the same comments. Only the code is different.

```python
"""Show the certificate and the key of each client SSL profile of a virtual server.

The program reads a UCS archive. It does not connect to a device, and it changes nothing.

    python certificate_path.py backup.ucs /Shop/checkout
"""

import sys

from bigip_control import Adaptor, ArchiveDriver, Connection
from bigip_control.errors import BigipError
from bigip_control.model import ltm

if len(sys.argv) != 3:
    sys.exit("usage: certificate_path.py ARCHIVE VIRTUAL_SERVER")
archive, name = sys.argv[1:]

# Open the archive as a device. A live device uses the same steps after this one.
driver = ArchiveDriver(Connection.file(archive), format="ucs")
device = Adaptor.open({"backup": driver}).device("backup")

# Load the virtual servers and all the objects on the two paths.
# This is the only step that reads. The steps after it use the view.
view = device.load(
    ltm.Virtual,
    follow=["profiles.cert_key_chain.cert", "profiles.cert_key_chain.key"],
)
server = view.get(ltm.Virtual, name)
if server is None:
    sys.exit(f"{archive} has no virtual server {name}")

# A virtual server can have many profiles, for example TCP and HTTP.
# Use only the client SSL profiles, because they hold the certificates for clients.
for profile in server.profiles.of(ltm.ProfileClientSsl):

    # A profile can have more than one pair, for example one for RSA and one for ECDSA.
    for entry in profile.cert_key_chain.values():
        # Follow the links to the certificate and to the key.
        certificate, key = entry.cert, entry.key
        if certificate is None or key is None:
            continue

        # Show the serial number. The library reads it from the certificate file.
        print("certificate", certificate.name, certificate.serial_number)

        # Compare the public key of the certificate with the public key of the key.
        # A key with a passphrase gives an error, because the archive does not show its public key.
        try:
            print("the pair matches" if certificate.matches(key) else "the pair does not match")
        except BigipError as error:
            print("no answer:", error.code)
```

## Before you commit an example

- Read only the comments, from the first to the last. They must tell the full story.
- Run the example. The test of each example compares its output with a saved result.
- In a manual, include the code from the example file. If a block has only a part of an example, keep the comments of that part.

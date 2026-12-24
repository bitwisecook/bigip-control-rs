# SPDX-License-Identifier: MIT

"""Check that an agent can supply the secrets of a plan.

The program shows the size of each secret, and never the secret. It does not connect to
a device.

    python agent_secrets.py agent.toml manifest.json
"""

from pathlib import Path
import json
import sys

from bigip_control import estate
from bigip_control.secret import SecretAgent, SecretError, SecretMap


def mounted_file(lookup):
    """Read a secret that another program, such as Vault Agent, writes to a file."""
    # The map gives the directory, and the token gives the name of the file.
    # None tells the agent that there is no such secret.
    path = Path(lookup.settings["directory"], lookup.location)
    return path.read_bytes().removesuffix(b"\n") if path.is_file() else None


map_path, manifest_path = map(Path, sys.argv[1:])
# The map tells which application can read which secret, and from which source.
agent = SecretAgent(SecretMap.loads(map_path.read_text()), {"file": mounted_file})
manifest = json.loads(manifest_path.read_text())

# The manifest has only tokens. Ask the agent for the secret of each token.
for authority, tokens in estate.secrets(manifest).items():
    for token in tokens:
        try:
            # The library clears the memory of the secret at the end of this block.
            with agent.get(manifest["application"], token) as value:
                print(authority, token, len(value), "bytes")
        # Show why the agent refused, for example because the application has no permission.
        except SecretError as error:
            print(authority, token, error.reason.value)

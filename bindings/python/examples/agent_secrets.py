# SPDX-License-Identifier: MIT

"""Checks that an agent can supply the secrets of a plan."""

from pathlib import Path
import json
import sys

from bigip_control import estate
from bigip_control.secrets import SecretAgent, SecretError, SecretMap


def mounted_file(lookup):
    """Read a secret that another program, such as Vault Agent, writes to a file."""
    path = Path(lookup.settings["directory"], lookup.location)
    return path.read_bytes().removesuffix(b"\n") if path.is_file() else None


map_path, manifest_path = map(Path, sys.argv[1:])
agent = SecretAgent(SecretMap.loads(map_path.read_text()), {"file": mounted_file})
manifest = json.loads(manifest_path.read_text())

for authority, tokens in estate.secrets(manifest).items():
    for token in tokens:
        try:
            with agent.get(manifest["application"], token) as value:
                print(authority, token, len(value), "bytes")
        except SecretError as error:
            print(authority, token, error.reason.value)

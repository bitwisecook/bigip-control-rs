# SPDX-License-Identifier: MIT

"""Check local secret resolvers using only synthetic inputs."""

from pathlib import Path
from tempfile import TemporaryDirectory
from uuid import uuid4
import os

from bigip_control.secret import (
    ArgumentSecretResolver, ChainSecretResolver, DotEnvSecretResolver, EnvSecretResolver,
    KeyValueSecretResolver, SecretError, SecretLookup, SecretReason, SecretToken, resolve,
)


def check_local_sources():
    prefix = f"BIGIP_DOC_FIXTURE_{uuid4().hex.upper()}_"
    env_name = prefix + "CHECKOUT_PROBE"
    os.environ[env_name] = "synthetic-env"
    try:
        # Read a secret from an environment variable. The name has a prefix, and the library
        # changes the letters to capitals.
        environment = EnvSecretResolver(prefix)
        lookup = SecretLookup("checkout-probe")
        assert environment.resolve(lookup) == "synthetic-env"
    finally:
        del os.environ[env_name]

    with TemporaryDirectory() as directory:
        dot_env = Path(directory) / "fixture.env"
        pairs = Path(directory) / "fixture.properties"
        dot_env.write_text(f'{prefix}CHECKOUT_PROBE="synthetic-dotenv"\n', encoding="utf-8")
        pairs.write_text("checkout-probe=synthetic-key-value\nbackup=synthetic-fallback\n", encoding="utf-8")
        # Read a secret from a file with variables, and from a file with keys and values.
        dot_env_resolver = DotEnvSecretResolver(dot_env, prefix)
        pair_resolver = KeyValueSecretResolver(pairs)
        assert dot_env_resolver.resolve(lookup) == "synthetic-dotenv"
        assert pair_resolver.resolve(lookup) == "synthetic-key-value"

        # A test can give the values itself. The last value for a name is the one in use.
        arguments = ArgumentSecretResolver([
            "--secret=checkout-probe=synthetic-first", "--secret", "checkout-probe=synthetic-last",
            "--", "--secret=checkout-probe=synthetic-ignored",
        ])
        assert arguments.resolve(lookup) == "synthetic-last"
        print("Local sources: environment, dotenv, key-value and explicit test arguments verified")

        # A chain asks each resolver in turn. The first value is the one in use.
        chain = ChainSecretResolver(arguments, pair_resolver)
        assert chain.resolve(lookup) == "synthetic-last"
        assert chain.resolve(SecretLookup("backup")) == "synthetic-fallback"
        print("Chain: first value retained; missing value falls through")

        calls = []

        def fallback(lookup):
            calls.append(lookup)
            return "synthetic-fallback"

        try:
            # A resolver without versions cannot give version 7. The chain stops here, so it does
            # not use another secret by mistake.
            resolve(ChainSecretResolver(pair_resolver, fallback), SecretToken("checkout-probe", version="7"))
        except SecretError as error:
            assert error.reason is SecretReason.RESOLVER_FAILED and not calls
            print(f"Versioned lookup: {error.reason.value}; zero fallback calls")
        else:
            raise AssertionError("Expected a resolver without versions to refuse the lookup")


if __name__ == "__main__":
    check_local_sources()

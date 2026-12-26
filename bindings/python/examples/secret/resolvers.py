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
        dot_env_resolver = DotEnvSecretResolver(dot_env, prefix)
        pair_resolver = KeyValueSecretResolver(pairs)
        assert dot_env_resolver.resolve(lookup) == "synthetic-dotenv"
        assert pair_resolver.resolve(lookup) == "synthetic-key-value"

        arguments = ArgumentSecretResolver([
            "--secret=checkout-probe=synthetic-first", "--secret", "checkout-probe=synthetic-last",
            "--", "--secret=checkout-probe=synthetic-ignored",
        ])
        assert arguments.resolve(lookup) == "synthetic-last"
        print("Local sources: environment, dotenv, key-value and explicit test arguments verified")

        chain = ChainSecretResolver(arguments, pair_resolver)
        assert chain.resolve(lookup) == "synthetic-last"
        assert chain.resolve(SecretLookup("backup")) == "synthetic-fallback"
        print("Chain: first value retained; missing value falls through")

        calls = []

        def fallback(lookup):
            calls.append(lookup)
            return "synthetic-fallback"

        try:
            resolve(ChainSecretResolver(pair_resolver, fallback), SecretToken("checkout-probe", version="7"))
        except SecretError as error:
            assert error.reason is SecretReason.RESOLVER_FAILED and not calls
            print(f"Versioned lookup: {error.reason.value}; zero fallback calls")
        else:
            raise AssertionError("Expected a resolver without versions to refuse the lookup")


if __name__ == "__main__":
    check_local_sources()

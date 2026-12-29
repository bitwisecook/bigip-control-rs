// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import "../adaptor/native.mjs";

export {
  ArgumentSecretResolver, DotEnvSecretResolver, EnvSecretResolver, KeyValueSecretResolver,
} from "./resolvers.mjs";
export {
  ChainSecretResolver, SecretAgent, SecretMap, SecretToken, SecretValue, resolveSecret,
} from "./secret.mjs";
export type {
  FoundSecret, SecretLookup, SecretMapFields, SecretResolver, SecretResolverFunction, SecretSource,
} from "./secret.mjs";

// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.Optional;
import io.github.bitwisecook.bigip.secret.ChainSecretResolver;
import io.github.bitwisecook.bigip.secret.EnvSecretResolver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.secret.SecretLookup;
import io.github.bitwisecook.bigip.secret.SecretResolver;
import io.github.bitwisecook.bigip.secret.SecretValue;

/** Writes a secret to one field of an object, and makes sure that the device encrypted it. */
public class BigipWriteSecret {
    /** A resolver for secrets that another program, such as Vault Agent, writes to files. */
    record DirectorySecretResolver(Path directory) implements SecretResolver {
        @Override
        public Optional<SecretValue> resolve(SecretLookup lookup) throws IOException {
            var path = directory.resolve(lookup.location());
            if (!Files.isRegularFile(path)) return Optional.empty();
            var bytes = Files.readAllBytes(path);
            if (bytes.length == 0 || bytes[bytes.length - 1] != '\n') return Optional.of(SecretValue.of(bytes));
            var secret = Arrays.copyOf(bytes, bytes.length - 1);
            Arrays.fill(bytes, (byte) 0);
            return Optional.of(SecretValue.of(secret));
        }
    }

    private static String required(String name) {
        var value = System.getenv(name);
        if (value == null) throw new IllegalArgumentException("set " + name);
        return value;
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 4) {
            System.err.println("usage: BigipWriteSecret COMPONENT OBJECT FIELD SECRET");
            System.exit(2);
        }
        var secrets = new ChainSecretResolver(new EnvSecretResolver("SHOP_"),
            new DirectorySecretResolver(Path.of(required("SECRETS_DIRECTORY"))));
        try {
            BigipDriver.write(BigipDriver.connect(), secrets, args[0], args[1], args[2], args[3]);
        } catch (BigipException error) {
            System.err.println(error.code() + ": cannot complete the secret transaction");
            System.exit(1);
        }
    }
}

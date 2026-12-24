// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.lang.ref.WeakReference;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.secret.CredentialFunction;
import io.github.bitwisecook.bigip.secret.SecretLookup;
import io.github.bitwisecook.bigip.secret.SecretResolver;
import io.github.bitwisecook.bigip.secret.SecretValue;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.RestRequest;
import io.github.bitwisecook.bigip.transport.RestResponse;

/** Run by bindings/tests/test_refused_registration.py, with the library of refusing_library.py. */
public class RefusedTest {
    private static class Silent implements Exchange {
        @Override
        public RestResponse send(RestRequest request) { return RestResponse.of(500, Map.of(), new byte[0]); }
    }

    private static class Empty implements SecretResolver {
        @Override
        public Optional<SecretValue> resolve(SecretLookup lookup) { return Optional.empty(); }
    }

    private static class Nobody implements CredentialFunction {
        @Override
        public Optional<SecretValue> password(String authority, String account) { return Optional.empty(); }
    }

    private static List<WeakReference<Object>> open() {
        var exchange = new Silent();
        var resolver = new Empty();
        var credentials = new Nobody();
        try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.exchange(exchange))),
                Providers.inMemory().secrets(resolver).credentials(credentials))) {
            throw new AssertionError("the library did not refuse the registration: " + adaptor);
        } catch (RuntimeException refused) {
            return List.of(new WeakReference<>(exchange), new WeakReference<>(resolver), new WeakReference<>(credentials));
        }
    }

    public static void main(String[] args) throws InterruptedException {
        var held = open();
        for (int i = 0; i < 100 && held.stream().anyMatch(object -> object.get() != null); ++i) {
            System.gc();
            Thread.sleep(10);
        }
        for (var object : held) assert object.get() == null : "something still holds " + object.get();
        System.out.println("released");
    }
}

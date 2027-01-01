// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;
import java.io.IOException;
import java.net.InetSocketAddress;
import java.time.Duration;

/**
 * Package boundary between the typed rollout API and the native TLS callback.
 * @hidden
 */
public final class TlsServingBridge {
    private TlsServingBridge() {}

    public static String trustRevision(CaCertificates roots) throws IOException {
        return NativeText.decode(Native.trustRevision(TlsHandshake.pemText(roots)));
    }

    public static <E extends Throwable> Object[] observe(
            byte[][] request, long notBefore, long expires, long maxAge, byte[][][] required, byte[][] path,
            InetSocketAddress endpoint, CaCertificates roots, Duration timeout,
            TlsHandshake.Inspector<byte[][], E> inspector) throws IOException, E {
        return Native.observe(request, notBefore, expires, maxAge, required, path,
            TlsHandshake.endpointText(endpoint), TlsHandshake.pemText(roots),
            TlsHandshake.positiveMilliseconds(timeout), new TlsHandshake.Invocation<>(endpoint, inspector));
    }

    private static final class Native {
        static { NativeLibrary.load(); }

        private static native byte[] trustRevision(byte[] caPem);
        private static native Object[] observe(byte[][] request, long notBefore, long expires, long maxAge,
            byte[][][] required, byte[][] path, byte[] endpoint, byte[] caPem, long timeoutMs,
            TlsHandshake.Invocation<?, ?> invocation);
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.io.IOException;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CompletionException;
import java.util.concurrent.CompletionStage;
import java.util.concurrent.ExecutionException;

/** An in-progress encrypted UCS transfer and its cancellation control. */
public final class UcsDownload {
    private final BigipFuture<EncryptedUcsReceipt> result;
    private final NativeCall call;

    UcsDownload(BigipFuture<EncryptedUcsReceipt> result, NativeCall call) {
        this.result = result;
        this.call = call;
    }

    /** Requests cancellation. Wait for {@link #completion()} before closing or discarding staging. */
    public void requestCancellation() { call.cancel(); }

    /**
     * Returns a stage that completes after native work and all staging callbacks have returned.
     * Cancelling a copy of the stage only ends that copy's wait. To stop the transfer, use
     * {@link #requestCancellation()} and wait for a fresh stage from this method.
     * @return the verified receipt or the original failure
     */
    public CompletionStage<EncryptedUcsReceipt> completion() { return result.minimalCompletionStage(); }

    EncryptedUcsReceipt await() throws IOException {
        try {
            return result.get();
        } catch (InterruptedException interrupted) {
            requestCancellation();
            // Retain ownership of staging until an in-progress writer has returned.
            result.handle((value, error) -> null).join();
            Thread.currentThread().interrupt();
            var stopped = new CancellationException("The UCS download was interrupted");
            stopped.initCause(interrupted);
            throw stopped;
        } catch (ExecutionException failed) {
            var cause = failed.getCause();
            if (cause instanceof IOException io) throw io;
            if (cause instanceof RuntimeException unchecked) throw unchecked;
            if (cause instanceof Error error) throw error;
            throw new CompletionException(cause);
        }
    }
}

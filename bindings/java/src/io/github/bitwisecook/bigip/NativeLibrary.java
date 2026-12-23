// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

/** Loads the native library. Only the packages of this binding use it. */
public final class NativeLibrary {
    /** The version of the ABI in bindings/c/bigip/call.h. */
    private static final int ABI_VERSION = 1;

    private NativeLibrary() {}

    /**
     * Loads the library and checks the version of its ABI.
     *
     * @throws UnsatisfiedLinkError if there is no library, or if it is not from the release of these classes
     */
    public static void load() {
        System.loadLibrary("bigip_control_jni");
        String version;
        try {
            var found = Native.abiVersion();
            if (found == ABI_VERSION) return;
            version = Integer.toString(found);
        } catch (UnsatisfiedLinkError old) {
            version = "none";
        }
        throw new UnsatisfiedLinkError("bigip.abi.version: the native library has version " + version
            + " of the ABI, and the classes need version " + ABI_VERSION + ": install both from the same release");
    }

    private static final class Native {
        /** Returns 0 if the library and the C library in it do not agree. */
        private static native int abiVersion();
    }
}

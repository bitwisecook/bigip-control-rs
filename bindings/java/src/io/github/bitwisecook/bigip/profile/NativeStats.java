// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.profile;

import java.math.BigInteger;
import java.util.Optional;

final class NativeStats {
    private NativeStats() {}

    static Optional<BigInteger> counter(long[] row, int field) {
        return (row[0] & (1L << field)) == 0 ? Optional.empty()
            : Optional.of(new BigInteger(Long.toUnsignedString(row[field + 1])));
    }
}

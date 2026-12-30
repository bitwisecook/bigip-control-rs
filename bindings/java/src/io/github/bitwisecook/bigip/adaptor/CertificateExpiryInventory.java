// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.ArrayList;
import java.util.List;
import java.util.Optional;

/**
 * Configured certificate file expiry from one view.
 *
 * @param authority authority of the view
 * @param readAt oldest answer time, when known
 * @param complete whether the inventory covers all partitions without a refusal
 * @param refusal source refusal to read this kind, if recorded
 * @param files present or unresolved certificate files in key order
 */
public record CertificateExpiryInventory(String authority, Optional<Timestamp> readAt, boolean complete,
                                         Optional<Refusal> refusal, List<File> files) {
    /** Copies the supplied list into the inventory. */
    public CertificateExpiryInventory {
        files = List.copyOf(files);
    }

    /**
     * Exact signed Unix time.
     *
     * @param seconds seconds since the Unix epoch, rounded down for fractional times
     * @param nanoseconds fractional offset from 0 to 999,999,999
     */
    public record Timestamp(long seconds, int nanoseconds) {}

    /**
     * A source diagnostic for a refused collection.
     *
     * @param errorClass the source error class
     * @param code the source error code
     * @param message the source message
     */
    public record Refusal(String errorClass, String code, String message) {}

    /**
     * Expiry of a configured file, including the file-level expiry for a bundle.
     *
     * @param key certificate file object key
     * @param expiry the exact time or the unavailable reason
     */
    public record File(Key key, Expiry expiry) {}

    /** An exact expiry or an unavailable reason. */
    public sealed interface Expiry permits Expires, Unavailable {}

    /**
     * Exact file expiry.
     *
     * @param at the expiry time
     */
    public record Expires(Timestamp at) implements Expiry {}

    /**
     * Why a particular file has no usable expiry.
     *
     * @param state availability of the file or its expiry
     * @param unreadReason reason for unread values or unknown presence, when supplied
     * @param detail source diagnostic, when supplied
     */
    public record Unavailable(State state, Optional<UnreadReason> unreadReason,
                              Optional<String> detail) implements Expiry {}

    /** Certificate expiry availability. */
    public enum State {
        /** The source could not establish the file's presence. */
        PRESENCE_UNKNOWN,
        /** The expiry field was unread. */
        UNREAD,
        /** The field had no expiry value. */
        MISSING,
        /** The field had an invalid expiry value. */
        INVALID,
        /** The timestamp is outside the supported range. */
        OUT_OF_RANGE,
        /** The source reported another reason. */
        UNAVAILABLE;

        static State decode(long state) {
            return switch ((int) state) {
                case 2 -> PRESENCE_UNKNOWN;
                case 3 -> UNREAD;
                case 4 -> MISSING;
                case 5 -> INVALID;
                case 6 -> OUT_OF_RANGE;
                default -> UNAVAILABLE;
            };
        }
    }

    /** Source reason for an unread field or unknown presence. */
    public enum UnreadReason {
        /** The read did not request the data. */
        NOT_REQUESTED,
        /** The account cannot see the data. */
        NOT_VISIBLE,
        /** The reply stopped before the data. */
        TRUNCATED,
        /** The source cannot supply the data. */
        UNSUPPORTED,
        /** The read failed. */
        FAILED;

        static Optional<UnreadReason> decode(long reason) {
            return Optional.ofNullable(switch ((int) reason) {
                case 1 -> NOT_REQUESTED;
                case 2 -> NOT_VISIBLE;
                case 3 -> TRUNCATED;
                case 4 -> UNSUPPORTED;
                case 5 -> FAILED;
                default -> null;
            });
        }
    }

    private static Timestamp timestamp(Object value) {
        var time = (Object[]) value;
        return new Timestamp(FromNative.number(time[0]), Math.toIntExact(FromNative.number(time[1])));
    }

    private static Refusal refusal(Object value) {
        var fields = (Object[]) value;
        return new Refusal(FromNative.text(fields[0]), FromNative.text(fields[1]), FromNative.text(fields[2]));
    }

    static CertificateExpiryInventory decode(Object[] tree) {
        var rows = new ArrayList<File>();
        for (var item : (Object[]) tree[4]) {
            var row = (Object[]) item;
            Expiry expiry = row[1] == null
                ? new Unavailable(State.decode(FromNative.number(row[2])),
                    UnreadReason.decode(FromNative.number(row[3])), Optional.ofNullable(FromNative.text(row[4])))
                : new Expires(timestamp(row[1]));
            rows.add(new File(FromNative.key(row[0]), expiry));
        }
        return new CertificateExpiryInventory(FromNative.text(tree[0]),
            Optional.ofNullable(tree[1]).map(CertificateExpiryInventory::timestamp),
            FromNative.number(tree[2]) != 0,
            Optional.ofNullable(tree[3]).map(CertificateExpiryInventory::refusal), rows);
    }
}

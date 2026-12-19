// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import io.github.bitwisecook.bigip.errors.BigipException;

/** The native calls. Each one that fails throws the exception of {@link #error}. */
final class Native {
    static { System.loadLibrary("bigip_control_jni"); }

    private Native() {}

    /** Makes the exception of a native error. The native library calls it. */
    private static RuntimeException error(byte[] record) { return BigipException.of(FromNative.details(record)); }

    static native long callNew();
    static native void callCancel(long call);
    static native void callFree(long call);

    static native long profilesNew();
    static native void profilesFree(long profiles);
    static native void profilesAddFixture(long profiles, byte[] authority, long fixture);
    static native void profilesAddDriver(long profiles, byte[] authority, Object driver, boolean verifiesTls);
    static native void profilesAddArchive(long profiles, byte[] authority, byte[] name, byte[] content);
    static native long profileFixture(long fixture);
    static native long profileFixtureTmsh(long fixture);
    static native long profileDriver(Object driver, boolean verifiesTls);
    static native long profileOrdered(long[] parts);
    static native void profileFree(long profile);
    static native void profilesAdd(long profiles, byte[] authority, long profile);
    static native long providersInMemory();
    static native long providersJournal(byte[] directory);
    static native void providersSetSecrets(long providers, Object resolver);
    static native void providersFree(long providers);

    static native long adaptorOpen(long profiles, long providers);
    static native void adaptorFree(long adaptor);
    static native long adaptorDevice(long adaptor, byte[] authority);
    static native long adaptorRun(long adaptor, byte[] id, long call);
    static native Object[] adaptorRecover(long adaptor, long call);

    static native void deviceFree(long device);
    static native byte[][] deviceKey(long device, byte[] kind, byte[] path);
    static native Object[] deviceLoad(long device, byte[] kind, byte[][] keyKinds, byte[][] keyNames,
                                      byte[][] follow, boolean whole, long call);
    static native long deviceTransaction(long device, byte[] requestId);
    static native long deviceRestore(long device, byte[] stored);
    static native Object[] deviceAdopt(long device, byte[][] keyKinds, byte[][] keyNames, byte[] owner,
                                       byte[][] managed, byte[] actor, byte[] approval, long view, long call);
    static native Object[] deviceClaims(long device, byte[][] keyKinds, byte[][] keyNames);
    static native Object[] deviceRelinquish(long device, byte[][] keyKinds, byte[][] keyNames, byte[] owner,
                                            byte[] actor, byte[] approval);

    static native void viewFree(long view);

    static native void transactionFree(long tx);
    static native byte[] transactionRequestId(long tx);
    static native void transactionSetOwner(long tx, byte[] owner);
    static native void transactionSet(long tx, long device, byte[] kind, byte[] name, byte[][] path, Object value);
    static native void transactionClear(long tx, long device, byte[] kind, byte[] name, byte[][] path);
    static native void transactionPending(long tx, long device, byte[] kind, byte[] name, byte[][] path,
                                          byte[] source);
    static native void transactionAdd(long tx, long device, byte[] kind, byte[] name, byte[][] names,
                                      Object[] values, byte[][] pending);
    static native void transactionDelete(long tx, long device, byte[] kind, byte[] name);
    static native void transactionActivation(long tx, long device, byte[] kind, byte[] name, byte[] mode);
    static native void transactionConverge(long tx, long device, byte[] kind, byte[] name, byte[][] names,
                                           Object[] values, byte[][] pending, byte[][] managed);
    static native void transactionSecret(long tx, long device, byte[] kind, byte[] name, byte[][] path,
                                         byte[] secret, byte[] source, byte[] version);
    static native byte[] transactionStored(long tx);
    static native void transactionLoad(long tx, long call);
    static native Object[] transactionPreview(long tx);
    static native Object[] transactionCheck(long tx);
    static native void transactionAcceptIrreversible(long tx);
    static native void transactionAcceptOrdered(long tx);
    static native void transactionForbidIrreversible(long tx);
    static native Object[] transactionQualify(long tx, long call);
    static native long transactionSubmit(long tx, long call);
    static native long transactionCommit(long tx, long call);
    static native long transactionPrepare(long tx, long call);
    static native void transactionSetHoldLimit(long tx, long seconds);
    static native long transactionRun(long tx);

    static native void preparedFree(long prepared);
    static native long preparedRun(long prepared);
    static native Object[] preparedPreview(long prepared);
    static native long preparedCommit(long prepared, long call);
    static native Object[] preparedStop(long prepared, long call);

    static native void runFree(long run);
    static native byte[] runId(long run);
    static native Object[] runStatus(long run, long call);
    static native long runOutcome(long run, long call);
    static native Object[] runStop(long run, long call);

    static native void outcomeFree(long outcome);
    static native boolean outcomeCommitted(long outcome);
    static native byte[] outcomeAttempt(long outcome);
    static native long outcomeRun(long outcome);
    static native void outcomeAcceptIrreversible(long outcome);
    static native void outcomeAcceptOrdered(long outcome);
    static native void outcomeForbidIrreversible(long outcome);
    static native long outcomeRevert(long outcome, long call);
}

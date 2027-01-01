// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.io.OutputStream;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.errors.BigipException;

/** The native calls. Each one that fails throws the exception of {@link #error}. */
final class Native {
    static { NativeLibrary.load(); }

    private Native() {}

    /** Makes the exception of a native error. The native library calls it. */
    private static RuntimeException error(byte[] record) { return BigipException.of(FromNative.details(record)); }

    static native long callNew();
    static native long callNewFor(long timeoutMillis);
    static native void callCancel(long call);
    static native void callFree(long call);

    static native long logOpen(int source, byte[] authority, byte[] member, byte[] version, byte[] build);
    static native void logFree(long reader);
    static native Object[] logPush(long reader, byte[] bytes, long receivedAtMs);
    static native Object[] logInterrupted(long reader, long receivedAtMs);

    static native long driversNew();
    static native void driversAdd(long drivers, byte[] authority, long driver);
    static native void driversFree(long drivers);
    static native long providersInMemory();
    static native long providersJournal(byte[] directory);
    static native void providersSetSecrets(long providers, Object resolver);
    static native void providersSetCredentials(long providers, Object function);
    static native void providersFree(long providers);

    static native long adaptorOpen(long drivers, long providers);
    static native void adaptorFree(long adaptor);
    static native long adaptorDevice(long adaptor, byte[] authority);
    static native long adaptorRun(long adaptor, byte[] id, long call);
    static native Object[] adaptorRecover(long adaptor, long call);

    static native long estateOpen(long adaptor);
    static native Object[] estateWorkloadAssociations(long estate, byte[][] selector, byte[][] key,
        WorkloadAssociations.Bridge resolver, long call);
    static native boolean associationActive(long answer);
    static native boolean associationAdd(long answer, byte[][] evidence, Object[][] rows);
    static native void estateFree(long estate);
    static native long estateStage(long estate, byte[] release, byte[] name, byte[][] authorities, byte[] policy);
    static native void estateStageFree(long stage);
    static native byte[] estateStageId(long stage);
    static native void estateStageUseDraft(long stage, long draft);
    static native byte[] estateStagePreview(long stage, long call);
    static native long estateStagePrepare(long stage, long call);
    static native void estatePreparedFree(long prepared);
    static native byte[] estatePreparedCommit(long prepared, long call);
    static native byte[] estatePreparedStop(long prepared, long call);
    static native byte[] estateStatus(long estate, byte[] id, long call);
    static native byte[] estateRecover(long estate, long call);

    static native void deviceFree(long device);
    static native byte[][] deviceKey(long device, byte[][] key);
    static native Object[] deviceLoad(long device, byte[][] kinds, byte[][][] keys,
                                      byte[][] follow, boolean whole, boolean partial, long call);
    static native Object[] deviceLoadKept(long device, byte[][] kinds, byte[][][] keys, byte[][] follow,
                                          boolean whole, boolean partial, long maxAgeMillis, long call);
    /** Each key of the kind, as {@link FromNative#key} reads it. With an age of 0, the device answers. */
    static native Object[] deviceNames(long device, byte[] kind, long maxAgeMillis, long call);
    static native Object[] devicePresentCopy(long device, byte[][] key, long call);
    /** The five numbers of each cache, one cache after the other. */
    static native long[] deviceCaches(long device);
    static native void deviceClearCaches(long device);
    static native byte[] deviceIdentity(long device, long call);
    static native Object[] deviceDownloadEncryptedUcs(long device, byte[][] request, long size,
                                                      long maxBytes, OutputStream staging, long call);
    static native byte[] deviceAccess(long device, long call);
    static native Object[] deviceRrdArchive(long device, byte[][] origin, int dataset, int maxBytes,
        RrdArchive.Bridge provider, long call);
    static native boolean rrdTransferActive(long transfer);
    static native boolean rrdTransferWrite(long transfer, byte[] bytes, int count);
    static native boolean rrdTransferFinish(long transfer, byte[][] origin, int dataset, int consistency,
        long length, byte[] digest);

    static native byte[] deviceStatistics(long device, long view, byte[] kind, long call);
    static native byte[] devicePersistenceCount(long device, byte[] query, long call);
    static native long deviceTransaction(long device, byte[] requestId);
    static native byte[] deviceOnboardingExtension(long device, long call);
    static native byte[] deviceOnboardingPreview(long device, byte[] document, long call);
    static native byte[] deviceOnboardingChanges(long device, byte[] document, long call);
    static native byte[] deviceOnboardingTask(long device, byte[] id, long call);
    static native long deviceOnboarding(long device, byte[] reviewed, byte[] secret, byte[] source,
                                        byte[] version, byte[] requestId);
    static native long deviceDeclaredWorkload(long device, byte[] document, byte[] owner, byte[] requestId);
    static native long deviceAs3Workload(long device, byte[] declaration, byte[] tenant, byte[] owner,
                                         byte[] requestId);
    static native long deviceAs3Retirement(long device, byte[] tenant, byte[] owner, byte[] requestId);
    static native long deviceFastRender(long device, byte[] request, long call);
    static native long deviceFastWorkload(long device, long application, byte[] owner, byte[] requestId);
    static native long deviceFastRetirement(long device, byte[] tenant, byte[] application, byte[] owner,
                                            byte[] requestId);
    static native void fastApplicationFree(long application);
    static native Object[] fastApplicationTexts(long application);
    static native long deviceRestore(long device, byte[] stored);
    static native Object[] deviceAdopt(long device, byte[][][] keys, byte[] owner,
                                       byte[][] managed, byte[] actor, byte[] approval, long view, long call);
    static native Object[] deviceClaims(long device, byte[][][] keys);
    static native Object[] deviceRelinquish(long device, byte[][][] keys, byte[] owner,
                                            byte[] actor, byte[] approval);

    static native void viewFree(long view);
    static native Object[] documentView(byte[] engine, byte[] document);
    static native Object[] viewDocumentObject(long view, byte[] pointer, long index);
    static native Object[] viewNamed(long view, byte[][] kinds, byte[] path);
    static native Object[] viewLinks(long view, byte[][] key, byte[] field, byte[] through, byte[] kind);
    static native Object[] viewUsers(long view, byte[][] key);
    static native void viewCheckField(long view, byte[][] key, byte[] field);
    static native void viewCheckParts(long view, byte[][] key, byte[] field, byte[] kind);
    static native void viewCheckKind(long view, byte[] kind);
    static native void viewCheckObject(long view, byte[] kind, byte[] name);
    static native boolean viewIsPair(long view, byte[][] certificate, long keyView, byte[][] key);
    static native Object[] viewVariable(long view, byte[][] key, int part);
    static native Object[] viewRefused(long view);
    static native Object[] viewCertificateExpiry(long view);
    static native Object[] viewCertificateFindings(long view);
    static native Object[] viewSslProfileFindings(long view);
    static native Object[] verifyTlsRollout(byte[][] request, long notBefore, long expires, long maxAge,
                                           byte[][][] required, byte[] scope, boolean complete,
                                           byte[][][] configured, long[] configuredTimes,
                                           byte[][][] proofs, long[] proofTimes, long now);

    static native void transactionFree(long tx);
    static native byte[] transactionRequestId(long tx);
    static native void transactionSetOwner(long tx, byte[] owner);
    static native void transactionSet(long tx, long device, byte[][] key, byte[][] path, Object value);
    static native void transactionClear(long tx, long device, byte[][] key, byte[][] path);
    static native void transactionPending(long tx, long device, byte[][] key, byte[][] path,
                                          byte[] source);
    static native void transactionAdd(long tx, long device, byte[][] key, byte[][] names,
                                      Object[] values, byte[][] pending);
    static native void transactionDelete(long tx, long device, byte[][] key);
    static native void transactionActivation(long tx, long device, byte[][] key, byte[] mode);
    static native void transactionFollowCopies(long tx);
    static native void transactionConverge(long tx, long device, byte[][] key, byte[][] names,
                                           Object[] values, byte[][] pending, byte[][] managed);
    static native void transactionSecret(long tx, long device, byte[][] key, byte[][] path,
                                         byte[] secret, byte[] source, byte[] version);
    static native byte[] transactionStored(long tx);
    static native void transactionLoad(long tx, long call);
    static native void transactionCompare(long tx, long call);
    static native byte[] transactionTenantReviews(long tx);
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
    static native byte[] runTemporaryFiles(long run, long call);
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

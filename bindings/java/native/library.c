// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "io_github_bitwisecook_bigip_NativeLibrary_Native.h"
#include "../../c/bigip/call.h"

JNIEXPORT jint JNICALL Java_io_github_bitwisecook_bigip_NativeLibrary_00024Native_abiVersion(JNIEnv *env, jclass type) {
    (void)env;
    (void)type;
    return bigip_abi_version() == BIGIP_ABI_VERSION ? BIGIP_ABI_VERSION : 0;
}

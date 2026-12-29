/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "internal.h"

int
cmd_probe_tls_handshake(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    uint32_t timeout;
    if (busy(interp, state) || limit_in(interp, objv[4], &timeout) != TCL_OK) return TCL_ERROR;
    if (timeout == 0) return invalid(interp, "TLS handshake timeout must be positive");

    static const char *const modes[] = {"named", "omit", NULL};
    int mode;
    if (Tcl_GetIndexFromObj(interp, objv[2], modes, "SNI mode", TCL_EXACT, &mode) != TCL_OK) {
        return invalid(interp, "TLS SNI mode must be named or omit");
    }

    Arena arena = {0};
    size_t endpoint_length, name_length, pem_length;
    const char *endpoint = arena_text_count(&arena, state, objv[0], &endpoint_length);
    const char *name = arena_text_count(&arena, state, objv[1], &name_length);
    const char *pem = arena_text_count(&arena, state, objv[3], &pem_length);
    if (memchr(endpoint, 0, endpoint_length) != NULL || memchr(name, 0, name_length) != NULL) {
        arena_free(&arena);
        return invalid(interp, "TLS endpoint and verification name must not contain NUL");
    }
    const TlsProbe probe = {
        .endpoint = endpoint, .name = name,
        .sni = mode == 0 ? BIGIP_TLS_SNI_SEND : BIGIP_TLS_SNI_OMIT,
        .roots = {(const uint8_t *) pem, pem_length}, .timeout = timeout,
    };
    Wait wait = {.op = OP_TLS_HANDSHAKE, .argument = &probe};
    /* The native TLS deadline bounds this wait, including when a Tcl thread is unavailable. */
    const int code = wait_for(interp, state, &wait, 0);
    arena_free(&arena);
    if (code != TCL_OK) return code;

    bigip_tls_handshake *observation = wait.out;
    bigip_tls_handshake_summary summary;
    if (!bigip_tls_handshake_get_summary(observation, &summary)) {
        bigip_tls_handshake_free(observation);
        return refuse(interp, "internal", "bigip.tcl.native", "missing native TLS handshake summary");
    }
    Tcl_Obj *result = Tcl_NewDictObj();
    put(result, "endpoint", new_text(state, summary.endpoint));
    put(result, "verification_name", new_text(state, summary.verified_name));
    put(result, "sni", new_text(state, summary.sni == BIGIP_TLS_SNI_SEND ? "named" : "omit"));
    put(result, "started_at", certificate_time(summary.started_at));
    put(result, "trust_roots_sha256", new_bytes(summary.trust_roots_sha256));
    put(result, "leaf_der", new_bytes(summary.leaf_der));
    bigip_tls_handshake_free(observation);
    Tcl_SetObjResult(interp, result);
    return TCL_OK;
}

/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include <stdio.h>

#include "internal.h"

static int
probe_in(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[], Arena *arena, TlsProbe *probe)
{
    uint32_t timeout;
    if (busy(interp, state) || limit_in(interp, objv[4], &timeout) != TCL_OK) return TCL_ERROR;
    if (timeout == 0) return invalid(interp, "TLS handshake timeout must be positive");

    static const char *const modes[] = {"named", "omit", NULL};
    int mode;
    if (Tcl_GetIndexFromObj(interp, objv[2], modes, "SNI mode", TCL_EXACT, &mode) != TCL_OK) {
        return invalid(interp, "TLS SNI mode must be named or omit");
    }

    size_t endpoint_length, name_length, pem_length;
    const char *endpoint = arena_text_count(arena, state, objv[0], &endpoint_length);
    const char *name = arena_text_count(arena, state, objv[1], &name_length);
    const char *pem = arena_text_count(arena, state, objv[3], &pem_length);
    if (memchr(endpoint, 0, endpoint_length) != NULL || memchr(name, 0, name_length) != NULL) {
        return invalid(interp, "TLS endpoint and verification name must not contain NUL");
    }
    *probe = (TlsProbe) {
        .endpoint = endpoint, .name = name,
        .sni = mode == 0 ? BIGIP_TLS_SNI_SEND : BIGIP_TLS_SNI_OMIT,
        .roots = {(const uint8_t *) pem, pem_length}, .timeout = timeout,
    };
    return TCL_OK;
}

static Tcl_Obj *
handshake_value(State *state, const bigip_tls_handshake_summary *summary)
{
    Tcl_Obj *result = Tcl_NewDictObj();
    put(result, "endpoint", new_text(state, summary->endpoint));
    put(result, "verification_name", new_text(state, summary->verified_name));
    put(result, "sni", new_text(state, summary->sni == BIGIP_TLS_SNI_SEND ? "named" : "omit"));
    put(result, "started_at", certificate_time(summary->started_at));
    put(result, "trust_roots_sha256", new_bytes(summary->trust_roots_sha256));
    put(result, "leaf_der", new_bytes(summary->leaf_der));
    return result;
}

int
cmd_probe_tls_handshake(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Arena arena = {0};
    TlsProbe probe;
    if (probe_in(interp, state, objv, &arena, &probe) != TCL_OK) {
        arena_free(&arena);
        return TCL_ERROR;
    }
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
    Tcl_Obj *result = handshake_value(state, &summary);
    bigip_tls_handshake_free(observation);
    Tcl_SetObjResult(interp, result);
    return TCL_OK;
}

typedef struct {
    Tcl_Interp *interp;
    State *state;
    Tcl_Obj *prefix;
    Tcl_Obj *evidence;
    Tcl_Command socket;
    uint64_t token;
    int status;
} Inspection;

enum { TLS_IO_LIMIT = 65536 };

static int
socket_command(ClientData data, Tcl_Interp *interp, Tcl_Size objc, Tcl_Obj *const objv[])
{
    Inspection *inspection = data;
    if (busy(interp, inspection->state)) return TCL_ERROR;
    static const char *const methods[] = {"remaining", "read", "write", "flush", NULL};
    enum { REMAINING, READ, WRITE, FLUSH };
    int index;
    if (objc < 2) {
        Tcl_WrongNumArgs(interp, 1, objv, "remaining|read|write|flush ?arg?");
        return TCL_ERROR;
    }
    if (Tcl_GetIndexFromObj(interp, objv[1], methods, "TLS socket method", TCL_EXACT, &index) != TCL_OK) {
        return TCL_ERROR;
    }
    const bool transfers = index == READ || index == WRITE;
    if (objc != (transfers ? 3 : 2)) {
        const char *usage = index == READ ? "maxBytes" : index == WRITE ? "bytes" : "";
        Tcl_WrongNumArgs(interp, 2, objv, usage);
        return TCL_ERROR;
    }

    bigip_error *error = NULL;
    const uint64_t token = inspection->token;
    uint64_t milliseconds;
    size_t count;
    switch (index) {
    case REMAINING:
        if (bigip_tls_inspection_remaining_ms(token, &milliseconds, &error) == BIGIP_SUCCEEDED) {
            Tcl_SetObjResult(interp, new_revision(milliseconds));
            return TCL_OK;
        }
        break;
    case READ: {
        uint32_t capacity;
        if (limit_in(interp, objv[2], &capacity) != TCL_OK || capacity == 0 || capacity > TLS_IO_LIMIT) {
            return invalid(interp, "TLS read size must be from 1 through 65536 bytes");
        }
        uint8_t *buffer = (uint8_t *) Tcl_Alloc(capacity);
        const bigip_result result = bigip_tls_inspection_read(token, buffer, capacity, &count, &error);
        if (result == BIGIP_SUCCEEDED) {
            Tcl_SetObjResult(interp, new_bytes((bigip_bytes) {buffer, count}));
        }
        Tcl_Free((char *) buffer);
        if (result == BIGIP_SUCCEEDED) return TCL_OK;
        break;
    }
    case WRITE: {
        Tcl_Size length = 0;
        const unsigned char *bytes = bytes_of(objv[2], &length);
        if (bytes == NULL || length < 1 || length > TLS_IO_LIMIT) {
            return invalid(interp, "TLS write requires a byte value of 1 through 65536 bytes");
        }
        if (bigip_tls_inspection_write(token, (bigip_bytes) {bytes, (size_t) length}, &count, &error)
            == BIGIP_SUCCEEDED) {
            Tcl_SetObjResult(interp, Tcl_NewWideIntObj((Tcl_WideInt) count));
            return TCL_OK;
        }
        break;
    }
    case FLUSH:
        if (bigip_tls_inspection_flush(token, &error) == BIGIP_SUCCEEDED) {
            Tcl_ResetResult(interp);
            return TCL_OK;
        }
        break;
    }
    return fail(interp, inspection->state, error);
}

static void
socket_deleted(ClientData data)
{
    Inspection *inspection = data;
    inspection->socket = NULL;
}

static Tcl_Obj *
endpoint_value(State *state, bigip_tls_socket_endpoint endpoint)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    put(value, "ip", new_text(state, endpoint.ip));
    put(value, "port", Tcl_NewIntObj(endpoint.port));
    put(value, "scope_id", Tcl_NewWideIntObj(endpoint.scope_id));
    return value;
}

static bool
inspect_here(void *opaque, uint64_t token, const bigip_tls_inspection_summary *summary)
{
    Inspection *inspection = opaque;
    Tcl_Interp *interp = inspection->interp;
    State *state = inspection->state;
    char name[64];
    snprintf(name, sizeof name, "::bigip::tls::inspection_%" PRIu64, token);
    if (Tcl_FindCommand(interp, name, NULL, TCL_GLOBAL_ONLY) != NULL) {
        inspection->status = invalid(interp, "TLS inspection command name is already in use");
        return false;
    }

    inspection->token = token;
#if TCL_MAJOR_VERSION >= 9
    inspection->socket = Tcl_CreateObjCommand2(interp, name, socket_command, inspection, socket_deleted);
#else
    inspection->socket = Tcl_CreateObjCommand(interp, name, socket_command, inspection, socket_deleted);
#endif
    if (inspection->socket == NULL) {
        inspection->status = refuse(interp, "internal", "bigip.tcl.native", "cannot create TLS inspection command");
        return false;
    }

    Tcl_Obj *evidence = Tcl_NewDictObj();
    Tcl_IncrRefCount(evidence);
    inspection->evidence = evidence;
    put(evidence, "observation", handshake_value(state, &summary->handshake));
    put(evidence, "local", endpoint_value(state, summary->local));
    put(evidence, "peer", endpoint_value(state, summary->peer));

    Tcl_Obj *command = Tcl_DuplicateObj(inspection->prefix);
    Tcl_IncrRefCount(command);
    Tcl_ListObjAppendElement(NULL, command, Tcl_NewStringObj(name, -1));
    Tcl_ListObjAppendElement(NULL, command, evidence);
    /* This callback is the borrower of a verified socket. It may make other SDK reads.
     * Resolver and exchange callbacks of those reads still have the ordinary busy guard. */
    inspection->status = Tcl_EvalObjEx(interp, command, TCL_EVAL_GLOBAL | TCL_EVAL_DIRECT);
    Tcl_DecrRefCount(command);
    return inspection->status == TCL_OK;
}

int
cmd_inspect_tls_handshake(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Tcl_Size words;
    if (Tcl_ListObjLength(NULL, objv[5], &words) != TCL_OK || words == 0) {
        return invalid(interp, "TLS inspector must be a nonempty Tcl command prefix");
    }
    Arena arena = {0};
    TlsProbe probe;
    if (probe_in(interp, state, objv, &arena, &probe) != TCL_OK) {
        arena_free(&arena);
        return TCL_ERROR;
    }

    Inspection inspection = {.interp = interp, .state = state, .prefix = objv[5], .status = TCL_OK};
    bigip_tls_handshake *observation = NULL;
    bigip_error *error = NULL;
    Tcl_Preserve(interp);
    const bigip_result result = bigip_tls_inspect_handshake(probe.endpoint, probe.name, probe.sni, probe.roots,
        probe.timeout, inspect_here, &inspection, &observation, &error);
    bigip_tls_handshake_free(observation);
    arena_free(&arena);

    /* A callback may rename its handle or install deletion traces. Dispose of the exact
     * command after native closure and preserve the original callback result and options. */
    if (inspection.socket != NULL) {
        Tcl_InterpState saved = Tcl_SaveInterpState(interp, inspection.status);
        Tcl_DeleteCommandFromToken(interp, inspection.socket);
        Tcl_RestoreInterpState(interp, saved);
    }
    int code = inspection.status;
    if (code != TCL_OK) {
        bigip_error_free(error);
    } else if (result != BIGIP_SUCCEEDED) {
        code = fail(interp, state, error);
    } else {
        Tcl_Obj *response = Tcl_DuplicateObj(inspection.evidence);
        put(response, "value", Tcl_GetObjResult(interp));
        Tcl_SetObjResult(interp, response);
    }
    if (inspection.evidence != NULL) Tcl_DecrRefCount(inspection.evidence);
    Tcl_Release(interp);
    return code;
}

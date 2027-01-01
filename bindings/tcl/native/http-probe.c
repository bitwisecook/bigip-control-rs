/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "internal.h"

static const char *const protocols[] = {"http10", "http11", "http2", "http3", NULL};
static const char *const methods[] = {"head", "get", NULL};
static const char *const trusts[] = {"plain", "tls", NULL};

static bigip_bytes
text_in(Arena *arena, State *state, Tcl_Obj *value)
{
    size_t length;
    const char *text = arena_text_count(arena, state, value, &length);
    return (bigip_bytes) {(const uint8_t *) text, length};
}

static Tcl_Obj *
text_out(State *state, bigip_bytes field)
{
    if (field.length == 0) return Tcl_NewObj();
    Tcl_DString converted;
    Tcl_ExternalToUtfDString(state->utf8, (const char *) field.data, (Tcl_Size) field.length, &converted);
    Tcl_Obj *value = Tcl_NewStringObj(Tcl_DStringValue(&converted), Tcl_DStringLength(&converted));
    Tcl_DStringFree(&converted);
    return value;
}

static int
probe_in(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[], Arena *arena, bigip_http_probe_request *out)
{
    int protocol, method, trust;
    uint32_t timeout;
    if (Tcl_GetIndexFromObj(interp, objv[7], protocols, "HTTP probe protocol", TCL_EXACT, &protocol) != TCL_OK ||
        Tcl_GetIndexFromObj(interp, objv[8], methods, "HTTP probe method", TCL_EXACT, &method) != TCL_OK ||
        Tcl_GetIndexFromObj(interp, objv[9], trusts, "HTTP probe trust", TCL_EXACT, &trust) != TCL_OK) {
        return invalid(interp, Tcl_GetStringResult(interp));
    }
    if (limit_in(interp, objv[10], &timeout) != TCL_OK) return TCL_ERROR;
    if (timeout == 0) return invalid(interp, "HTTP probe timeout must be positive");

    Tcl_Size pin_length;
    const unsigned char *pin = Tcl_GetByteArrayFromObj(objv[6], &pin_length);
    bigip_bytes pin_copy = {0};
    if (pin_length != 0) {
        if (pin_length != 32) return invalid(interp, "leaf_sha256 must contain exactly 32 bytes");
        uint8_t *copy = arena_alloc(arena, 32);
        memcpy(copy, pin, 32);
        pin_copy = (bigip_bytes) {copy, 32};
    }
    *out = (bigip_http_probe_request) {
        .endpoint = text_in(arena, state, objv[0]),
        .authority = text_in(arena, state, objv[1]),
        .vantage = text_in(arena, state, objv[2]),
        .scope_revision = text_in(arena, state, objv[3]),
        .resource = text_in(arena, state, objv[4]),
        .http_host = text_in(arena, state, objv[5]),
        .ca_pem = text_in(arena, state, objv[11]),
        .leaf_sha256 = pin_copy,
        .protocol = (uint32_t) protocol + 1,
        .method = (uint32_t) method + 1,
        .trust = (uint32_t) trust + 1,
        .timeout_ms = timeout,
    };
    return TCL_OK;
}

static Tcl_Obj *
probe_record(State *state, const bigip_http_probe_summary *summary)
{
    Tcl_Obj *record = Tcl_NewDictObj();
    put(record, "vantage", text_out(state, summary->vantage));
    put(record, "scope_revision", text_out(state, summary->scope_revision));
    put(record, "endpoint", text_out(state, summary->endpoint));
    put(record, "authority", text_out(state, summary->authority));
    put(record, "resource", text_out(state, summary->resource));
    put(record, "http_host", text_out(state, summary->http_host));
    put(record, "peer", text_out(state, summary->peer));
    put(record, "local", text_out(state, summary->local));
    put(record, "verified_name", text_out(state, summary->verified_name));
    put(record, "leaf_sha256", new_bytes(summary->leaf_sha256));
    put(record, "roots_sha256", new_bytes(summary->roots_sha256));
    put(record, "started_at", certificate_time(summary->started_at));
    Tcl_Obj *elapsed = Tcl_NewDictObj();
    put(elapsed, "seconds", new_revision(summary->headers_elapsed_seconds));
    put(elapsed, "nanoseconds", Tcl_NewWideIntObj(summary->headers_elapsed_nanoseconds));
    put(record, "headers_elapsed", elapsed);
    put(record, "requested_protocol", Tcl_NewStringObj(protocols[summary->requested_protocol - 1], -1));
    put(record, "observed_protocol", Tcl_NewStringObj(protocols[summary->observed_protocol - 1], -1));
    put(record, "method", Tcl_NewStringObj(methods[summary->method - 1], -1));
    put(record, "trust", Tcl_NewStringObj(trusts[summary->trust - 1], -1));
    put(record, "status", Tcl_NewIntObj(summary->status));
    return record;
}

int
cmd_observe_http_probe(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    if (busy(interp, state)) return TCL_ERROR;
    Arena arena = {0};
    bigip_http_probe_request request;
    if (probe_in(interp, state, objv, &arena, &request) != TCL_OK) {
        arena_free(&arena);
        return TCL_ERROR;
    }
    Wait wait = {.op = OP_HTTP_PROBE, .argument = &request};
    const int code = wait_for(interp, state, &wait, 0);
    arena_free(&arena);
    if (code != TCL_OK) return code;

    bigip_http_probe_evidence *evidence = wait.out;
    bigip_http_probe_summary summary;
    if (!bigip_http_probe_get_summary(evidence, &summary)) {
        bigip_http_probe_free(evidence);
        return refuse(interp, "internal", "bigip.tcl.native", "missing native HTTP probe evidence");
    }
    Tcl_Obj *record = probe_record(state, &summary);
    Tcl_Obj *headers = Tcl_NewListObj(0, NULL);
    Tcl_IncrRefCount(record);
    put(record, "headers", headers);
    size_t count = bigip_http_probe_header_count(evidence);
    for (size_t i = 0; i < count; i++) {
        bigip_bytes name, value;
        if (!bigip_http_probe_get_header(evidence, i, &name, &value)) {
            bigip_http_probe_free(evidence);
            Tcl_DecrRefCount(record);
            return refuse(interp, "internal", "bigip.tcl.native", "missing native HTTP header");
        }
        Tcl_Obj *fields[] = {text_out(state, name), text_out(state, value)};
        Tcl_ListObjAppendElement(NULL, headers, Tcl_NewListObj(2, fields));
    }
    bigip_http_probe_free(evidence);
    Tcl_SetObjResult(interp, record);
    Tcl_DecrRefCount(record);
    return TCL_OK;
}

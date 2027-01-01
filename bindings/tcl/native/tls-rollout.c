/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "internal.h"

#include <stdio.h>

typedef struct {
    Tcl_Interp *interp;
    State *state;
    Arena *arena;
} TlsInput;

static int
field(TlsInput *input, Tcl_Obj *dict, const char *name, bool optional, Tcl_Obj **value)
{
    Tcl_Obj *key = Tcl_NewStringObj(name, -1);
    Tcl_IncrRefCount(key);
    int status = Tcl_DictObjGet(input->interp, dict, key, value);
    Tcl_DecrRefCount(key);
    if (status == TCL_OK && *value == NULL && !optional) {
        char message[128];
        snprintf(message, sizeof message, "missing TLS rollout field %s", name);
        return invalid(input->interp, message);
    }
    return status;
}

static int
text_field(TlsInput *input, Tcl_Obj *dict, const char *name, bool optional, const char **text)
{
    Tcl_Obj *value;
    if (field(input, dict, name, optional, &value) != TCL_OK) return TCL_ERROR;
    *text = NULL;
    if (value != NULL) {
        size_t length;
        *text = arena_text_count(input->arena, input->state, value, &length);
        if (strlen(*text) != length) return invalid(input->interp, "TLS rollout text cannot contain a NUL");
    }
    return TCL_OK;
}

static int
time_field(TlsInput *input, Tcl_Obj *dict, const char *name, uint64_t *number)
{
    Tcl_Obj *value;
    if (field(input, dict, name, false, &value) != TCL_OK) return TCL_ERROR;
    char message[128];
    snprintf(message, sizeof message, "%s requires an unsigned 64-bit integer", name);
    return unsigned_in(input->interp, value, number, message);
}

static int
bool_field(TlsInput *input, Tcl_Obj *dict, const char *name, bool *flag)
{
    Tcl_Obj *value;
    int boolean;
    if (field(input, dict, name, false, &value) != TCL_OK ||
        Tcl_GetBooleanFromObj(input->interp, value, &boolean) != TCL_OK) return TCL_ERROR;
    *flag = boolean != 0;
    return TCL_OK;
}

/* Index zero corresponds to the first public C ABI selector code. */
static const char *const selectors[] = {"sni", "default-profile", "irule", "ltm-policy", NULL};

static int
path_dict_in(TlsInput *input, Tcl_Obj *dict, bigip_tls_serving_path *path)
{
    Tcl_Obj *selector;
    int index;
    if (field(input, dict, "selector", false, &selector) != TCL_OK) return TCL_ERROR;
    if (Tcl_GetIndexFromObj(input->interp, selector, selectors, "TLS selector", TCL_EXACT, &index) != TCL_OK)
        return invalid(input->interp, "unknown TLS rollout selector");
    path->selector = (uint32_t)index + 1;
    if (text_field(input, dict, "member", false, &path->member) != TCL_OK ||
        text_field(input, dict, "listener", false, &path->listener) != TCL_OK ||
        text_field(input, dict, "selector_object", true, &path->selector_object) != TCL_OK ||
        text_field(input, dict, "server_name", true, &path->server_name) != TCL_OK) return TCL_ERROR;
    return TCL_OK;
}

static int
path_in(TlsInput *input, Tcl_Obj *row, bigip_tls_serving_path *path)
{
    Tcl_Obj *dict;
    if (field(input, row, "path", false, &dict) != TCL_OK) return TCL_ERROR;
    return path_dict_in(input, dict, path);
}

static int
leaf_in(TlsInput *input, Tcl_Obj *dict, bigip_tls_rollout_leaf *leaf)
{
    if (text_field(input, dict, "serial", false, &leaf->serial) != TCL_OK ||
        text_field(input, dict, "sha256", false, &leaf->sha256) != TCL_OK) return TCL_ERROR;
    return TCL_OK;
}

static int
optional_leaf(TlsInput *input, Tcl_Obj *row, const bigip_tls_rollout_leaf **leaf)
{
    Tcl_Obj *dict;
    *leaf = NULL;
    if (field(input, row, "leaf", true, &dict) != TCL_OK) return TCL_ERROR;
    if (dict == NULL) return TCL_OK;
    bigip_tls_rollout_leaf *result = arena_alloc(input->arena, sizeof *result);
    *leaf = result;
    return leaf_in(input, dict, result);
}

static int
required_in(TlsInput *input, Tcl_Obj *row, void *target)
{
    bigip_tls_required_selection *value = target;
    if (path_in(input, row, &value->path) != TCL_OK ||
        text_field(input, row, "selector_digest", false, &value->selector_digest) != TCL_OK ||
        text_field(input, row, "verification_name", false, &value->verification_name) != TCL_OK ||
        text_field(input, row, "trust_revision", false, &value->trust_revision) != TCL_OK) return TCL_ERROR;
    return TCL_OK;
}

static int
configured_in(TlsInput *input, Tcl_Obj *row, void *target)
{
    bigip_tls_configured_selection *value = target;
    if (path_in(input, row, &value->path) != TCL_OK ||
        time_field(input, row, "observed_at", &value->observed_at) != TCL_OK ||
        text_field(input, row, "selector_digest", true, &value->selector_digest) != TCL_OK ||
        optional_leaf(input, row, &value->leaf) != TCL_OK) return TCL_ERROR;
    return TCL_OK;
}

static int
handshake_in(TlsInput *input, Tcl_Obj *row, void *target)
{
    bigip_tls_handshake_proof *value = target;
    if (path_in(input, row, &value->path) != TCL_OK ||
        text_field(input, row, "generation", false, &value->generation) != TCL_OK ||
        text_field(input, row, "scope_revision", false, &value->scope_revision) != TCL_OK ||
        text_field(input, row, "serving_member", true, &value->serving_member) != TCL_OK ||
        time_field(input, row, "observed_at", &value->observed_at) != TCL_OK ||
        bool_field(input, row, "fresh_handshake", &value->fresh_handshake) != TCL_OK ||
        optional_leaf(input, row, &value->leaf) != TCL_OK ||
        text_field(input, row, "selector_digest", true, &value->selector_digest) != TCL_OK ||
        bool_field(input, row, "chain_verified", &value->chain_verified) != TCL_OK ||
        text_field(input, row, "trust_revision", true, &value->trust_revision) != TCL_OK ||
        text_field(input, row, "verified_name", true, &value->verified_name) != TCL_OK) return TCL_ERROR;
    return TCL_OK;
}

typedef int (*decoder)(TlsInput *, Tcl_Obj *, void *);

static int
rows_in(TlsInput *input, Tcl_Obj *list, size_t width, decoder read, const void **data, size_t *count)
{
    Tcl_Obj **rows;
    Tcl_Size length;
    if (Tcl_ListObjGetElements(input->interp, list, &length, &rows) != TCL_OK) return TCL_ERROR;
    /* Tcl 8.6 takes an unsigned int allocation size. Keep the product representable on both ABIs. */
    if ((size_t)length > UINT_MAX / width) return invalid(input->interp, "too many TLS rollout evidence rows");
    *count = (size_t)length;
    *data = NULL;
    if (length == 0) return TCL_OK;
    unsigned char *records = arena_alloc(input->arena, (size_t)length * width);
    for (Tcl_Size i = 0; i < length; ++i) {
        if (read(input, rows[i], records + (size_t)i * width) != TCL_OK) return TCL_ERROR;
    }
    *data = records;
    return TCL_OK;
}

static int
request_in(TlsInput *input, Tcl_Obj *dict, bigip_tls_rollout_request *request)
{
    Tcl_Obj *leaf, *required;
    const void *rows;
    if (text_field(input, dict, "generation", false, &request->generation) != TCL_OK ||
        text_field(input, dict, "scope_revision", false, &request->scope_revision) != TCL_OK ||
        field(input, dict, "expected_leaf", false, &leaf) != TCL_OK ||
        leaf_in(input, leaf, &request->expected_leaf) != TCL_OK ||
        time_field(input, dict, "evidence_not_before", &request->evidence_not_before) != TCL_OK ||
        time_field(input, dict, "leaf_expires_at", &request->leaf_expires_at) != TCL_OK ||
        time_field(input, dict, "max_evidence_age", &request->max_evidence_age) != TCL_OK ||
        field(input, dict, "required", false, &required) != TCL_OK ||
        rows_in(input, required, sizeof *request->required, required_in, &rows, &request->required_count) != TCL_OK)
        return TCL_ERROR;
    request->required = rows;
    return TCL_OK;
}

int
tls_serving_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *request_obj, Tcl_Obj *path_obj,
               bigip_tls_rollout_request *request, bigip_tls_serving_path *path)
{
    TlsInput input = {.interp = interp, .state = state, .arena = arena};
    if (request_in(&input, request_obj, request) != TCL_OK) return TCL_ERROR;
    return path_dict_in(&input, path_obj, path);
}

int
tls_attribute(Tcl_Interp *interp, State *state, uint64_t token, Tcl_Obj *attributes)
{
    Arena arena = {0};
    TlsInput input = {.interp = interp, .state = state, .arena = &arena};
    Tcl_Size count;
    const char *member, *selector;
    int status = TCL_ERROR;
    if (Tcl_DictObjSize(NULL, attributes, &count) != TCL_OK) {
        return invalid(interp, "TLS attribution must be a dictionary");
    }
    if (text_field(&input, attributes, "member", true, &member) != TCL_OK ||
        text_field(&input, attributes, "selector_digest", true, &selector) != TCL_OK) goto done;
    if (count != (member != NULL) + (selector != NULL)) {
        status = invalid(interp, "TLS attribution supports only member and selector_digest");
        goto done;
    }
    bigip_error *error = NULL;
    if (bigip_tls_serving_set_attribution(token, member, selector, &error) == BIGIP_SUCCEEDED) {
        status = TCL_OK;
    } else {
        status = fail(interp, state, error);
    }

done:
    arena_free(&arena);
    return status;
}

static int
inventory_in(TlsInput *input, Tcl_Obj *dict, bigip_tls_configured_inventory *inventory)
{
    Tcl_Obj *selections;
    const void *rows;
    if (text_field(input, dict, "scope_revision", false, &inventory->scope_revision) != TCL_OK ||
        bool_field(input, dict, "complete", &inventory->complete) != TCL_OK ||
        field(input, dict, "selections", false, &selections) != TCL_OK ||
        rows_in(input, selections, sizeof *inventory->selections, configured_in, &rows, &inventory->selection_count) != TCL_OK)
        return TCL_ERROR;
    inventory->selections = rows;
    return TCL_OK;
}

static Tcl_Obj *
path_out(State *state, bigip_tls_serving_path path)
{
    Tcl_Obj *dict = Tcl_NewDictObj();
    put(dict, "member", new_text(state, path.member));
    put(dict, "listener", new_text(state, path.listener));
    put(dict, "selector", Tcl_NewStringObj(selectors[path.selector - 1], -1));
    if (path.selector_object != NULL) put(dict, "selector_object", new_text(state, path.selector_object));
    if (path.server_name != NULL) put(dict, "server_name", new_text(state, path.server_name));
    return dict;
}

int
tls_receipt_out(Tcl_Interp *interp, State *state, const bigip_tls_serving_receipt *receipt)
{
    bigip_tls_handshake_proof proof;
    bigip_tls_rollout_leaf identity;
    if (!bigip_tls_serving_receipt_get(receipt, &proof, &identity) ||
        proof.path.selector == 0 || proof.path.selector >= sizeof selectors / sizeof selectors[0]) {
        return refuse(interp, "internal", "bigip.tcl.native", "missing native TLS serving receipt");
    }

    Tcl_Obj *dict = Tcl_NewDictObj();
    put(dict, "generation", new_text(state, proof.generation));
    put(dict, "scope_revision", new_text(state, proof.scope_revision));
    put(dict, "path", path_out(state, proof.path));
    put(dict, "observed_at", new_revision(proof.observed_at));
    put(dict, "fresh_handshake", Tcl_NewBooleanObj(proof.fresh_handshake));
    put(dict, "chain_verified", Tcl_NewBooleanObj(proof.chain_verified));
    if (proof.serving_member != NULL) put(dict, "serving_member", new_text(state, proof.serving_member));
    if (proof.selector_digest != NULL) put(dict, "selector_digest", new_text(state, proof.selector_digest));
    if (proof.trust_revision != NULL) put(dict, "trust_revision", new_text(state, proof.trust_revision));
    if (proof.verified_name != NULL) put(dict, "verified_name", new_text(state, proof.verified_name));
    if (proof.leaf != NULL) {
        Tcl_Obj *leaf = Tcl_NewDictObj();
        put(leaf, "serial", new_text(state, proof.leaf->serial));
        put(leaf, "sha256", new_text(state, proof.leaf->sha256));
        put(dict, "leaf", leaf);
    }
    Tcl_SetObjResult(interp, dict);
    return TCL_OK;
}

static int
report_out(Tcl_Interp *interp, State *state, const bigip_tls_rollout_report *report)
{
    static const char *const holds[] = {
        NULL, "empty-scope", "invalid-scope", "outside-validity", "incomplete-inventory",
        "scope-revision-changed", "unexpected-selection",
    };
    static const char *const statuses[] = {
        NULL, "absent-configuration", "ambiguous-configuration", "stale-configuration", "unverified-selector",
        "changed-selector", "unknown-configured-leaf", "wrong-configured-leaf", "missing-handshake",
        "unbound-handshake", "stale-handshake", "ambiguous-handshake", "handshake-not-fresh", "unverified-member",
        "unverified-trust", "unknown-served-leaf", "wrong-served-leaf", "verified",
    };
    bigip_tls_rollout_summary summary;
    if (!bigip_tls_rollout_get_summary(report, &summary)) return invalid(interp, "missing native TLS rollout report");

    Tcl_Obj *result = Tcl_NewDictObj();
    Tcl_IncrRefCount(result);
    Tcl_Obj *scope = Tcl_NewListObj(0, NULL);
    Tcl_Obj *selections = Tcl_NewListObj(0, NULL);
    put(result, "scope_holds", scope);
    put(result, "selections", selections);
    put(result, "generation", new_text(state, summary.generation));
    put(result, "reviewed_scope_revision", new_text(state, summary.reviewed_scope_revision));
    put(result, "observed_scope_revision", new_text(state, summary.observed_scope_revision));
    put(result, "evaluated_at", new_revision(summary.evaluated_at));
    put(result, "complete", Tcl_NewBooleanObj(summary.complete));
    const size_t hold_count = bigip_tls_rollout_hold_count(report);
    const size_t count = bigip_tls_rollout_selection_count(report);
    int status = TCL_OK;
    for (size_t i = 0; i < hold_count; ++i) {
        uint32_t code = bigip_tls_rollout_hold_at(report, i);
        if (code == 0 || code >= sizeof holds / sizeof holds[0]) {
            status = invalid(interp, "unknown native TLS rollout hold");
            goto done;
        }
        Tcl_ListObjAppendElement(NULL, scope, Tcl_NewStringObj(holds[code], -1));
    }
    for (size_t i = 0; i < count; ++i) {
        bigip_tls_selection_verification selection;
        if (!bigip_tls_rollout_selection_at(report, i, &selection) ||
            selection.status == 0 || selection.status >= sizeof statuses / sizeof statuses[0] ||
            selection.path.selector == 0 || selection.path.selector >= sizeof selectors / sizeof selectors[0]) {
            status = invalid(interp, "invalid native TLS rollout selection");
            goto done;
        }
        Tcl_Obj *row = Tcl_NewDictObj();
        put(row, "path", path_out(state, selection.path));
        put(row, "status", Tcl_NewStringObj(statuses[selection.status], -1));
        Tcl_ListObjAppendElement(NULL, selections, row);
    }
    Tcl_SetObjResult(interp, result);

done:
    Tcl_DecrRefCount(result);
    return status;
}

int
cmd_verify_tls_rollout(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Arena arena = {0};
    TlsInput input = {.interp = interp, .state = state, .arena = &arena};
    bigip_tls_rollout_request request = {0};
    bigip_tls_configured_inventory inventory = {0};
    bigip_tls_rollout_report *report = NULL;
    bigip_error *error = NULL;
    const void *proofs;
    size_t count;
    uint64_t now;
    int status = TCL_ERROR;
    if (unsigned_in(interp, objv[3], &now, "now requires an unsigned 64-bit integer") != TCL_OK ||
        request_in(&input, objv[0], &request) != TCL_OK ||
        inventory_in(&input, objv[1], &inventory) != TCL_OK ||
        rows_in(&input, objv[2], sizeof(bigip_tls_handshake_proof), handshake_in, &proofs, &count) != TCL_OK)
        goto done;
    if (bigip_tls_verify_rollout(&request, &inventory, proofs, count, now, &report, &error) != BIGIP_SUCCEEDED) {
        status = fail(interp, state, error);
    } else {
        status = report_out(interp, state, report);
    }

done:
    bigip_tls_rollout_free(report);
    arena_free(&arena);
    return status;
}

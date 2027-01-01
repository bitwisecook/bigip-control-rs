/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "adaptor.h"

static VALUE
field(VALUE record, const char *name)
{
    return rb_funcall(record, rb_intern(name), 0);
}

static const char *
text_field(arena *inputs, VALUE record, const char *name, bool optional)
{
    VALUE value = field(record, name);
    if (optional && NIL_P(value)) return NULL;
    Check_Type(value, T_STRING);
    return arena_text(inputs, value, name);
}

static uint64_t
time_field(VALUE record, const char *name)
{
    return cache_number(field(record, name), name);
}

static bool
bool_field(VALUE record, const char *name)
{
    VALUE value = field(record, name);
    if (value != Qtrue && value != Qfalse) rb_raise(rb_eTypeError, "%s must be true or false", name);
    return value == Qtrue;
}

static const char *const selectors[] = { NULL, "sni", "default_profile", "irule", "ltm_policy" };

bigip_tls_serving_path
ruby_tls_path(arena *inputs, VALUE path)
{
    VALUE selector = field(path, "selector");
    if (!SYMBOL_P(selector)) rb_raise(rb_eTypeError, "selector must be a Symbol");

    for (uint32_t i = 1; i < sizeof selectors / sizeof selectors[0]; ++i) {
        if (SYM2ID(selector) == rb_intern(selectors[i])) {
            return (bigip_tls_serving_path) {
                .member = text_field(inputs, path, "member", false),
                .listener = text_field(inputs, path, "listener", false),
                .selector = i,
                .selector_object = text_field(inputs, path, "selector_object", true),
                .server_name = text_field(inputs, path, "server_name", true),
            };
        }
    }
    rb_raise(rb_eArgError, "unknown TLS rollout selector");
}

static bigip_tls_rollout_leaf
leaf_record(arena *inputs, VALUE leaf)
{
    return (bigip_tls_rollout_leaf) {
        .serial = text_field(inputs, leaf, "serial", false),
        .sha256 = text_field(inputs, leaf, "sha256", false),
    };
}

static const bigip_tls_rollout_leaf *
optional_leaf(arena *inputs, VALUE row)
{
    VALUE value = field(row, "leaf");
    if (NIL_P(value)) return NULL;
    bigip_tls_rollout_leaf *leaf = arena_alloc(inputs, sizeof *leaf);
    *leaf = leaf_record(inputs, value);
    return leaf;
}

static void *
records(arena *inputs, VALUE array, size_t width, size_t *count)
{
    Check_Type(array, T_ARRAY);
    *count = (size_t) RARRAY_LEN(array);
    if (*count > SIZE_MAX / width) rb_raise(rb_eArgError, "TLS evidence array is too large");
    return arena_alloc(inputs, *count * width);
}

bigip_tls_rollout_request
ruby_tls_request(arena *inputs, VALUE value)
{
    VALUE array = field(value, "required");
    size_t count;
    bigip_tls_required_selection *required = records(inputs, array, sizeof *required, &count);
    for (size_t i = 0; i < count; ++i) {
        VALUE row = rb_ary_entry(array, (long) i);
        required[i] = (bigip_tls_required_selection) {
            .path = ruby_tls_path(inputs, field(row, "path")),
            .selector_digest = text_field(inputs, row, "selector_digest", false),
            .verification_name = text_field(inputs, row, "verification_name", false),
            .trust_revision = text_field(inputs, row, "trust_revision", false),
        };
    }
    return (bigip_tls_rollout_request) {
        .generation = text_field(inputs, value, "generation", false),
        .scope_revision = text_field(inputs, value, "scope_revision", false),
        .expected_leaf = leaf_record(inputs, field(value, "expected_leaf")),
        .evidence_not_before = time_field(value, "evidence_not_before"),
        .leaf_expires_at = time_field(value, "leaf_expires_at"),
        .max_evidence_age = time_field(value, "max_evidence_age"),
        .required = required,
        .required_count = count,
    };
}

static bigip_tls_configured_inventory
read_inventory(arena *inputs, VALUE value)
{
    VALUE array = field(value, "selections");
    size_t count;
    bigip_tls_configured_selection *selections = records(inputs, array, sizeof *selections, &count);
    for (size_t i = 0; i < count; ++i) {
        VALUE row = rb_ary_entry(array, (long) i);
        selections[i] = (bigip_tls_configured_selection) {
            .path = ruby_tls_path(inputs, field(row, "path")),
            .observed_at = time_field(row, "observed_at"),
            .selector_digest = text_field(inputs, row, "selector_digest", true),
            .leaf = optional_leaf(inputs, row),
        };
    }
    return (bigip_tls_configured_inventory) {
        .scope_revision = text_field(inputs, value, "scope_revision", false),
        .complete = bool_field(value, "complete"),
        .selections = selections,
        .selection_count = count,
    };
}

static const bigip_tls_handshake_proof *
read_proofs(arena *inputs, VALUE array, size_t *count)
{
    bigip_tls_handshake_proof *proofs = records(inputs, array, sizeof *proofs, count);
    for (size_t i = 0; i < *count; ++i) {
        VALUE row = rb_ary_entry(array, (long) i);
        proofs[i] = (bigip_tls_handshake_proof) {
            .generation = text_field(inputs, row, "generation", false),
            .scope_revision = text_field(inputs, row, "scope_revision", false),
            .path = ruby_tls_path(inputs, field(row, "path")),
            .serving_member = text_field(inputs, row, "serving_member", true),
            .observed_at = time_field(row, "observed_at"),
            .fresh_handshake = bool_field(row, "fresh_handshake"),
            .leaf = optional_leaf(inputs, row),
            .selector_digest = text_field(inputs, row, "selector_digest", true),
            .chain_verified = bool_field(row, "chain_verified"),
            .trust_revision = text_field(inputs, row, "trust_revision", true),
            .verified_name = text_field(inputs, row, "verified_name", true),
        };
    }
    return proofs;
}

static VALUE
code_symbol(uint32_t code, const char *const *names, size_t size)
{
    if (!code || code >= size) rb_raise(rb_eRuntimeError, "unknown native TLS rollout code");
    return ID2SYM(rb_intern(names[code]));
}

#define TLS_CODE(code, table) code_symbol((code), (table), sizeof(table) / sizeof((table)[0]))

static VALUE
copy_path(bigip_tls_serving_path path)
{
    return rb_ary_new_from_args(5, str(path.member), str(path.listener), TLS_CODE(path.selector, selectors),
        str(path.selector_object), str(path.server_name));
}

VALUE
ruby_tls_receipt(const bigip_tls_serving_receipt *receipt)
{
    bigip_tls_handshake_proof proof;
    bigip_tls_rollout_leaf identity;
    if (!bigip_tls_serving_receipt_get(receipt, &proof, &identity))
        rb_raise(rb_eRuntimeError, "missing native TLS serving receipt");

    VALUE leaf = proof.leaf == NULL ? Qnil :
        rb_ary_new_from_args(2, str(proof.leaf->serial), str(proof.leaf->sha256));
    return rb_ary_new_from_args(11, str(proof.generation), str(proof.scope_revision), copy_path(proof.path),
        str(proof.serving_member), ULL2NUM(proof.observed_at), proof.fresh_handshake ? Qtrue : Qfalse,
        leaf, str(proof.selector_digest), proof.chain_verified ? Qtrue : Qfalse,
        str(proof.trust_revision), str(proof.verified_name));
}

static VALUE
rollout_report(VALUE data)
{
    bigip_tls_rollout_report *report = (bigip_tls_rollout_report *) data;
    bigip_tls_rollout_summary summary;
    if (!bigip_tls_rollout_get_summary(report, &summary)) rb_raise(rb_eRuntimeError, "missing TLS rollout report");

    static const char *const holds[] = {
        NULL, "empty_scope", "invalid_scope", "outside_validity", "incomplete_inventory",
        "scope_revision_changed", "unexpected_selection",
    };
    static const char *const statuses[] = {
        NULL, "absent_configuration", "ambiguous_configuration", "stale_configuration", "unverified_selector",
        "changed_selector", "unknown_configured_leaf", "wrong_configured_leaf", "missing_handshake",
        "unbound_handshake", "stale_handshake", "ambiguous_handshake", "handshake_not_fresh", "unverified_member",
        "unverified_trust", "unknown_served_leaf", "wrong_served_leaf", "verified",
    };
    VALUE scope = rb_ary_new();
    const size_t hold_count = bigip_tls_rollout_hold_count(report);
    for (size_t i = 0; i < hold_count; ++i)
        rb_ary_push(scope, TLS_CODE(bigip_tls_rollout_hold_at(report, i), holds));

    VALUE selections = rb_ary_new();
    const size_t count = bigip_tls_rollout_selection_count(report);
    for (size_t i = 0; i < count; ++i) {
        bigip_tls_selection_verification entry;
        if (!bigip_tls_rollout_selection_at(report, i, &entry))
            rb_raise(rb_eRuntimeError, "missing TLS rollout selection");
        rb_ary_push(selections, rb_ary_new_from_args(2, copy_path(entry.path), TLS_CODE(entry.status, statuses)));
    }
    return rb_ary_new_from_args(7, str(summary.generation), str(summary.reviewed_scope_revision),
        str(summary.observed_scope_revision), ULL2NUM(summary.evaluated_at), summary.complete ? Qtrue : Qfalse,
        scope, selections);
}

static VALUE
rollout_free(VALUE data)
{
    bigip_tls_rollout_free((bigip_tls_rollout_report *) data);
    return Qnil;
}

static VALUE
native_verify_tls_rollout(VALUE module, VALUE request, VALUE inventory, VALUE proofs, VALUE now)
{
    (void) module;
    uint64_t time = cache_number(now, "now");
    arena *inputs;
    VALUE holder = arena_new(&inputs);
    bigip_tls_rollout_request approved = ruby_tls_request(inputs, request);
    bigip_tls_configured_inventory configured = read_inventory(inputs, inventory);
    size_t count;
    const bigip_tls_handshake_proof *handshakes = read_proofs(inputs, proofs, &count);
    bigip_tls_rollout_report *report = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_tls_verify_rollout(&approved, &configured, handshakes, count, time, &report, &error);
    RB_GC_GUARD(holder);
    if (result != BIGIP_SUCCEEDED) {
        bigip_tls_rollout_free(report);
        raise_error(error, Qnil, Qnil);
    }
    return rb_ensure(rollout_report, (VALUE) report, rollout_free, (VALUE) report);
}

void
define_tls_rollout_methods(void)
{
    rb_define_module_function(mAdaptorNative, "native_verify_tls_rollout", native_verify_tls_rollout, 4);
}

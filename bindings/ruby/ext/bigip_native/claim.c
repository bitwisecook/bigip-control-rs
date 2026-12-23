/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Claim.
 */

#include "adaptor.h"

/* A Claim, or nil. Its Key is a copy, so it stays valid after the claims are freed. */
static VALUE claim_value(const bigip_claim *claim) {
    if (claim == NULL) {
        return Qnil;
    }
    VALUE key_object = key_value(bigip_key_copy(bigip_claim_key(claim)), true, Qnil);
    VALUE managed = rb_ary_new();
    for (size_t i = 0; i < bigip_claim_managed_count(claim); ++i) {
        rb_ary_push(managed, str(bigip_claim_managed_at(claim, i)));
    }
    uint64_t revision = 0;
    VALUE arguments[] = {
        str(bigip_claim_authority(claim)),
        key_object,
        str(bigip_claim_owner(claim)),
        rb_obj_freeze(managed),
        bigip_claim_revision(claim, &revision) ? ULL2NUM(revision) : Qnil,
        str(bigip_claim_digest(claim)),
        str(bigip_claim_actor(claim)),
        str(bigip_claim_approval(claim)),
        ULL2NUM(bigip_claim_at(claim)),
    };
    return rb_funcallv(cClaim, id_new, 9, arguments);
}

static VALUE
convert_claims(VALUE data)
{
    bigip_claims *claims = (bigip_claims *)data;
    VALUE list = rb_ary_new();
    for (size_t i = 0; i < bigip_claims_count(claims); ++i) {
        rb_ary_push(list, claim_value(bigip_claims_at(claims, i)));
    }
    return rb_obj_freeze(list);
}

static VALUE
free_claims(VALUE data)
{
    bigip_claims_free((bigip_claims *)data);
    return Qnil;
}

/* An Array with a Claim, or nil, for each key. Frees the claims. */
VALUE
claims_value(bigip_claims *claims) {
    return rb_ensure(convert_claims, (VALUE)claims, free_claims, (VALUE)claims);
}

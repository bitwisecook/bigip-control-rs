/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Claim.
 */

#include "adaptor.h"

struct claims_conversion {
    bigip_claims *claims;
    const bigip_device *device;
    VALUE adaptor;
};

/* A Claim, or nil. Its Key is a copy, so it stays valid after the claims are freed. */
static VALUE
claim_value(const bigip_claim *claim, const bigip_device *device, VALUE adaptor)
{
    if (claim == NULL) {
        return Qnil;
    }
    const bigip_key *lent = bigip_claim_key(claim);
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    if (bigip_device_key(device, bigip_key_kind(lent), bigip_key_name(lent), &key, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, adaptor, Qnil);
    }
    VALUE key_object = key_value(key, true, Qnil);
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
    struct claims_conversion *self = (struct claims_conversion *) data;
    VALUE list = rb_ary_new();
    for (size_t i = 0; i < bigip_claims_count(self->claims); ++i) {
        rb_ary_push(list, claim_value(bigip_claims_at(self->claims, i), self->device, self->adaptor));
    }
    return rb_obj_freeze(list);
}

static VALUE
free_claims(VALUE data)
{
    bigip_claims_free(((struct claims_conversion *) data)->claims);
    return Qnil;
}

/* An Array with a Claim, or nil, for each key. Frees the claims. */
VALUE
claims_value(bigip_claims *claims, const bigip_device *device, VALUE adaptor)
{
    struct claims_conversion data = {claims, device, adaptor};
    return rb_ensure(convert_claims, (VALUE) &data, free_claims, (VALUE) &data);
}

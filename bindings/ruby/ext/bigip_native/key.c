/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Key.
 */

#include "adaptor.h"

const bigip_key *
key_of(VALUE object)
{
    return unwrap(object, &key_type, "BigIP::Key")->pointer;
}

/* A Key with its kind and name. The owner keeps a lent key valid. */
VALUE
key_value(const bigip_key *key, bool owned, VALUE owner)
{
    VALUE object = wrap(cKey, &key_type, (void *) key, Qnil, owned ? Qnil : owner);
    rb_ivar_set(object, rb_intern("@kind"), str(bigip_key_kind(key)));
    rb_ivar_set(object, rb_intern("@name"), str(bigip_key_name(key)));
    return rb_obj_freeze(object);
}

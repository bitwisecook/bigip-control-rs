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

/* A Key with its kind, its name and the Key of its object. The owner keeps a lent key valid. */
VALUE
key_value(const bigip_key *key, bool owned, VALUE owner)
{
    VALUE object = wrap(cKey, &key_type, (void *) key, Qnil, owned ? Qnil : owner);
    rb_ivar_set(object, rb_intern("@kind"), str(bigip_key_kind(key)));
    rb_ivar_set(object, rb_intern("@name"), str(bigip_key_name(key)));
    const bigip_key *parent = bigip_key_parent(key);
    rb_ivar_set(object, rb_intern("@parent"),
                parent != NULL ? key_value(parent, false, owned ? object : owner) : Qnil);
    return rb_obj_freeze(object);
}

/* key.part(kind, name) => Key */
static VALUE key_part(VALUE self, VALUE kind, VALUE name) {
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *kind_text = arena_text(memory, kind, "the kind");
    const char *name_text = arena_text(memory, name, "the name");
    bigip_key *part = NULL;
    bigip_error *error = NULL;
    if (bigip_key_part(key_of(self), kind_text, name_text, &part, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    RB_GC_GUARD(holder);
    return key_value(part, true, Qnil);
}

/* AdaptorNative.key(kind, name) => Key */
static VALUE key_new(VALUE self, VALUE kind, VALUE name) {
    (void) self;
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *kind_text = arena_text(memory, kind, "the kind");
    const char *name_text = arena_text(memory, name, "the name");
    bigip_key *key = NULL;
    bigip_error *error = NULL;
    if (bigip_key_new(kind_text, name_text, &key, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    RB_GC_GUARD(holder);
    return key_value(key, true, Qnil);
}

void define_key_methods(void) {
    rb_define_private_method(cKey, "native_part", key_part, 2);
    rb_define_singleton_method(mAdaptorNative, "key", key_new, 2);
}

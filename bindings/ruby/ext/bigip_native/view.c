/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * View, Observation and Field.
 */

#include "adaptor.h"

static int
freeze_value(VALUE key, VALUE value, VALUE unused)
{
    (void) key;
    (void) unused;
    rb_obj_freeze(value);
    return ST_CONTINUE;
}

static VALUE
field_value(const bigip_field *field)
{
    static const char *states[] = {"known", "null", "unset", "unread", "opaque"};
    VALUE state = ID2SYM(rb_intern(field->state <= BIGIP_FIELD_OPAQUE ? states[field->state] : "unknown"));
    VALUE value = field->state == BIGIP_FIELD_OPAQUE && field->value.type == BIGIP_DATA_NONE
                      ? str(field->value.text) : data_value(&field->value);
    if (field->state != BIGIP_FIELD_KNOWN && field->state != BIGIP_FIELD_OPAQUE) {
        value = Qnil;
    }
    return rb_funcall(cField, id_new, 4, str(field->name), state, value, data_type(&field->value));
}

static bool
same_key(const bigip_key *one, const bigip_key *other)
{
    return one != NULL && other != NULL && strcmp(bigip_key_kind(one), bigip_key_kind(other)) == 0
           && strcmp(bigip_key_name(one), bigip_key_name(other)) == 0;
}

VALUE
observation_value(const bigip_observation *observation, const bigip_view *view, VALUE owner)
{
    const char *source = bigip_observation_source(observation);
    VALUE fields = rb_hash_new();
    VALUE sources = rb_hash_new();
    for (size_t i = 0; i < bigip_observation_field_count(observation); ++i) {
        const bigip_field *field = bigip_observation_field_at(observation, i);
        VALUE name = str(field->name);
        rb_hash_aset(fields, name, field_value(field));
        const char *driver = bigip_observation_field_source(observation, field->name);
        if (driver != NULL && source != NULL && strcmp(driver, source) != 0) {
            rb_hash_aset(sources, name, str(driver));
        }
    }
    /* The value of each other driver, for each field of this object that two drivers give. */
    const bigip_key *key = bigip_observation_key(observation);
    VALUE differences = rb_hash_new();
    for (size_t i = 0; i < bigip_view_difference_count(view); ++i) {
        const bigip_difference *difference = bigip_view_difference_at(view, i);
        if (difference == NULL || difference->other == NULL || !same_key(difference->key, key)) {
            continue;
        }
        VALUE name = str(difference->field);
        VALUE others = rb_hash_aref(differences, name);
        if (NIL_P(others)) {
            others = rb_ary_new();
            rb_hash_aset(differences, name, others);
        }
        rb_ary_push(others, rb_obj_freeze(rb_assoc_new(str(difference->source), field_value(difference->other))));
    }
    rb_hash_foreach(differences, freeze_value, Qnil);
    VALUE parts = rb_hash_new();
    for (size_t i = 0; i < bigip_observation_part_count(observation); ++i) {
        rb_hash_aset(parts, str(bigip_observation_part_name(observation, i)),
                     observation_value(bigip_observation_part_at(observation, i), view, owner));
    }
    int32_t presence = bigip_observation_presence(observation);
    uint64_t revision = 0;
    VALUE arguments[] = {
        key_value(key, false, owner),
        str(source),
        ID2SYM(rb_intern(presence > 0 ? "present" : presence == 0 ? "absent" : "unknown")),
        bigip_observation_revision(observation, &revision) ? ULL2NUM(revision) : Qnil,
        rb_obj_freeze(fields),
        rb_obj_freeze(parts),
        rb_obj_freeze(sources),
        rb_obj_freeze(differences),
    };
    return rb_funcallv(cObservation, id_new, 8, arguments);
}

/* Each difference of the view: [key, field, kept source, kept Field or nil, source, Field]. */
VALUE
view_differences(const bigip_view *view, VALUE owner)
{
    VALUE list = rb_ary_new();
    for (size_t i = 0; i < bigip_view_difference_count(view); ++i) {
        const bigip_difference *difference = bigip_view_difference_at(view, i);
        if (difference == NULL || difference->other == NULL) {
            continue;
        }
        VALUE entry = rb_ary_new_from_args(6, key_value(difference->key, false, owner), str(difference->field),
                                           str(difference->kept_source),
                                           difference->kept == NULL ? Qnil : field_value(difference->kept),
                                           str(difference->source), field_value(difference->other));
        rb_ary_push(list, rb_obj_freeze(entry));
    }
    return rb_obj_freeze(list);
}

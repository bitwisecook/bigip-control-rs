/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* A view and its observations as Tcl values, and the native view for `adopt -expected`. */

#include "internal.h"

static Tcl_Obj *
field_out(State *state, const bigip_field *field)
{
    static const char *const states[] = {"known", "null", "unset", "unread", "opaque"};
    Tcl_Obj *item = Tcl_NewDictObj();
    put(item, "state", Tcl_NewStringObj(field->state <= BIGIP_FIELD_OPAQUE ? states[field->state] : "unread", -1));
    if (field->state == BIGIP_FIELD_KNOWN) {
        put(item, "type", Tcl_NewStringObj(data_type(&field->value), -1));
        put(item, "value", data_out(state, &field->value));
    } else if (field->state == BIGIP_FIELD_OPAQUE) {
        put(item, "value", new_text(state, field->value.text));
    }
    return item;
}

static bool
same_key(const bigip_key *one, const bigip_key *other)
{
    return strcmp(bigip_key_kind(one), bigip_key_kind(other)) == 0 &&
           strcmp(bigip_key_name(one), bigip_key_name(other)) == 0;
}

static Tcl_Obj *
observation_out(State *state, const bigip_observation *observation, const bigip_view *view)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    const bigip_key *key = bigip_observation_key(observation);
    const char *source = bigip_observation_source(observation);
    put(value, "key", key_out(state, key));
    put(value, "source", new_text(state, source));
    int32_t presence = bigip_observation_presence(observation);
    put(value, "presence", Tcl_NewStringObj(presence > 0 ? "present" : presence == 0 ? "absent" : "unknown", -1));
    uint64_t revision;
    if (bigip_observation_revision(observation, &revision)) {
        put(value, "revision", Tcl_NewWideIntObj((Tcl_WideInt) revision));
    }
    Tcl_Obj *fields = Tcl_NewDictObj();
    /* The driver of each field that another driver gave, because the driver of the source does
     * not give it. */
    Tcl_Obj *sources = Tcl_NewDictObj();
    size_t count = bigip_observation_field_count(observation);
    for (size_t i = 0; i < count; ++i) {
        const bigip_field *field = bigip_observation_field_at(observation, i);
        Tcl_DictObjPut(NULL, fields, new_text(state, field->name), field_out(state, field));
        const char *driver = bigip_observation_field_source(observation, field->name);
        if (driver != NULL && source != NULL && strcmp(driver, source) != 0) {
            Tcl_DictObjPut(NULL, sources, new_text(state, field->name), new_text(state, driver));
        }
    }
    put(value, "fields", fields);
    put(value, "sources", sources);
    /* Each field that another driver gives with a different value: a dictionary from that driver
     * to its value. The field keeps the value of the first driver. */
    Tcl_Obj *differences = Tcl_NewDictObj();
    count = bigip_view_difference_count(view);
    for (size_t i = 0; i < count; ++i) {
        const bigip_difference *difference = bigip_view_difference_at(view, i);
        if (difference == NULL || difference->other == NULL || !same_key(difference->key, key)) {
            continue;
        }
        Tcl_Obj *name = new_text(state, difference->field);
        Tcl_Obj *others = NULL;
        if (Tcl_DictObjGet(NULL, differences, name, &others) != TCL_OK || others == NULL) {
            others = Tcl_NewDictObj();
        } else if (Tcl_IsShared(others)) {
            others = Tcl_DuplicateObj(others);
        }
        Tcl_DictObjPut(NULL, others, new_text(state, difference->source), field_out(state, difference->other));
        Tcl_DictObjPut(NULL, differences, name, others);
    }
    put(value, "differences", differences);
    Tcl_Obj *parts = Tcl_NewDictObj();
    count = bigip_observation_part_count(observation);
    for (size_t i = 0; i < count; ++i) {
        Tcl_DictObjPut(NULL, parts, new_text(state, bigip_observation_part_name(observation, i)),
                       observation_out(state, bigip_observation_part_at(observation, i), view));
    }
    put(value, "parts", parts);
    return value;
}

/* Each field that two drivers give with different values: a list of dictionaries with the key,
 * the field, the source of the kept value, the kept value if there is one, and the others, a
 * dictionary from each other driver to its value. */
static Tcl_Obj *
differences_out(State *state, const bigip_view *view)
{
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    const bigip_difference *last = NULL;
    Tcl_Obj *item = NULL, *others = NULL;
    size_t count = bigip_view_difference_count(view);
    for (size_t i = 0; i < count; ++i) {
        const bigip_difference *difference = bigip_view_difference_at(view, i);
        if (difference == NULL || difference->other == NULL) {
            continue;
        }
        /* The library gives one entry for each other driver, and the entries of a field are
         * together. */
        if (last == NULL || !same_key(last->key, difference->key) || strcmp(last->field, difference->field) != 0) {
            if (item != NULL) {
                put(item, "others", others);
                Tcl_ListObjAppendElement(NULL, list, item);
            }
            item = Tcl_NewDictObj();
            others = Tcl_NewDictObj();
            put(item, "key", key_out(state, difference->key));
            put(item, "field", new_text(state, difference->field));
            put(item, "source", new_text(state, difference->kept_source));
            if (difference->kept != NULL) {
                put(item, "kept", field_out(state, difference->kept));
            }
        }
        Tcl_DictObjPut(NULL, others, new_text(state, difference->source), field_out(state, difference->other));
        last = difference;
    }
    if (item != NULL) {
        put(item, "others", others);
        Tcl_ListObjAppendElement(NULL, list, item);
    }
    return list;
}

Tcl_Obj *
view_out(State *state, const bigip_view *view)
{
    Tcl_Obj *value = Tcl_NewDictObj();
    put(value, "authority", new_text(state, bigip_view_authority(view)));
    Tcl_Obj *objects = Tcl_NewDictObj();
    size_t count = bigip_view_count(view);
    for (size_t i = 0; i < count; ++i) {
        const bigip_observation *observation = bigip_view_at(view, i);
        Tcl_DictObjPut(NULL, objects, key_out(state, bigip_observation_key(observation)),
                       observation_out(state, observation, view));
    }
    put(value, "objects", objects);
    put(value, "differences", differences_out(state, view));
    return value;
}


void
retained_release(Retained *retained)
{
    if (retained != NULL && --retained->refs == 0) {
        bigip_view_free(retained->view);
        Tcl_Free((char *) retained);
    }
}

static void
retained_free(Tcl_Obj *value)
{
    retained_release(value->internalRep.twoPtrValue.ptr1);
}

static void retained_dup(Tcl_Obj *source, Tcl_Obj *copy);

static void
retained_string(Tcl_Obj *value)
{
    static const char prefix[] = "bigip view of ";
    const Retained *retained = value->internalRep.twoPtrValue.ptr1;
    const char *authority = bigip_view_authority(retained->view);
    size_t length = sizeof prefix - 1 + strlen(authority);
    value->bytes = Tcl_Alloc(length + 1);
    memcpy(value->bytes, prefix, sizeof prefix - 1);
    memcpy(value->bytes + sizeof prefix - 1, authority, strlen(authority) + 1);
    value->length = (Tcl_Size) length;
}

static const Tcl_ObjType RETAINED_VIEW = {
    .name = "bigip-view",
    .freeIntRepProc = retained_free,
    .dupIntRepProc = retained_dup,
    .updateStringProc = retained_string,
    .setFromAnyProc = NULL,
};

static void
retained_dup(Tcl_Obj *source, Tcl_Obj *copy)
{
    Retained *retained = source->internalRep.twoPtrValue.ptr1;
    ++retained->refs;
    copy->internalRep.twoPtrValue.ptr1 = retained;
    copy->internalRep.twoPtrValue.ptr2 = NULL;
    copy->typePtr = &RETAINED_VIEW;
}

/* Takes the view. */
Tcl_Obj *
retained_out(bigip_view *view)
{
    Retained *retained = (Retained *) Tcl_Alloc(sizeof(Retained));
    retained->refs = 1;
    retained->view = view;
    Tcl_Obj *value = Tcl_NewObj();
    Tcl_InvalidateStringRep(value);
    value->internalRep.twoPtrValue.ptr1 = retained;
    value->internalRep.twoPtrValue.ptr2 = NULL;
    value->typePtr = &RETAINED_VIEW;
    return value;
}

/* The view of the `native` value of a view, or NULL for an empty value. The caller holds it, and
 * gives it back with retained_release(). */
int
retained_in(Tcl_Interp *interp, Tcl_Obj *value, Retained **retained)
{
    *retained = NULL;
    if (value->typePtr == &RETAINED_VIEW) {
        *retained = value->internalRep.twoPtrValue.ptr1;
        ++(*retained)->refs;
        return TCL_OK;
    }
    if (Tcl_GetCharLength(value) == 0) {
        return TCL_OK;
    }
    return invalid(interp, "-expected takes a view of a load: its native value has no view");
}

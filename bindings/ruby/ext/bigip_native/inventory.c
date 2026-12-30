/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "adaptor.h"

static VALUE cSnapshot, cScan, cCursor, cPageStorage, cSet, cProjectionStorage;

#define INVENTORY_HANDLE(type, label, release)                         \
    static void type##_free(void *data) {                               \
        handle *self = data;                                           \
        release(self->pointer);                                         \
        ruby_xfree(self);                                               \
    }                                                                   \
    static const rb_data_type_t type = {                                 \
        .wrap_struct_name = label, .function = {.dfree = type##_free}};

INVENTORY_HANDLE(snapshot_type, "BigIP::InventorySnapshot", bigip_inventory_snapshot_free)
INVENTORY_HANDLE(scan_type, "BigIP::InventoryScan", bigip_inventory_scan_free)
INVENTORY_HANDLE(cursor_type, "BigIP::InventoryCursor", bigip_inventory_cursor_free)
INVENTORY_HANDLE(page_type, "BigIP inventory page storage", bigip_inventory_page_free)

INVENTORY_HANDLE(projection_type, "BigIP inventory projection storage", bigip_rest_inventory_free)

static void
inventory_set_mark(void *data)
{
    handle *self = data;
    rb_gc_mark(self->owner);
}

static void
inventory_set_free(void *data)
{
    handle *self = data;
    bigip_inventory_set_free(self->pointer);
    ruby_xfree(self);
}

static const rb_data_type_t set_type = {
    .wrap_struct_name = "BigIP::InventorySet",
    .function = {.dmark = inventory_set_mark, .dfree = inventory_set_free}};

VALUE
inventory_set_value(bigip_inventory_set *pointer, VALUE waits_holder, group *waits)
{
    VALUE result = wrap(cSet, &set_type, pointer, Qnil, waits_holder);
    ((handle *)RTYPEDDATA_DATA(result))->group = waits;
    return result;
}

#define SNAPSHOT(self) unwrap(self, &snapshot_type, "BigIP::InventorySnapshot")->pointer
#define SCAN(self) unwrap(self, &scan_type, "BigIP::InventoryScan")->pointer

VALUE
inventory_snapshot_value(bigip_inventory_snapshot *pointer)
{
    return wrap(cSnapshot, &snapshot_type, pointer, Qnil, Qnil);
}

static VALUE
snapshot_identity(VALUE self)
{
    const bigip_inventory_snapshot *snapshot = SNAPSHOT(self);
    return rb_ary_new_from_args(5, str(bigip_view_authority(bigip_inventory_snapshot_view(snapshot))),
        str(bigip_inventory_snapshot_member(snapshot)), str(bigip_inventory_snapshot_version(snapshot)),
        str(bigip_inventory_snapshot_build(snapshot)), ULL2NUM(bigip_inventory_snapshot_read_at_ms(snapshot)));
}

static VALUE
snapshot_observation(VALUE self, VALUE key)
{
    const bigip_view *view = bigip_inventory_snapshot_view(SNAPSHOT(self));
    const bigip_observation *row = bigip_view_get(view, key_of(key));
    return row == NULL ? Qnil : observation_value(row, view, self);
}

static VALUE
snapshot_link(VALUE self, VALUE key, VALUE field)
{
    const bigip_inventory_snapshot *snapshot = SNAPSHOT(self);
    const char *name = StringValueCStr(field);
    bigip_inventory_link state;
    const bigip_observation *row = NULL;
    bigip_error *error = NULL;
    if (bigip_inventory_snapshot_link(snapshot, key_of(key), name, &row, &state, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    static const char *const names[] = {"resolved", "not_configured", "not_found", "not_loaded"};
    return rb_assoc_new(ID2SYM(rb_intern(names[state])),
        row == NULL ? Qnil : observation_value(row, bigip_inventory_snapshot_view(snapshot), self));
}

static VALUE
snapshot_scan(VALUE self, VALUE kind, VALUE partition, VALUE fields, VALUE limit)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    bigip_inventory_query query = {
        .kind = arena_text(memory, kind, "inventory kind"),
        .partition = arena_optional_text(memory, partition, "inventory partition"),
        .project_fields = !NIL_P(fields),
    };
    if (query.project_fields) {
        Check_Type(fields, T_ARRAY);
        if (RARRAY_LEN(fields) != 0) query.fields = arena_path(memory, fields, &query.field_count);
    }
    wait_call call = {.op = OP_INVENTORY_SCAN, .a = SNAPSHOT(self), .b = &query,
                      .limit = limit_ms(limit), .cause = Qnil};
    VALUE result = wrap(cScan, &scan_type, wait_for(&call, Qnil), Qnil, Qnil);
    RB_GC_GUARD(holder);
    RB_GC_GUARD(self);
    return result;
}

static VALUE
snapshot_search(VALUE self, VALUE query, VALUE timeout)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    wait_call call = {.op = OP_INVENTORY_SEARCH, .a = SNAPSHOT(self),
                      .b = arena_text(memory, query, "inventory search query"),
                      .limit = limit_ms(timeout), .cause = Qnil};
    VALUE result = wrap(cScan, &scan_type, wait_for(&call, Qnil), Qnil, Qnil);
    RB_GC_GUARD(holder);
    RB_GC_GUARD(self);
    return result;
}

static VALUE
scan_coverage(VALUE self)
{
    return bigip_inventory_scan_has_coverage(SCAN(self)) ? Qtrue : Qfalse;
}

static VALUE
scan_revision(VALUE self, VALUE other)
{
    return bigip_inventory_scans_share_revision(SCAN(self), SCAN(other)) ? Qtrue : Qfalse;
}

static VALUE
scan_page(VALUE self, VALUE limit, VALUE after, VALUE timeout)
{
    const inventory_page_input input = {
        NUM2SIZET(limit),
        NIL_P(after) ? NULL : unwrap(after, &cursor_type, "BigIP::InventoryCursor")->pointer,
    };
    wait_call call = {.op = OP_INVENTORY_PAGE, .a = SCAN(self), .b = &input,
                      .limit = limit_ms(timeout), .cause = Qnil};
    const bigip_inventory_page *page = wait_for(&call, Qnil);
    VALUE owner = wrap(cPageStorage, &page_type, (void *)page, Qnil, Qnil);
    VALUE rows = rb_ary_new();
    for (size_t i = 0; i < bigip_inventory_page_count(page); ++i) {
        rb_ary_push(rows, observation_value(bigip_inventory_page_at(page, i), NULL, owner));
    }
    bigip_inventory_cursor *cursor = bigip_inventory_cursor_copy(bigip_inventory_page_next(page));
    VALUE result = rb_assoc_new(rb_obj_freeze(rows), cursor == NULL ? Qnil : wrap(cCursor, &cursor_type, cursor, Qnil, Qnil));
    RB_GC_GUARD(owner);
    RB_GC_GUARD(self);
    RB_GC_GUARD(after);
    return result;
}

static VALUE
set_refresh(VALUE self, VALUE selection, VALUE timeout)
{
    handle *set = unwrap(self, &set_type, "BigIP::InventorySet");
    Check_Type(selection, T_ARRAY);
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = (size_t)RARRAY_LEN(selection);
    bigip_inventory_scope *scopes = count == 0 ? NULL : arena_alloc(memory, count * sizeof *scopes);
    for (size_t i = 0; i < count; ++i) {
        VALUE scope = rb_ary_entry(selection, (long)i);
        Check_Type(scope, T_ARRAY);
        if (RARRAY_LEN(scope) != 2) rb_raise(rb_eArgError, "invalid inventory scope");
        scopes[i] = (bigip_inventory_scope){
            arena_text(memory, rb_ary_entry(scope, 0), "inventory kind"),
            arena_text(memory, rb_ary_entry(scope, 1), "inventory partition"),
        };
    }
    const inventory_refresh_input input = {scopes, count};
    wait_call call = {.op = OP_INVENTORY_SET_REFRESH, .a = set->pointer, .b = &input,
                      .group = set->group, .limit = limit_ms(timeout), .cause = Qnil};
    wait_for(&call, Qnil);
    RB_GC_GUARD(holder);
    RB_GC_GUARD(self);
    return Qnil;
}

static VALUE
set_snapshot(VALUE self, VALUE timeout)
{
    handle *set = unwrap(self, &set_type, "BigIP::InventorySet");
    wait_call call = {.op = OP_INVENTORY_SET_SNAPSHOT, .a = set->pointer,
                      .limit = limit_ms(timeout), .cause = Qnil};
    VALUE result = inventory_snapshot_value(wait_for(&call, Qnil));
    RB_GC_GUARD(self);
    return result;
}

static VALUE
set_projection(VALUE self, VALUE kind, VALUE partition)
{
    const bigip_inventory_set *set = unwrap(self, &set_type, "BigIP::InventorySet")->pointer;
    const bigip_inventory_scope scope = {StringValueCStr(kind), StringValueCStr(partition)};
    bigip_error *error = NULL;
    bigip_rest_inventory *capture = NULL;
    if (bigip_inventory_set_projection(set, &scope, &capture, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    VALUE owner = wrap(cProjectionStorage, &projection_type, capture, Qnil, Qnil);
    VALUE rows = rb_ary_new();
    for (size_t i = 0; i < bigip_rest_inventory_count(capture); ++i) {
        rb_ary_push(rows, observation_value(bigip_rest_inventory_at(capture, i), NULL, owner));
    }
    VALUE result = rb_ary_new_from_args(6, str(bigip_rest_inventory_authority(capture)),
        str(bigip_rest_inventory_member(capture)), str(bigip_rest_inventory_version(capture)),
        str(bigip_rest_inventory_build(capture)), ULL2NUM(bigip_rest_inventory_read_at_ms(capture)),
        rb_obj_freeze(rows));
    RB_GC_GUARD(owner);
    return result;
}

void
define_inventory_methods(void)
{
    VALUE bigip = rb_path2class("BigIP");
    cSet = rb_define_class_under(bigip, "InventorySet", rb_cObject);
    cProjectionStorage = rb_define_class_under(cSet, "ProjectionStorage", rb_cObject);
    rb_funcall(cSet, rb_intern("private_constant"), 1, ID2SYM(rb_intern("ProjectionStorage")));
    rb_undef_alloc_func(cSet);
    rb_undef_alloc_func(cProjectionStorage);
    rb_define_private_method(cSet, "native_refresh", set_refresh, 2);
    rb_define_private_method(cSet, "native_snapshot", set_snapshot, 1);
    rb_define_private_method(cSet, "native_projection", set_projection, 2);
    cSnapshot = rb_define_class_under(bigip, "InventorySnapshot", rb_cObject);
    cScan = rb_define_class_under(bigip, "InventoryScan", rb_cObject);
    cCursor = rb_define_class_under(bigip, "InventoryCursor", rb_cObject);
    cPageStorage = rb_define_class_under(cScan, "PageStorage", rb_cObject);
    rb_funcall(cScan, rb_intern("private_constant"), 1, ID2SYM(rb_intern("PageStorage")));
    rb_undef_alloc_func(cSnapshot);
    rb_undef_alloc_func(cScan);
    rb_undef_alloc_func(cCursor);
    rb_undef_alloc_func(cPageStorage);
    rb_define_private_method(cSnapshot, "native_identity", snapshot_identity, 0);
    rb_define_private_method(cSnapshot, "native_observation", snapshot_observation, 1);
    rb_define_private_method(cSnapshot, "native_link", snapshot_link, 2);
    rb_define_private_method(cSnapshot, "native_scan", snapshot_scan, 4);
    rb_define_private_method(cSnapshot, "native_search", snapshot_search, 2);
    rb_define_method(cScan, "coverage?", scan_coverage, 0);
    rb_define_method(cScan, "shares_revision?", scan_revision, 1);
    rb_define_private_method(cScan, "native_page", scan_page, 3);
}

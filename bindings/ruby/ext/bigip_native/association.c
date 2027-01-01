/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "adaptor.h"

typedef struct {
    VALUE resolver;
    const bigip_association_lookup *lookup;
    bigip_association_answer *answer;
    call_context *wait;
    bool ok;
} association_context;

static void
check_tuple(VALUE value, long length)
{
    Check_Type(value, T_ARRAY);
    if (RARRAY_LEN(value) != length) rb_raise(rb_eArgError, "malformed association value");
}

static bigip_association_lookup
lookup_in(arena *memory, VALUE value)
{
    check_tuple(value, 3);
    const VALUE kind = rb_ary_entry(value, 0);
    const char *scope = arena_text(memory, rb_ary_entry(value, 1), "the provider or authority");
    const VALUE subject = rb_ary_entry(value, 2);
    if (kind == ID2SYM(rb_intern("workload"))) {
        return (bigip_association_lookup) {
            .by = BIGIP_ASSOCIATION_BY_WORKLOAD,
            .workload = {scope, arena_text(memory, subject, "the workload name")},
        };
    }
    if (kind == ID2SYM(rb_intern("object"))) {
        return (bigip_association_lookup) {
            .by = BIGIP_ASSOCIATION_BY_OBJECT,
            .object = {scope, key_of(subject)},
        };
    }
    rb_raise(rb_eArgError, "unknown association lookup");
}

static VALUE
copy_key(const bigip_key *key)
{
    bigip_key *copy = bigip_key_copy(key);
    if (copy == NULL) rb_raise(rb_eRuntimeError, "missing native association key");
    return key_value(copy, true, Qnil);
}

static VALUE
lookup_out(const bigip_association_lookup *lookup)
{
    if (lookup->by == BIGIP_ASSOCIATION_BY_WORKLOAD) {
        return rb_ary_new_from_args(3, ID2SYM(rb_intern("workload")),
                                    str(lookup->workload.provider), str(lookup->workload.name));
    }
    return rb_ary_new_from_args(3, ID2SYM(rb_intern("object")),
                                str(lookup->object.authority), copy_key(lookup->object.key));
}

static bool
add_source(bigip_association_answer *answer, VALUE entry)
{
    check_tuple(entry, 4);
    VALUE matches = rb_ary_entry(entry, 3);
    Check_Type(matches, T_ARRAY);
    size_t count = (size_t) RARRAY_LEN(matches);
    if (count > SIZE_MAX / sizeof(bigip_workload_association)) {
        rb_raise(rb_eArgError, "too many associations");
    }
    arena *memory;
    VALUE holder = arena_new(&memory);
    bigip_association_evidence evidence = {
        arena_text(memory, rb_ary_entry(entry, 0), "the association source"),
        arena_optional_text(memory, rb_ary_entry(entry, 1), "the source revision"),
        arena_optional_text(memory, rb_ary_entry(entry, 2), "the partial reason"),
    };
    bigip_workload_association *rows = count == 0 ? NULL : arena_alloc(memory, count * sizeof(*rows));
    for (size_t i = 0; i < count; ++i) {
        VALUE row = rb_ary_entry(matches, (long) i);
        check_tuple(row, 5);
        rows[i] = (bigip_workload_association) {
            .workload = {
                arena_text(memory, rb_ary_entry(row, 0), "the workload provider"),
                arena_text(memory, rb_ary_entry(row, 1), "the workload name"),
            },
            .object = {
                arena_text(memory, rb_ary_entry(row, 2), "the object authority"),
                key_of(rb_ary_entry(row, 3)),
            },
            .ambiguity = arena_optional_text(memory, rb_ary_entry(row, 4), "the ambiguity reason"),
        };
    }
    bool accepted = bigip_association_answer_add(answer, &evidence, rows, count);
    RB_GC_GUARD(holder);
    RB_GC_GUARD(matches);
    return accepted;
}

static VALUE
resolver_body(VALUE data)
{
    association_context *context = (association_context *) data;
    if (!bigip_association_answer_active(context->answer)) return Qnil;
    VALUE reply = rb_funcall(context->resolver, rb_intern("call"), 1, lookup_out(context->lookup));
    Check_Type(reply, T_ARRAY);
    for (long i = 0; i < RARRAY_LEN(reply); ++i) {
        if (!bigip_association_answer_active(context->answer) ||
            !add_source(context->answer, rb_ary_entry(reply, i))) return Qnil;
    }
    context->ok = bigip_association_answer_active(context->answer);
    return Qnil;
}

static void *
resolver_call(void *data)
{
    association_context *context = data;
    int state = 0;
    rb_protect(resolver_body, (VALUE) context, &state);
    if (state != 0) {
        VALUE error = rb_errinfo();
        if (RB_TYPE_P(error, T_OBJECT) && RTEST(rb_obj_is_kind_of(error, rb_eStandardError))) {
            context->wait->cause = error;
            rb_set_errinfo(Qnil);
        } else {
            context->wait->jump = state;
        }
    }
    return NULL;
}

/* This ABI calls the resolver on the caller's Ruby thread, with its GVL released. */
static bool
observe(void *data, const bigip_association_lookup *lookup, bigip_association_answer *answer)
{
    if (!bigip_association_answer_active(answer)) return false;
    association_context *context = data;
    context->lookup = lookup;
    context->answer = answer;
    context->wait = current_call;
    current_call = NULL;
    rb_thread_call_with_gvl(resolver_call, context);
    current_call = context->wait;
    return context->ok;
}

static VALUE
report_value(VALUE data)
{
    const bigip_association_report *report = (const bigip_association_report *) data;
    bigip_association_lookup lookup;
    if (!bigip_association_report_lookup(report, &lookup)) {
        rb_raise(rb_eRuntimeError, "missing native association lookup");
    }
    VALUE sources = rb_ary_new();
    const size_t count = bigip_association_report_count(report);
    for (size_t source = 0; source < count; ++source) {
        bigip_association_evidence evidence;
        size_t rows;
        if (!bigip_association_report_source_at(report, source, &evidence, &rows)) {
            rb_raise(rb_eRuntimeError, "missing native association source");
        }
        VALUE matches = rb_ary_new();
        for (size_t index = 0; index < rows; ++index) {
            bigip_workload_association row;
            if (!bigip_association_report_association_at(report, source, index, &row)) {
                rb_raise(rb_eRuntimeError, "missing native association row");
            }
            rb_ary_push(matches, rb_ary_new_from_args(5, str(row.workload.provider), str(row.workload.name),
                        str(row.object.authority), copy_key(row.object.key), str(row.ambiguity)));
        }
        rb_ary_push(sources, rb_ary_new_from_args(4, str(evidence.source), str(evidence.revision),
                                                str(evidence.partial_reason), matches));
    }
    return rb_ary_new_from_args(2, lookup_out(&lookup), sources);
}

static VALUE
free_report(VALUE data)
{
    bigip_association_report_free((bigip_association_report *) data);
    return Qnil;
}

VALUE
adaptor_workload_associations(VALUE self, VALUE lookup, VALUE resolver, VALUE timeout)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    association_context context = {.resolver = resolver};
    association_input input = {
        .lookup = lookup_in(memory, lookup),
        .resolver = {&context, observe},
    };
    wait_call request = {
        .op = OP_WORKLOAD_ASSOCIATIONS,
        .a = ADAPTOR(self)->pointer,
        .b = &input,
        .limit = limit_ms(timeout),
    };
    bigip_association_report *report = wait_for(&request, self);
    RB_GC_GUARD(holder);
    RB_GC_GUARD(lookup);
    RB_GC_GUARD(resolver);
    return rb_ensure(report_value, (VALUE) report, free_report, (VALUE) report);
}

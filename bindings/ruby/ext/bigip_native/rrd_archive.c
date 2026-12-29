/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "adaptor.h"
#include <limits.h>

static const char *const datasets[] = {"cpu", "memory", "throughput", "connections", NULL};
static const char *const consistency[] = {"unverified", "immutable_snapshot", "coordinated_read", NULL};

static VALUE
name(const char *text)
{
    return ID2SYM(rb_intern(text));
}

static VALUE
field(VALUE hash, const char *key)
{
    Check_Type(hash, T_HASH);
    return rb_hash_fetch(hash, name(key));
}

static unsigned
option(VALUE value, const char *const *names, const char *what)
{
    for (unsigned i = 0; names[i]; ++i) {
        if (value == name(names[i])) return i;
    }
    rb_raise(rb_eArgError, "unknown RRD %s", what);
}

static bigip_bytes
text_in(arena *memory, VALUE value, const char *what)
{
    const char *text = arena_text(memory, value, what);
    return (bigip_bytes){(const uint8_t *) text, strlen(text)};
}

static bigip_rrd_origin
origin_in(arena *memory, VALUE fields)
{
    return (bigip_rrd_origin){
        .authority = text_in(memory, field(fields, "authority"), "authority"),
        .device = {
            text_in(memory, field(fields, "member"), "member"),
            text_in(memory, field(fields, "version"), "version"),
            text_in(memory, field(fields, "build"), "build"),
        },
        .boot_id = text_in(memory, field(fields, "boot_id"), "boot ID"),
    };
}

static VALUE
origin_out(const bigip_rrd_origin *origin)
{
    VALUE result = rb_hash_new();
    rb_hash_aset(result, name("authority"), bytes_text(origin->authority));
    rb_hash_aset(result, name("member"), bytes_text(origin->device.member));
    rb_hash_aset(result, name("version"), bytes_text(origin->device.version));
    rb_hash_aset(result, name("build"), bytes_text(origin->device.build));
    rb_hash_aset(result, name("boot_id"), bytes_text(origin->boot_id));
    return result;
}

typedef struct {
    rrd_archive_input input;
    VALUE provider, snapshot;
    const bigip_rrd_origin *expected;
    bigip_rrd_origin_answer *answer;
    bigip_rrd_transfer *transfer;
    bigip_rrd_dataset dataset;
    size_t max_bytes;
    call_context *wait;
    bool ok;
} archive_context;

/* Runs only on the Ruby thread of the enclosing wait, after reacquiring the GVL. */
static VALUE
origin_body(VALUE data)
{
    archive_context *context = (archive_context *) data;
    arena *memory;
    VALUE holder = arena_new(&memory);
    VALUE reply = rb_funcall(context->provider, rb_intern("origin"), 0);
    bigip_rrd_origin origin = origin_in(memory, reply);
    context->ok = bigip_rrd_origin_set(context->answer, &origin);
    RB_GC_GUARD(holder);
    return Qnil;
}

static bool
receipt_answer(archive_context *context)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    VALUE fields = rb_funcall(context->snapshot, rb_intern("receipt"), 0);
    const uint64_t length = cache_number(field(fields, "length"), "the RRD length");
    if (length > LONG_MAX) return false;
    bigip_rrd_receipt receipt = {
        .origin = origin_in(memory, field(fields, "origin")),
        .dataset = option(field(fields, "dataset"), datasets, "dataset"),
        .consistency = option(field(fields, "consistency"), consistency, "consistency"),
        .length = (size_t) length,
        .sha256 = text_in(memory, field(fields, "sha256"), "SHA-256"),
    };
    bool ok = bigip_rrd_transfer_finish(context->transfer, &receipt);
    RB_GC_GUARD(holder);
    return ok;
}

static VALUE
copy_body(VALUE data)
{
    archive_context *context = (archive_context *) data;
    const ID read = rb_intern("read");
    size_t remaining = context->max_bytes;
    while (bigip_rrd_transfer_active(context->transfer)) {
        const size_t limit = remaining >= 65536 ? 65536 : remaining + 1;
        VALUE bytes = rb_funcall(context->snapshot, read, 1, SIZET2NUM(limit));
        if (NIL_P(bytes)) {
            context->ok = bigip_rrd_transfer_active(context->transfer) && receipt_answer(context);
            break;
        }
        Check_Type(bytes, T_STRING);
        const size_t size = (size_t) RSTRING_LEN(bytes);
        if (size == 0 || size > limit || rb_enc_get_index(bytes) != rb_ascii8bit_encindex()
            || !bigip_rrd_transfer_write(context->transfer,
                (bigip_bytes){(const uint8_t *) RSTRING_PTR(bytes), size})) break;
        remaining -= size;
        RB_GC_GUARD(bytes);
    }
    return Qnil;
}

static VALUE
close_snapshot(VALUE data)
{
    archive_context *context = (archive_context *) data;
    VALUE snapshot = context->snapshot;
    context->snapshot = Qnil;
    rb_funcall(snapshot, rb_intern("close"), 0);
    RB_GC_GUARD(snapshot);
    return Qnil;
}

static VALUE
copy_open(VALUE data)
{
    archive_context *context = (archive_context *) data;
    context->snapshot = rb_funcall(context->provider, rb_intern("open"), 3, origin_out(context->expected),
                                   name(datasets[context->dataset]), SIZET2NUM(context->max_bytes));
    return rb_ensure(copy_body, data, close_snapshot, data);
}

static void *
provider_call(void *data)
{
    archive_context *context = data;
    int state = 0;
    rb_protect(context->answer ? origin_body : copy_open, (VALUE) context, &state);
    if (state != 0) {
        context->ok = false;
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

static bool
with_gvl(archive_context *context)
{
    context->ok = false;
    context->wait = current_call;
    current_call = NULL;
    rb_thread_call_with_gvl(provider_call, context);
    current_call = context->wait;
    return context->ok;
}

static bool
read_origin(void *data, bigip_rrd_origin_answer *answer)
{
    archive_context *context = data;
    context->answer = answer;
    return bigip_rrd_origin_active(answer) && with_gvl(context);
}

static bool
copy_image(void *data, const bigip_rrd_origin *expected, bigip_rrd_dataset dataset,
           size_t max_bytes, bigip_rrd_transfer *transfer)
{
    archive_context *context = data;
    context->answer = NULL;
    context->expected = expected;
    context->dataset = dataset;
    context->max_bytes = max_bytes;
    context->transfer = transfer;
    return bigip_rrd_transfer_active(transfer) && with_gvl(context);
}

static VALUE
archive_value(VALUE data)
{
    const bigip_rrd_archive *archive = (const bigip_rrd_archive *) data;
    bigip_rrd_receipt receipt;
    if (!bigip_rrd_archive_receipt(archive, &receipt)) rb_raise(rb_eRuntimeError, "missing native RRD receipt");
    VALUE fields = rb_hash_new();
    rb_hash_aset(fields, name("origin"), origin_out(&receipt.origin));
    rb_hash_aset(fields, name("dataset"), name(datasets[receipt.dataset]));
    rb_hash_aset(fields, name("consistency"), name(consistency[receipt.consistency]));
    rb_hash_aset(fields, name("length"), SIZET2NUM(receipt.length));
    rb_hash_aset(fields, name("sha256"), bytes_text(receipt.sha256));
    const bigip_bytes bytes = bigip_rrd_archive_bytes(archive);
    return rb_ary_new_from_args(2, rb_str_new((const char *) bytes.data, (long) bytes.length), fields);
}

static VALUE
free_archive(VALUE data)
{
    bigip_rrd_archive_free((const bigip_rrd_archive *) data);
    return Qnil;
}

VALUE
device_rrd_archive(VALUE self, VALUE expected, VALUE dataset, VALUE max_bytes, VALUE provider, VALUE timeout)
{
    handle *device = DEVICE(self);
    const uint64_t limit = cache_number(max_bytes, "the RRD byte limit");
    if (limit == 0 || limit > LONG_MAX) rb_raise(rb_eArgError, "the RRD byte limit must be positive and fit a string");
    arena *memory;
    VALUE holder = arena_new(&memory);
    archive_context context = {
        .input = {
            .expected = origin_in(memory, expected),
            .dataset = option(dataset, datasets, "dataset"),
            .max_bytes = (size_t) limit,
        },
        .provider = provider,
        .snapshot = Qnil,
    };
    context.input.provider = (bigip_rrd_provider){&context, read_origin, copy_image};
    wait_call request = {.op = OP_RRD_ARCHIVE, .a = device->pointer, .b = &context.input, .limit = limit_ms(timeout)};
    bigip_rrd_archive *archive = wait_for(&request, device->adaptor);
    RB_GC_GUARD(holder);
    RB_GC_GUARD(provider);
    RB_GC_GUARD(self);
    return rb_ensure(archive_value, (VALUE) archive, free_archive, (VALUE) archive);
}

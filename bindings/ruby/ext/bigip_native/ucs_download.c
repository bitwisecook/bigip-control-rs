/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "adaptor.h"

typedef struct {
    VALUE staging;
    VALUE adaptor;
    wait_call wait;
    ucs_download_input input;
} ucs_download;

typedef struct {
    VALUE staging;
    const bigip_bytes *part;
    int jump;
} ucs_staging_action;

static VALUE
stage_part(VALUE data)
{
    const ucs_staging_action *action = (const ucs_staging_action *) data;
    const bigip_bytes *part = action->part;
    if (part == NULL) {
        return rb_funcall(action->staging, rb_intern("flush"), 0);
    }
    /* The ABI delivers a bounded part. Ruby gets its own binary copy. */
    VALUE bytes = rb_str_new((const char *) part->data, (long) part->length);
    VALUE count = rb_funcall(action->staging, rb_intern("write"), 1, bytes);
    if (cache_number(count, "the UCS staging write count") != part->length) {
        rb_raise(rb_eIOError, "the UCS staging writer did not write the entire part");
    }
    return Qnil;
}

static void *
stage_with_gvl(void *data)
{
    ucs_staging_action *action = data;
    rb_protect(stage_part, (VALUE) action, &action->jump);
    return NULL;
}

static bool
stage_archive(ucs_download *download, const bigip_bytes *part)
{
    call_context *wait = current_call;
    ucs_staging_action action = {.staging = download->staging, .part = part};
    /* The ABI invokes its writer on the same thread that entered the wait.
     * Nested Ruby work gets its own call context. A Ruby jump may resume only
     * after the native transfer has returned and wait_for has freed its output. */
    current_call = NULL;
    rb_thread_call_with_gvl(stage_with_gvl, &action);
    current_call = wait;
    if (action.jump != 0) {
        wait->jump = action.jump;
        return false;
    }
    return true;
}

static bool
write_part(void *context, bigip_bytes part)
{
    return stage_archive(context, &part);
}

static bool
flush_archive(void *context)
{
    return stage_archive(context, NULL);
}

static VALUE
receipt_value(VALUE data)
{
    bigip_ucs_receipt_info receipt;
    if (!bigip_ucs_receipt_get_info((const bigip_ucs_receipt *) data, &receipt)) {
        rb_raise(rb_eRuntimeError, "missing native UCS receipt");
    }
    return rb_ary_new_from_args(5, bytes_text(receipt.device.member),
        bytes_text(receipt.device.version), bytes_text(receipt.device.build),
        ULL2NUM(receipt.size), bytes_text(receipt.sha256));
}

static VALUE
release_receipt(VALUE data)
{
    bigip_ucs_receipt_free((bigip_ucs_receipt *) data);
    return Qnil;
}

static VALUE
download_and_copy(VALUE data)
{
    ucs_download *download = (ucs_download *) data;
    bigip_ucs_receipt *receipt = wait_for(&download->wait, download->adaptor);
    return rb_ensure(receipt_value, (VALUE) receipt, release_receipt, (VALUE) receipt);
}

static VALUE
release_writer(VALUE data)
{
    ucs_download *download = (ucs_download *) data;
    rb_gc_unregister_address(&download->staging);
    return Qnil;
}

static bigip_bytes
identity_text(arena *memory, VALUE value, const char *description)
{
    const char *text = arena_text(memory, value, description);
    return (bigip_bytes){(const uint8_t *) text, strlen(text)};
}

VALUE
device_download_encrypted_ucs(VALUE self, VALUE fields, VALUE staging, VALUE max_bytes, VALUE timeout)
{
    Check_Type(fields, T_ARRAY);
    if (RARRAY_LEN(fields) != 6) rb_raise(rb_eArgError, "expected six UCS request fields");
    handle *device = DEVICE(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    ucs_download download = {
        .staging = staging,
        .adaptor = device->adaptor,
        .input = {
            .request = {
                .device = {
                    .member = identity_text(memory, rb_ary_entry(fields, 0), "the physical member"),
                    .version = identity_text(memory, rb_ary_entry(fields, 1), "the TMOS version"),
                    .build = identity_text(memory, rb_ary_entry(fields, 2), "the TMOS build"),
                },
                .name = arena_text(memory, rb_ary_entry(fields, 3), "the UCS name"),
                .size = cache_number(rb_ary_entry(fields, 4), "the reviewed UCS byte count"),
                .sha256 = arena_text(memory, rb_ary_entry(fields, 5), "the reviewed UCS digest"),
            },
            .max_bytes = cache_number(max_bytes, "the UCS byte limit"),
        },
        .wait = {.op = OP_DOWNLOAD_ENCRYPTED_UCS, .a = device->pointer, .limit = limit_ms(timeout)},
    };
    download.input.writer = (bigip_ucs_writer){&download, write_part, flush_archive};
    download.wait.b = &download.input;
    rb_gc_register_address(&download.staging);
    VALUE result = rb_ensure(download_and_copy, (VALUE) &download, release_writer, (VALUE) &download);
    RB_GC_GUARD(holder);
    RB_GC_GUARD(self);
    return result;
}

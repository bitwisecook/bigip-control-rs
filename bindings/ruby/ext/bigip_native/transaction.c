/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Transaction and Prepared.
 */

#include "adaptor.h"

/* ---------------------------------------------------------------- Transaction */

VALUE
transaction_value(bigip_transaction *transaction, VALUE adaptor)
{
    VALUE object = wrap(cTransaction, &transaction_type, transaction, adaptor, Qnil);
    rb_ivar_set(object, rb_intern("@request_id"), str(bigip_transaction_request_id(transaction)));
    return rb_obj_freeze(object);
}

/* Takes the error by address: the call that writes it is another argument, and C gives no order. */
static void
edited(bigip_result result, bigip_error *const *error, VALUE adaptor)
{
    if (result != BIGIP_SUCCEEDED) {
        raise_error(*error, adaptor, Qnil);
    }
}

static VALUE
transaction_set(VALUE self, VALUE key, VALUE path, VALUE value)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = 0;
    const char *const *names = arena_path(memory, path, &count);
    bigip_data data;
    arena_data(memory, value, &data);
    bigip_error *error = NULL;
    edited(bigip_transaction_set(tx->pointer, key_of(key), names, count, &data, &error), &error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

static VALUE
transaction_clear(VALUE self, VALUE key, VALUE path)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = 0;
    const char *const *names = arena_path(memory, path, &count);
    bigip_error *error = NULL;
    edited(bigip_transaction_clear(tx->pointer, key_of(key), names, count, &error), &error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

static VALUE
transaction_pending(VALUE self, VALUE key, VALUE path, VALUE source)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = 0;
    const char *const *names = arena_path(memory, path, &count);
    const char *text = arena_text(memory, source, "the source");
    bigip_error *error = NULL;
    edited(bigip_transaction_pending(tx->pointer, key_of(key), names, count, text, &error), &error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

static bigip_field_value *
field_values(arena *memory, VALUE fields, size_t *count)
{
    Check_Type(fields, T_HASH);
    VALUE pairs = rb_funcall(fields, rb_intern("to_a"), 0);
    long length = RARRAY_LEN(pairs);
    bigip_field_value *values = arena_alloc(memory, sizeof(bigip_field_value) * (size_t) length);
    for (long i = 0; i < length; ++i) {
        VALUE pair = rb_ary_entry(pairs, i);
        VALUE value = rb_ary_entry(pair, 1);
        values[i].name = arena_text(memory, rb_ary_entry(pair, 0), "the name of a field");
        if (rb_obj_is_kind_of(value, cPending)) {
            values[i].pending = arena_text(memory, rb_funcall(value, rb_intern("source"), 0), "the source");
        } else {
            arena_data(memory, value, &values[i].value);
        }
    }
    RB_GC_GUARD(pairs);
    *count = (size_t) length;
    return values;
}

static VALUE
transaction_add(VALUE self, VALUE key, VALUE fields)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = 0;
    bigip_field_value *values = field_values(memory, fields, &count);
    bigip_error *error = NULL;
    edited(bigip_transaction_add(tx->pointer, key_of(key), values, count, &error), &error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

static VALUE
transaction_delete(VALUE self, VALUE key)
{
    handle *tx = TRANSACTION(self);
    bigip_error *error = NULL;
    edited(bigip_transaction_delete(tx->pointer, key_of(key), &error), &error, tx->adaptor);
    return self;
}

static VALUE
transaction_activation(VALUE self, VALUE key, VALUE mode)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *text = arena_text(memory, mode, "the mode");
    bigip_error *error = NULL;
    edited(bigip_transaction_activation(tx->pointer, key_of(key), text, &error), &error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

static VALUE
transaction_follow_copies(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_error *error = NULL;
    edited(bigip_transaction_follow_copies(tx->pointer, &error), &error, tx->adaptor);
    return self;
}

static VALUE
transaction_converge(VALUE self, VALUE key, VALUE desired, VALUE managed)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = 0, managed_count = 0;
    bigip_field_value *values = field_values(memory, desired, &count);
    const char **names = NULL;
    if (!NIL_P(managed)) {
        managed = rb_Array(managed);
        managed_count = (size_t) RARRAY_LEN(managed);
        names = arena_alloc(memory, sizeof(char *) * managed_count);
        for (size_t i = 0; i < managed_count; ++i) {
            names[i] = arena_text(memory, rb_ary_entry(managed, (long) i), "a managed field");
        }
    }
    bigip_error *error = NULL;
    edited(bigip_transaction_converge(tx->pointer, key_of(key), values, count, names, managed_count, &error), &error,
           tx->adaptor);
    RB_GC_GUARD(managed);
    RB_GC_GUARD(holder);
    return self;
}

bigip_secret_token
arena_secret_token(arena *memory, VALUE token)
{
    if (!rb_obj_is_kind_of(token, cSecretToken)) {
        rb_raise(rb_eTypeError, "expected a BigIP::SecretToken, not %s", rb_obj_classname(token));
    }
    return (bigip_secret_token) {
        arena_text(memory, rb_funcall(token, rb_intern("secret"), 0), "the secret"),
        arena_optional_text(memory, rb_funcall(token, rb_intern("source"), 0), "the source"),
        arena_optional_text(memory, rb_funcall(token, rb_intern("version"), 0), "the version"),
    };
}

static VALUE
transaction_secret(VALUE self, VALUE key, VALUE path, VALUE token)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    size_t count = 0;
    const char *const *names = arena_path(memory, path, &count);
    bigip_secret_token place = arena_secret_token(memory, token);
    bigip_error *error = NULL;
    edited(bigip_transaction_secret(tx->pointer, key_of(key), names, count, &place, &error), &error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

static VALUE
transaction_stored(VALUE self)
{
    handle *tx = TRANSACTION(self);
    char *stored = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_stored(tx->pointer, &stored, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    VALUE text = rb_utf8_str_new_cstr(stored);
    bigip_text_free(stored);
    return text;
}

static VALUE
transaction_load(VALUE self, VALUE timeout)
{
    handle *tx = TRANSACTION(self);
    wait_call call = {.op = OP_TX_LOAD, .subject = tx->pointer, .limit = limit_ms(timeout)};
    wait_for(&call, tx->adaptor);
    return self;
}

static VALUE
transaction_compare(VALUE self, VALUE timeout)
{
    handle *tx = TRANSACTION(self);
    wait_call call = {.op = OP_TX_COMPARE, .subject = tx->pointer, .limit = limit_ms(timeout)};
    wait_for(&call, tx->adaptor);
    return self;
}

static VALUE
transaction_preview(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_preview *preview = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_preview(tx->pointer, &preview, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    struct preview_conversion data = {preview, tx->adaptor};
    VALUE value = rb_ensure(convert_preview, (VALUE) &data, free_preview, (VALUE) &data);
    return value;
}

static VALUE
transaction_check(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_errors *errors = NULL;
    bigip_error *error = NULL;
    if (bigip_transaction_check(tx->pointer, &errors, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    VALUE list = rb_ary_new();
    for (size_t i = 0; i < bigip_errors_count(errors); ++i) {
        rb_ary_push(list, error_value(bigip_errors_at(errors, i), tx->adaptor));
    }
    bigip_errors_free(errors);
    return rb_obj_freeze(list);
}

static VALUE
transaction_qualify(VALUE self, VALUE timeout)
{
    handle *tx = TRANSACTION(self);
    wait_call call = {.op = OP_QUALIFY, .subject = tx->pointer, .limit = limit_ms(timeout)};
    bigip_preview *preview = wait_for(&call, tx->adaptor);
    struct preview_conversion data = {preview, tx->adaptor};
    return rb_ensure(convert_preview, (VALUE) &data, free_preview, (VALUE) &data);
}

static VALUE
transaction_submit(VALUE self, VALUE timeout)
{
    handle *tx = TRANSACTION(self);
    wait_call call = {.op = OP_SUBMIT, .subject = tx->pointer, .limit = limit_ms(timeout)};
    return run_value(wait_for(&call, tx->adaptor), tx->adaptor);
}

static VALUE
transaction_commit(VALUE self, VALUE timeout)
{
    handle *tx = TRANSACTION(self);
    wait_call call = {.op = OP_COMMIT, .subject = tx->pointer, .limit = limit_ms(timeout)};
    return outcome_value(wait_for(&call, tx->adaptor), tx->adaptor);
}

static VALUE
transaction_prepare(VALUE self, VALUE timeout)
{
    handle *tx = TRANSACTION(self);
    wait_call call = {.op = OP_PREPARE, .subject = tx->pointer, .limit = limit_ms(timeout)};
    bigip_prepared *prepared = wait_for(&call, tx->adaptor);
    RB_GC_GUARD(self);
    return rb_obj_freeze(wrap(cPrepared, &prepared_type, prepared, tx->adaptor, Qnil));
}

/* transaction.native_set_owner(owner) */
static VALUE
transaction_set_owner(VALUE self, VALUE owner)
{
    handle *tx = TRANSACTION(self);
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *text = arena_text(memory, owner, "the owner");
    bigip_error *error = NULL;
    edited(bigip_transaction_set_owner(tx->pointer, text, &error), &error, tx->adaptor);
    RB_GC_GUARD(holder);
    return self;
}

/* transaction.native_set_hold_limit(seconds): seconds is an Integer that is not negative. */
static VALUE
transaction_set_hold_limit(VALUE self, VALUE seconds)
{
    handle *tx = TRANSACTION(self);
    const uint64_t limit = NUM2ULL(seconds);
    bigip_error *error = NULL;
    edited(bigip_transaction_set_hold_limit(tx->pointer, limit, &error), &error, tx->adaptor);
    return self;
}

static VALUE
transaction_accept_irreversible(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_error *error = NULL;
    if (bigip_transaction_accept_irreversible(tx->pointer, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    return self;
}

static VALUE
transaction_accept_ordered(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_error *error = NULL;
    if (bigip_transaction_accept_ordered(tx->pointer, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    return self;
}

static VALUE
transaction_forbid_irreversible(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_error *error = NULL;
    if (bigip_transaction_forbid_irreversible(tx->pointer, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, tx->adaptor, Qnil);
    }
    return self;
}

static VALUE
transaction_run(VALUE self)
{
    handle *tx = TRANSACTION(self);
    bigip_run *run = NULL;
    if (!bigip_transaction_run(tx->pointer, &run) || run == NULL) {
        return Qnil;
    }
    return run_value(run, tx->adaptor);
}

/* ---------------------------------------------------------------- Prepared */

static VALUE
prepared_run(VALUE self)
{
    handle *prepared = PREPARED(self);
    bigip_run *run = NULL;
    if (!bigip_prepared_run(prepared->pointer, &run) || run == NULL) {
        rb_raise(rb_eRuntimeError, "the prepared transaction has no run");
    }
    return run_value(run, prepared->adaptor);
}

static VALUE
prepared_preview(VALUE self)
{
    handle *prepared = PREPARED(self);
    bigip_preview *preview = NULL;
    if (!bigip_prepared_preview(prepared->pointer, &preview) || preview == NULL) {
        rb_raise(rb_eRuntimeError, "the prepared transaction has no preview");
    }
    struct preview_conversion data = {preview, prepared->adaptor};
    return rb_ensure(convert_preview, (VALUE) &data, free_preview, (VALUE) &data);
}

/* The library takes the prepared transaction before the wait, so an interrupt ends only the
 * wait: the run continues, and Run#outcome gives its outcome. */
static VALUE
prepared_commit(VALUE self, VALUE timeout)
{
    handle *prepared = PREPARED(self);
    wait_call call = {.op = OP_PREPARED_COMMIT, .subject = prepared->pointer, .limit = limit_ms(timeout)};
    bigip_outcome *outcome = wait_for(&call, prepared->adaptor);
    RB_GC_GUARD(self);
    return outcome_value(outcome, prepared->adaptor);
}

static VALUE
prepared_stop(VALUE self)
{
    handle *prepared = PREPARED(self);
    wait_call call = {.op = OP_PREPARED_STOP, .subject = prepared->pointer};
    bigip_run_status *status = wait_for(&call, prepared->adaptor);
    RB_GC_GUARD(self);
    VALUE value = status_value(status, prepared->adaptor);
    bigip_run_status_free(status);
    return value;
}

void
define_transaction_methods(void)
{
    rb_define_private_method(cTransaction, "native_set", transaction_set, 3);
    rb_define_private_method(cTransaction, "native_clear", transaction_clear, 2);
    rb_define_private_method(cTransaction, "native_pending", transaction_pending, 3);
    rb_define_private_method(cTransaction, "native_add", transaction_add, 2);
    rb_define_private_method(cTransaction, "native_delete", transaction_delete, 1);
    rb_define_private_method(cTransaction, "native_activation", transaction_activation, 2);
    rb_define_method(cTransaction, "follow_copies", transaction_follow_copies, 0);
    rb_define_private_method(cTransaction, "native_converge", transaction_converge, 3);
    rb_define_private_method(cTransaction, "native_secret", transaction_secret, 3);
    rb_define_private_method(cTransaction, "native_stored", transaction_stored, 0);
    rb_define_private_method(cTransaction, "native_load", transaction_load, 1);
    rb_define_private_method(cTransaction, "native_compare", transaction_compare, 1);
    rb_define_private_method(cTransaction, "native_preview", transaction_preview, 0);
    rb_define_private_method(cTransaction, "native_check", transaction_check, 0);
    rb_define_private_method(cTransaction, "native_qualify", transaction_qualify, 1);
    rb_define_private_method(cTransaction, "native_submit", transaction_submit, 1);
    rb_define_private_method(cTransaction, "native_commit", transaction_commit, 1);
    rb_define_private_method(cTransaction, "native_prepare", transaction_prepare, 1);
    rb_define_private_method(cTransaction, "native_set_hold_limit", transaction_set_hold_limit, 1);
    rb_define_private_method(cTransaction, "native_set_owner", transaction_set_owner, 1);
    rb_define_private_method(cTransaction, "native_accept_irreversible", transaction_accept_irreversible, 0);
    rb_define_private_method(cTransaction, "native_accept_ordered", transaction_accept_ordered, 0);
    rb_define_private_method(cTransaction, "native_forbid_irreversible", transaction_forbid_irreversible, 0);
    rb_define_private_method(cTransaction, "native_run", transaction_run, 0);

    rb_define_private_method(cPrepared, "native_run", prepared_run, 0);
    rb_define_private_method(cPrepared, "native_preview", prepared_preview, 0);
    rb_define_private_method(cPrepared, "native_commit", prepared_commit, 1);
    rb_define_private_method(cPrepared, "native_stop", prepared_stop, 0);
}

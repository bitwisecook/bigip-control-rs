/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Connections, drivers, Adaptor, and the init of the native adaptor.
 */

#include "adaptor.h"

VALUE mAdaptorNative, cAdaptor, cDevice, cKey, cView, cObservation, cField, cTransaction,
    cPreview, cChange, cPrepared, cRun, cRunStatus, cOutcome, cFixtureDevice, cRestRequest,
    cPending, cSecretToken, cExchange, cViewHandle, cClaim;
ID id_new, id_call, id_drive_answer, id_resolve, id_credentials, id_error, id_raise_error, id_exchange;

/* ---------------------------------------------------------------- Connections and drivers */

/* lib/bigip/transport/connection.rb gives a connection as [kind, a, b, c, account]:
 *
 *   :https [authority, account, verify_tls]      :ssh [authority, account, known_hosts]
 *   :shell_over_rest [connection]                :asm_shell [connection]
 *   :file [path]                                 :bytes [name, content]
 *   :fixture [FixtureDevice]                     :exchange [callable, verifies_tls]
 *
 * The account, if not nil, is the account of bigip_connection_with_account(). A driver is
 * [kind, connection, tmui, asm, shell]: :rest, :tmsh, :archive or :tmui, with a tmui driver and
 * two connections, or nil. */

static bool
is(VALUE value, const char *name)
{
    return value == ID2SYM(rb_intern(name));
}

/* Checks a connection and copies each text, before any allocation of the library. */
static void
check_connection(arena *memory, VALUE spec)
{
    Check_Type(spec, T_ARRAY);
    VALUE kind = rb_ary_entry(spec, 0);
    VALUE a = rb_ary_entry(spec, 1), b = rb_ary_entry(spec, 2), c = rb_ary_entry(spec, 3);
    if (is(kind, "https")) {
        arena_text(memory, a, "the authority");
        arena_text(memory, b, "the account");
    } else if (is(kind, "ssh")) {
        arena_text(memory, a, "the authority");
        arena_text(memory, b, "the account");
        arena_text(memory, c, "the known-hosts file");
    } else if (is(kind, "shell_over_rest") || is(kind, "asm_shell")) {
        check_connection(memory, a);
    } else if (is(kind, "file")) {
        arena_text(memory, a, "the path");
    } else if (is(kind, "bytes")) {
        arena_text(memory, a, "the name");
        Check_Type(b, T_STRING);
    } else if (is(kind, "fixture")) {
        FIXTURE(a);
    } else if (is(kind, "exchange")) {
        if (!rb_respond_to(a, id_call)) {
            rb_raise(rb_eTypeError, "an exchange has the method call");
        }
    } else {
        rb_raise(rb_eArgError, "the kind of a connection is not known");
    }
    VALUE account = rb_ary_entry(spec, 4);
    if (!NIL_P(account)) {
        arena_text(memory, account, "the account");
    }
}

static void
check_driver(arena *memory, VALUE spec)
{
    Check_Type(spec, T_ARRAY);
    VALUE kind = rb_ary_entry(spec, 0);
    if (!is(kind, "rest") && !is(kind, "tmsh") && !is(kind, "archive") && !is(kind, "tmui") && !is(kind, "tmctl")) {
        rb_raise(rb_eArgError, "the kind of a driver is not known");
    }
    check_connection(memory, rb_ary_entry(spec, 1));
    VALUE tmui = rb_ary_entry(spec, 2);
    if (!NIL_P(tmui)) {
        check_driver(memory, tmui);
    }
    for (long i = 3; i <= 4; ++i) {
        VALUE carrier = rb_ary_entry(spec, i);
        if (!NIL_P(carrier)) {
            check_connection(memory, carrier);
        }
    }
    if (is(kind, "archive")) {
        VALUE options = rb_ary_entry(spec, 5);
        Check_Type(options, T_ARRAY);
        arena_optional_text(memory, rb_ary_entry(options, 0), "the format");
        VALUE token = rb_ary_entry(options, 1);
        if (!NIL_P(token)) {
            Check_Type(token, T_ARRAY);
            arena_text(memory, rb_ary_entry(token, 0), "the secret");
            arena_optional_text(memory, rb_ary_entry(token, 1), "the source");
            arena_optional_text(memory, rb_ary_entry(token, 2), "the version");
        }
    }
}

/* The exchange of a check: the library never calls it, because the check frees it at once. */
static bool
no_answer(void *context, const bigip_rest_message *request, bigip_rest_answer *answer)
{
    (void) context;
    (void) request;
    (void) answer;
    return false;
}

/* A connection that check_connection() accepted. With no owner, this is a check, and an exchange
 * calls no Ruby code. NULL with the error, or with a message. The caller frees the connection. */
static bigip_connection *
make_connection(arena *memory, VALUE spec, group *owner, bigip_error **error, VALUE *message)
{
    VALUE kind = rb_ary_entry(spec, 0);
    VALUE a = rb_ary_entry(spec, 1), b = rb_ary_entry(spec, 2), c = rb_ary_entry(spec, 3);
    bigip_connection *made = NULL;
    if (is(kind, "https")) {
        bigip_connection_https(arena_text(memory, a, "the authority"), arena_text(memory, b, "the account"),
                               RTEST(c), &made, error);
    } else if (is(kind, "ssh")) {
        bigip_connection_ssh(arena_text(memory, a, "the authority"), arena_text(memory, b, "the account"),
                             arena_text(memory, c, "the known-hosts file"), &made, error);
    } else if (is(kind, "shell_over_rest") || is(kind, "asm_shell")) {
        bigip_connection *inner = make_connection(memory, a, owner, error, message);
        if (inner == NULL) {
            return NULL;
        }
        if (is(kind, "shell_over_rest")) {
            bigip_connection_shell_over_rest(inner, &made, error);
        } else {
            bigip_connection_asm_shell(inner, &made, error);
        }
        bigip_connection_free(inner);
    } else if (is(kind, "file")) {
        bigip_connection_file(arena_text(memory, a, "the path"), &made, error);
    } else if (is(kind, "bytes")) {
        bigip_bytes content = {(const uint8_t *) RSTRING_PTR(b), (size_t) RSTRING_LEN(b)};
        bigip_connection_bytes(arena_text(memory, a, "the name"), content, &made, error);
        RB_GC_GUARD(b);
    } else if (is(kind, "fixture")) {
        bigip_connection_fixture(FIXTURE(a)->pointer, &made, error);
    } else {
        char *text = NULL;
        const bigip_exchange *exchange;
        if (owner == NULL) {
            exchange = bigip_exchange_new(no_answer, NULL, NULL, &text);
        } else {
            callback *entry = callback_new(a, owner);
            exchange = bigip_exchange_new(send_request, entry, callback_release, &text);
            if (exchange == NULL) {
                callback_release(entry);
            }
        }
        if (exchange == NULL) {
            *message = rb_str_new_cstr(text ? text : "the exchange was not made");
            bigip_parse_error_free(text);
            return NULL;
        }
        bigip_exchange_set_verifies_tls(exchange, RTEST(b));
        bigip_connection_exchange(exchange, &made, error);
        bigip_exchange_free(exchange);
    }
    VALUE account = rb_ary_entry(spec, 4);
    if (made != NULL && !NIL_P(account)) {
        bigip_connection *copy = NULL;
        bigip_connection_with_account(made, arena_text(memory, account, "the account"), &copy, error);
        bigip_connection_free(made);
        made = copy;
    }
    if (made == NULL && *error == NULL && NIL_P(*message)) {
        *message = rb_str_new_cstr("the connection was not made");
    }
    return made;
}

/* Gives a driver a connection of an option, with bigip_driver_set_asm() or _set_shell(). */
static bool
set_carrier(bigip_driver *driver, arena *memory, VALUE spec, group *owner, bigip_error **error, VALUE *message,
            bigip_result (*set)(bigip_driver *, const bigip_connection *, bigip_error **))
{
    if (NIL_P(spec)) {
        return true;
    }
    bigip_connection *carrier = make_connection(memory, spec, owner, error, message);
    if (carrier == NULL) {
        return false;
    }
    const bool done = set(driver, carrier, error) == BIGIP_SUCCEEDED;
    bigip_connection_free(carrier);
    return done;
}

/* A driver that check_driver() accepted, as make_connection() makes a connection. */
static bigip_driver *
make_driver(arena *memory, VALUE spec, group *owner, bigip_error **error, VALUE *message)
{
    VALUE kind = rb_ary_entry(spec, 0);
    bigip_connection *connection = make_connection(memory, rb_ary_entry(spec, 1), owner, error, message);
    if (connection == NULL) {
        return NULL;
    }
    bigip_driver *made = NULL;
    if (is(kind, "rest")) {
        bigip_driver_rest(connection, &made, error);
    } else if (is(kind, "tmsh")) {
        bigip_driver_tmsh(connection, &made, error);
    } else if (is(kind, "tmctl")) {
        bigip_driver_tmctl(connection, &made, error);
    } else if (is(kind, "archive")) {
        VALUE options = rb_ary_entry(spec, 5), token = rb_ary_entry(options, 1);
        bigip_secret_token passphrase = {0};
        if (!NIL_P(token)) {
            passphrase.secret = arena_text(memory, rb_ary_entry(token, 0), "the secret");
            passphrase.source = arena_optional_text(memory, rb_ary_entry(token, 1), "the source");
            passphrase.version = arena_optional_text(memory, rb_ary_entry(token, 2), "the version");
        }
        bigip_driver_archive_with_options(connection,
                                          arena_optional_text(memory, rb_ary_entry(options, 0), "the format"),
                                          NIL_P(token) ? NULL : &passphrase, &made, error);
    } else {
        bigip_driver_tmui(connection, &made, error);
    }
    bigip_connection_free(connection);
    if (made == NULL) {
        if (*error == NULL && NIL_P(*message)) {
            *message = rb_str_new_cstr("the driver was not made");
        }
        return NULL;
    }
    VALUE tmui_spec = rb_ary_entry(spec, 2);
    bool done = true;
    if (!NIL_P(tmui_spec)) {
        bigip_driver *tmui = make_driver(memory, tmui_spec, owner, error, message);
        done = tmui != NULL && bigip_driver_set_tmui(made, tmui, error) == BIGIP_SUCCEEDED;
        if (tmui != NULL) {
            bigip_driver_free(tmui);
        }
    }
    done = done && set_carrier(made, memory, rb_ary_entry(spec, 3), owner, error, message, bigip_driver_set_asm);
    done = done && set_carrier(made, memory, rb_ary_entry(spec, 4), owner, error, message, bigip_driver_set_shell);
    if (!done) {
        bigip_driver_free(made);
        if (*error == NULL && NIL_P(*message)) {
            *message = rb_str_new_cstr("the driver was not made");
        }
        return NULL;
    }
    return made;
}

/* AdaptorNative.native_check(:connection or :driver, spec): makes the connection or the driver
 * and frees it, so that an error comes from the constructor of Ruby, not from Adaptor.open. */
static VALUE
native_check(VALUE module, VALUE what, VALUE spec)
{
    (void) module;
    arena *memory;
    VALUE holder = arena_new(&memory);
    const bool driver = is(what, "driver");
    if (driver) {
        check_driver(memory, spec);
    } else {
        check_connection(memory, spec);
    }
    bigip_error *error = NULL;
    VALUE message = Qnil;
    if (driver) {
        bigip_driver *made = make_driver(memory, spec, NULL, &error, &message);
        if (made != NULL) {
            bigip_driver_free(made);
        }
    } else {
        bigip_connection *made = make_connection(memory, spec, NULL, &error, &message);
        if (made != NULL) {
            bigip_connection_free(made);
        }
    }
    if (error != NULL) {
        raise_error(error, Qnil, Qnil);
    }
    if (!NIL_P(message)) {
        rb_raise(rb_eArgError, "%" PRIsVALUE, message);
    }
    RB_GC_GUARD(holder);
    return Qnil;
}

/* ---------------------------------------------------------------- Adaptor */

/* Adaptor.native_open([[authority, [driver, ...]], ...], [journal, resolver, credentials] or nil) */
static VALUE
adaptor_open(VALUE klass, VALUE entries, VALUE providers_spec)
{
    (void) klass;
    arena *memory;
    VALUE holder = arena_new(&memory);
    Check_Type(entries, T_ARRAY);
    /* Each text is copied first, so a conversion cannot raise after an allocation. */
    for (long i = 0; i < RARRAY_LEN(entries); ++i) {
        VALUE entry = rb_ary_entry(entries, i);
        Check_Type(entry, T_ARRAY);
        arena_text(memory, rb_ary_entry(entry, 0), "an authority");
        VALUE drivers = rb_ary_entry(entry, 1);
        Check_Type(drivers, T_ARRAY);
        for (long j = 0; j < RARRAY_LEN(drivers); ++j) {
            check_driver(memory, rb_ary_entry(drivers, j));
        }
    }
    const char *journal = NULL;
    VALUE resolver = Qnil, credentials = Qnil;
    if (!NIL_P(providers_spec)) {
        Check_Type(providers_spec, T_ARRAY);
        journal = arena_optional_text(memory, rb_ary_entry(providers_spec, 0), "the directory of the journal");
        resolver = rb_ary_entry(providers_spec, 1);
        credentials = rb_ary_entry(providers_spec, 2);
    }
    group *waits;
    VALUE waits_holder = group_new(&waits);
    ensure_dispatcher();

    bigip_error *error = NULL;
    bigip_drivers *drivers = bigip_drivers_new();
    if (drivers == NULL) {
        rb_raise(rb_eNoMemError, "no memory for the drivers");
    }
    for (long i = 0; i < RARRAY_LEN(entries); ++i) {
        VALUE entry = rb_ary_entry(entries, i);
        const char *authority = arena_text(memory, rb_ary_entry(entry, 0), "an authority");
        VALUE list = rb_ary_entry(entry, 1);
        for (long j = 0; j < RARRAY_LEN(list); ++j) {
            VALUE message = Qnil;
            bigip_driver *driver = make_driver(memory, rb_ary_entry(list, j), waits, &error, &message);
            if (driver != NULL) {
                bigip_drivers_add(drivers, authority, driver, &error);
                bigip_driver_free(driver);
            }
            if (error != NULL) {
                bigip_drivers_free(drivers);
                raise_error(error, Qnil, Qnil);
            }
            if (driver == NULL) {
                bigip_drivers_free(drivers);
                rb_raise(rb_eArgError, "%" PRIsVALUE, message);
            }
        }
    }
    bigip_providers *providers = NULL;
    if (!NIL_P(providers_spec)) {
        if (journal == NULL) {
            providers = bigip_providers_in_memory();
        } else if (bigip_providers_journal(journal, &providers, &error) != BIGIP_SUCCEEDED) {
            bigip_drivers_free(drivers);
            raise_error(error, Qnil, Qnil);
        }
        if (!NIL_P(resolver)) {
            callback *entry = callback_new(resolver, waits);
            char *message = NULL;
            const bigip_secret_resolver *made =
                bigip_secret_resolver_new(resolve_secret, entry, callback_release, &message);
            if (made == NULL) {
                callback_release(entry);
                bigip_parse_error_free(message);
                bigip_providers_free(providers);
                bigip_drivers_free(drivers);
                rb_raise(rb_eArgError, "the resolver was not made");
            }
            bigip_providers_set_secrets(providers, made);
            bigip_secret_resolver_free(made);
        }
        if (!NIL_P(credentials)) {
            callback *entry = callback_new(credentials, waits);
            if (!bigip_providers_set_credentials(providers, give_credentials, entry, callback_release)) {
                callback_release(entry);
                bigip_providers_free(providers);
                bigip_drivers_free(drivers);
                rb_raise(rb_eArgError, "the credentials function was not set");
            }
        }
    }
    /* The wait frees the drivers and the providers. */
    wait_call call = {.op = OP_OPEN, .a = drivers, .b = providers, .group = waits};
    bigip_adaptor *adaptor = wait_for(&call, Qnil);
    RB_GC_GUARD(holder);
    VALUE object = wrap(cAdaptor, &adaptor_type, adaptor, Qnil, Qnil);
    ((handle *) RTYPEDDATA_DATA(object))->group = waits;
    RTYPEDDATA_DATA(waits_holder) = NULL; /* the adaptor has the reference now */
    RB_GC_GUARD(waits_holder);
    return rb_obj_freeze(object);
}

static VALUE
adaptor_device(VALUE self, VALUE authority)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *name = arena_text(memory, authority, "the authority");
    bigip_device *device = NULL;
    bigip_error *error = NULL;
    if (bigip_adaptor_device(ADAPTOR(self)->pointer, name, &device, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, self, Qnil);
    }
    RB_GC_GUARD(holder);
    VALUE object = wrap(cDevice, &device_type, device, self, Qnil);
    rb_ivar_set(object, rb_intern("@authority"), str(bigip_device_authority(device)));
    return rb_obj_freeze(object);
}

static VALUE
adaptor_run(VALUE self, VALUE id)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    wait_call call = {.op = OP_ADAPTOR_RUN, .a = ADAPTOR(self)->pointer,
                      .b = arena_text(memory, id, "the ID of the run")};
    bigip_run *run = wait_for(&call, self);
    RB_GC_GUARD(holder);
    return run_value(run, self);
}

static VALUE
adaptor_recover(VALUE self)
{
    wait_call call = {.op = OP_RECOVER, .a = ADAPTOR(self)->pointer};
    bigip_run_statuses *statuses = wait_for(&call, self);
    VALUE list = rb_ary_new();
    for (size_t i = 0; i < bigip_run_statuses_count(statuses); ++i) {
        rb_ary_push(list, status_value(bigip_run_statuses_at(statuses, i)));
    }
    bigip_run_statuses_free(statuses);
    return rb_obj_freeze(list);
}

/* ---------------------------------------------------------------- Init */

static VALUE
klass(const char *path)
{
    return rb_path2class(path);
}

void
bigip_adaptor_init(void)
{
    id_new = rb_intern("new");
    id_call = rb_intern("call");
    id_drive_answer = rb_intern("driver_answer");
    id_resolve = rb_intern("resolve_secret");
    id_credentials = rb_intern("credential");
    id_error = rb_intern("error");
    id_raise_error = rb_intern("raise_error");
    id_exchange = rb_intern("bigip_exchange"); /* no @: Ruby code cannot see it */
    eUncaughtThrow = rb_path2class("UncaughtThrowError");

    mAdaptorNative = klass("BigIP::AdaptorNative");
    cAdaptor = klass("BigIP::Adaptor");
    cDevice = klass("BigIP::Device");
    cKey = klass("BigIP::Key");
    cView = klass("BigIP::View");
    cObservation = klass("BigIP::Observation");
    cField = klass("BigIP::Field");
    cTransaction = klass("BigIP::Transaction");
    cPreview = klass("BigIP::Preview");
    cChange = klass("BigIP::Change");
    cPrepared = klass("BigIP::Prepared");
    cRun = klass("BigIP::Run");
    cRunStatus = klass("BigIP::RunStatus");
    cOutcome = klass("BigIP::Outcome");
    cFixtureDevice = klass("BigIP::FixtureDevice");
    cRestRequest = klass("BigIP::RestRequest");
    cPending = klass("BigIP::Pending");
    cSecretToken = klass("BigIP::SecretToken");
    cClaim = klass("BigIP::Claim");
    cExchange = rb_define_class_under(mAdaptorNative, "Exchange", rb_cObject);
    rb_undef_alloc_func(cExchange);
    cViewHandle = rb_define_class_under(cView, "Handle", rb_cObject);
    rb_undef_alloc_func(cViewHandle);
    rb_funcall(cView, rb_intern("private_constant"), 1, ID2SYM(rb_intern("Handle")));

    callbacks_init();

    VALUE handles[] = {cAdaptor, cDevice, cKey, cTransaction, cPrepared, cRun, cOutcome, cFixtureDevice};
    for (size_t i = 0; i < sizeof handles / sizeof handles[0]; ++i) {
        rb_undef_alloc_func(handles[i]);
    }

    rb_define_module_function(mAdaptorNative, "native_check", native_check, 2);
    rb_define_private_method(rb_singleton_class(cAdaptor), "native_open", adaptor_open, 2);
    rb_define_private_method(cAdaptor, "native_device", adaptor_device, 1);
    rb_define_private_method(cAdaptor, "native_run", adaptor_run, 1);
    rb_define_private_method(cAdaptor, "native_recover", adaptor_recover, 0);

    define_device_methods();
    define_transaction_methods();
    define_run_methods();
    define_fixture_methods();
    define_catalogue_methods();
    define_error_methods();
}

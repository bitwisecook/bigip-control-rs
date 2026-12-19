/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Adaptor, and the init of the native adaptor.
 */

#include "adaptor.h"

VALUE mAdaptorNative, cAdaptor, cDevice, cKey, cView, cObservation, cField, cTransaction,
    cPreview, cChange, cPrepared, cRun, cRunStatus, cOutcome, cFixtureDevice, cRestRequest,
    cPending, cSecretToken, cExchange, cViewHandle, cClaim;
ID id_new, id_call, id_drive_answer, id_resolve, id_error, id_raise_error, id_exchange;

/* ---------------------------------------------------------------- Adaptor */

/* The profile of an entry [authority, kind, target, extra] that is not an archive: :rest,
 * :fixture, :tmsh, or :ordered with an Array of entries. NULL with the error, or with a message
 * for a driver that was not made. The caller frees the profile. */
static bigip_profile *
make_profile(arena *memory, VALUE entry, group *owner, bigip_error **error, VALUE *message)
{
    const char *kind = rb_id2name(SYM2ID(rb_ary_entry(entry, 1)));
    VALUE target = rb_ary_entry(entry, 2);
    bigip_profile *profile = NULL;
    if (strcmp(kind, "rest") == 0) {
        callback *entry_of_driver = callback_new(target, owner);
        char *text = NULL;
        const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, entry_of_driver, callback_release, &text);
        if (driver == NULL) {
            callback_release(entry_of_driver);
            *message = rb_str_new_cstr(text ? text : "the driver was not made");
            bigip_parse_error_free(text);
            return NULL;
        }
        bigip_rest_driver_set_verifies_tls(driver, RTEST(rb_ary_entry(entry, 3)));
        bigip_profile_driver(driver, &profile, error);
        bigip_rest_driver_free(driver);
    } else if (strcmp(kind, "fixture") == 0) {
        bigip_profile_fixture(FIXTURE(target)->pointer, &profile, error);
    } else if (strcmp(kind, "tmsh") == 0) {
        bigip_profile_fixture_tmsh(FIXTURE(target)->pointer, &profile, error);
    } else {
        const size_t count = (size_t) RARRAY_LEN(target);
        bigip_profile **parts = arena_alloc(memory, sizeof(bigip_profile *) * count);
        size_t made = 0;
        for (; made < count; ++made) {
            parts[made] = make_profile(memory, rb_ary_entry(target, (long) made), owner, error, message);
            if (parts[made] == NULL) {
                break;
            }
        }
        if (made == count) {
            bigip_profile_ordered((const bigip_profile *const *) parts, count, &profile, error);
        }
        for (size_t i = 0; i < made; ++i) {
            bigip_profile_free(parts[i]);
        }
    }
    if (profile == NULL && *error == NULL && NIL_P(*message)) {
        *message = rb_str_new_cstr("the profile was not made");
    }
    return profile;
}

static void
add_profile(bigip_profiles *profiles, arena *memory, VALUE entry, group *owner, bigip_error **error)
{
    const char *authority = arena_text(memory, rb_ary_entry(entry, 0), "an authority");
    if (rb_ary_entry(entry, 1) == ID2SYM(rb_intern("archive"))) {
        const char *name = arena_text(memory, rb_ary_entry(entry, 2), "the name of the archive");
        VALUE content = rb_ary_entry(entry, 3);
        bigip_bytes bytes = {(const uint8_t *) RSTRING_PTR(content), (size_t) RSTRING_LEN(content)};
        bigip_profiles_add_archive(profiles, authority, name, bytes, error);
        RB_GC_GUARD(content);
        return;
    }
    VALUE message = Qnil;
    bigip_profile *profile = make_profile(memory, entry, owner, error, &message);
    if (profile == NULL) {
        if (*error == NULL) {
            bigip_profiles_free(profiles);
            rb_raise(rb_eArgError, "%" PRIsVALUE, message);
        }
        return;
    }
    bigip_profiles_add(profiles, authority, profile, error);
    bigip_profile_free(profile);
    RB_GC_GUARD(message);
}

/* Checks an entry before any allocation: its kind, and its fixture, archive or parts. */
static void
check_entry(arena *memory, VALUE entry, int depth)
{
    Check_Type(entry, T_ARRAY);
    VALUE kind = rb_ary_entry(entry, 1);
    VALUE target = rb_ary_entry(entry, 2);
    if (kind == ID2SYM(rb_intern("fixture")) || kind == ID2SYM(rb_intern("tmsh"))) {
        FIXTURE(target);
    } else if (kind == ID2SYM(rb_intern("archive")) && depth == 0) {
        arena_text(memory, target, "the name of the archive");
        Check_Type(rb_ary_entry(entry, 3), T_STRING);
    } else if (kind == ID2SYM(rb_intern("ordered"))) {
        Check_Type(target, T_ARRAY);
        for (long i = 0; i < RARRAY_LEN(target); ++i) {
            check_entry(memory, rb_ary_entry(target, i), depth + 1);
        }
    } else if (kind == ID2SYM(rb_intern("archive"))) {
        rb_raise(rb_eArgError, "an ordered profile holds only REST and tmsh profiles");
    } else if (kind != ID2SYM(rb_intern("rest"))) {
        rb_raise(rb_eArgError, "the kind of a profile is not known");
    }
}

/* Adaptor.native_open([[authority, kind, target, extra], ...], [journal, resolver] or nil) */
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
        check_entry(memory, entry, 0);
        arena_text(memory, rb_ary_entry(entry, 0), "an authority");
    }
    const char *journal = NULL;
    VALUE resolver = Qnil;
    if (!NIL_P(providers_spec)) {
        journal = arena_optional_text(memory, rb_ary_entry(providers_spec, 0), "the directory of the journal");
        resolver = rb_ary_entry(providers_spec, 1);
    }
    group *waits;
    VALUE waits_holder = group_new(&waits);
    ensure_dispatcher();

    bigip_error *error = NULL;
    bigip_profiles *profiles = bigip_profiles_new();
    for (long i = 0; i < RARRAY_LEN(entries); ++i) {
        add_profile(profiles, memory, rb_ary_entry(entries, i), waits, &error);
        if (error != NULL) {
            bigip_profiles_free(profiles);
            raise_error(error, Qnil, Qnil);
        }
    }
    bigip_providers *providers = NULL;
    if (!NIL_P(providers_spec)) {
        if (journal == NULL) {
            providers = bigip_providers_in_memory();
        } else if (bigip_providers_journal(journal, &providers, &error) != BIGIP_SUCCEEDED) {
            bigip_profiles_free(profiles);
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
                bigip_profiles_free(profiles);
                rb_raise(rb_eArgError, "the resolver was not made");
            }
            bigip_providers_set_secrets(providers, made);
            bigip_secret_resolver_free(made);
        }
    }
    /* The wait frees the profiles and the providers. */
    wait_call call = {.op = OP_OPEN, .a = profiles, .b = providers, .group = waits};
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

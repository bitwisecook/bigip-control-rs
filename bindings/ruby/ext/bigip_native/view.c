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
    VALUE nested = rb_hash_new();
    const char *name;
    for (size_t i = 0; (name = bigip_observation_block_field_at(observation, i)) != NULL; ++i) {
        const bigip_observation *block;
        VALUE blocks = rb_ary_new();
        for (size_t j = 0; (block = bigip_observation_block_at(observation, name, j)) != NULL; ++j) {
            rb_ary_push(blocks, observation_value(block, view, owner));
        }
        rb_hash_aset(nested, str(name), rb_obj_freeze(blocks));
    }
    int32_t presence = bigip_observation_presence(observation);
    uint64_t revision = 0;
    const bigip_classification classification = bigip_observation_classification(observation);
    VALUE evidence = Qnil;
    if (classification.kind == BIGIP_CLASSIFICATION_SYSTEM || classification.kind == BIGIP_CLASSIFICATION_USER) {
        const char *kind = classification.kind == BIGIP_CLASSIFICATION_SYSTEM ? "system" : "user";
        evidence = rb_ary_new_from_args(4, ID2SYM(rb_intern(kind)), str(classification.field),
                                        str(classification.source),
                                        classification.has_revision ? ULL2NUM(classification.revision) : Qnil);
    }
    VALUE arguments[] = {
        key_value(key, false, owner),
        str(source),
        ID2SYM(rb_intern(presence > 0 ? "present" : presence == 0 ? "absent" : "unknown")),
        bigip_observation_revision(observation, &revision) ? ULL2NUM(revision) : Qnil,
        rb_obj_freeze(fields),
        rb_obj_freeze(parts),
        rb_obj_freeze(nested),
        rb_obj_freeze(sources),
        rb_obj_freeze(differences),
        evidence,
    };
    return rb_funcallv(cObservation, id_new, 9, arguments);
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

/* ---------------------------------------------------------------- links and checks */

#define VIEW(object) unwrap(object, &view_type, "BigIP::View::Handle")->pointer

/* The error is a variable, which the call sets. */
#define CHECK(call)                       \
    do {                                  \
        if ((call) != BIGIP_SUCCEEDED) {  \
            raise_error(error, Qnil, Qnil); \
        }                                 \
    } while (0)

/* [name, Key or nil, field, reason or nil, error or nil] for each link. Ruby owns the keys. */
static VALUE
links_body(VALUE data)
{
    const bigip_links *links = (const bigip_links *) data;
    VALUE list = rb_ary_new();
    for (size_t i = 0; i < bigip_links_count(links); ++i) {
        const bigip_key *key = bigip_links_key_at(links, i);
        const bigip_error *error = bigip_links_error_at(links, i);
        rb_ary_push(list, rb_ary_new_from_args(5, str(bigip_links_name_at(links, i)),
                                               key == NULL ? Qnil : key_value(bigip_key_copy(key), true, Qnil),
                                               str(bigip_links_field_at(links, i)),
                                               str(bigip_links_reason_at(links, i)),
                                               error == NULL ? Qnil : error_value(error, Qnil)));
    }
    return rb_assoc_new(list, bigip_links_complete(links) ? Qtrue : Qfalse);
}

static VALUE
links_free(VALUE data)
{
    bigip_links_free((bigip_links *) data);
    return Qnil;
}

static VALUE
links_value(bigip_links *links)
{
    return rb_ensure(links_body, (VALUE) links, links_free, (VALUE) links);
}

/* handle.links(key, field, through, kind) => [[entry], complete] */
static VALUE
view_links(VALUE self, VALUE key, VALUE field, VALUE through, VALUE kind)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *field_text = arena_text(memory, field, "the field");
    const char *through_text = arena_optional_text(memory, through, "the link of a part");
    const char *kind_text = arena_optional_text(memory, kind, "the kind");
    bigip_links *links = NULL;
    bigip_error *error = NULL;
    CHECK(bigip_view_links(VIEW(self), key_of(key), field_text, through_text, kind_text, &links, &error));
    RB_GC_GUARD(holder);
    RB_GC_GUARD(key);
    return links_value(links);
}

/* handle.users(key) => [[entry], complete] */
static VALUE
view_users(VALUE self, VALUE key)
{
    bigip_links *links = NULL;
    bigip_error *error = NULL;
    CHECK(bigip_view_users(VIEW(self), key_of(key), &links, &error));
    RB_GC_GUARD(key);
    return links_value(links);
}

static VALUE
view_check_field(VALUE self, VALUE key, VALUE field)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *field_text = arena_text(memory, field, "the field");
    bigip_error *error = NULL;
    CHECK(bigip_view_check_field(VIEW(self), key_of(key), field_text, &error));
    RB_GC_GUARD(holder);
    RB_GC_GUARD(key);
    return Qnil;
}

static VALUE
view_check_parts(VALUE self, VALUE key, VALUE field, VALUE kind)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *field_text = arena_text(memory, field, "the field");
    const char *kind_text = arena_text(memory, kind, "the kind");
    bigip_error *error = NULL;
    CHECK(bigip_view_check_parts(VIEW(self), key_of(key), field_text, kind_text, &error));
    RB_GC_GUARD(holder);
    RB_GC_GUARD(key);
    return Qnil;
}

static VALUE
view_check_kind(VALUE self, VALUE kind)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *kind_text = arena_text(memory, kind, "the kind");
    bigip_error *error = NULL;
    CHECK(bigip_view_check_kind(VIEW(self), kind_text, &error));
    RB_GC_GUARD(holder);
    return Qnil;
}

/* An empty name is the only object of its kind. */
static VALUE
view_check_object(VALUE self, VALUE kind, VALUE name)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char *kind_text = arena_text(memory, kind, "the kind");
    const char *name_text = arena_text(memory, name, "the name");
    bigip_error *error = NULL;
    CHECK(bigip_view_check_object(VIEW(self), kind_text, *name_text == 0 ? NULL : name_text, &error));
    RB_GC_GUARD(holder);
    return Qnil;
}

/* handle.pair?(certificate, handle of the key, key) */
static VALUE
view_is_pair(VALUE self, VALUE certificate, VALUE other, VALUE key)
{
    bool pair = false;
    bigip_error *error = NULL;
    CHECK(bigip_view_is_pair(VIEW(self), key_of(certificate), VIEW(other), key_of(key), &pair, &error));
    RB_GC_GUARD(certificate);
    RB_GC_GUARD(other);
    RB_GC_GUARD(key);
    return pair ? Qtrue : Qfalse;
}

/* handle.refused => {kind => error} */
static VALUE
view_refused(VALUE self)
{
    const bigip_view *view = VIEW(self);
    VALUE found = rb_hash_new();
    for (size_t i = 0; i < bigip_view_refused_count(view); ++i) {
        const char *kind = bigip_view_refused_at(view, i);
        bigip_error *error = NULL;
        if (kind == NULL || bigip_view_check_kind(view, kind, &error) == BIGIP_SUCCEEDED) {
            continue;
        }
        VALUE fields = error_fields_of(error);
        bigip_error_free(error);
        rb_hash_aset(found, str(kind), rb_funcall(mAdaptorNative, id_error, 2, fields, Qnil));
    }
    return rb_obj_freeze(found);
}

/* ---------------------------------------------------------------- database variables */

static VALUE
number_value(const bigip_variable_value *value)
{
    switch (value->type) {
    case BIGIP_VARIABLE_NUMBER:
        return LL2NUM(value->number);
    case BIGIP_VARIABLE_LARGE_NUMBER:
        return ULL2NUM(value->large_number);
    default:
        return Qnil;
    }
}

static VALUE
variable_body(VALUE data)
{
    const bigip_variable_value *value = bigip_variable_get((const bigip_variable *) data);
    switch (value->type) {
    case BIGIP_VARIABLE_UNSET:
        return rb_assoc_new(ID2SYM(rb_intern("unset")), Qnil);
    case BIGIP_VARIABLE_FLAG:
        return rb_assoc_new(ID2SYM(rb_intern("flag")), value->flag ? Qtrue : Qfalse);
    case BIGIP_VARIABLE_NUMBER:
    case BIGIP_VARIABLE_LARGE_NUMBER:
        return rb_assoc_new(ID2SYM(rb_intern("number")), number_value(value));
    case BIGIP_VARIABLE_ADDRESS:
        return rb_assoc_new(ID2SYM(rb_intern("address")), str(value->text));
    case BIGIP_VARIABLE_OUTSIDE:
        return rb_assoc_new(ID2SYM(rb_intern("outside")), str(value->text));
    default:
        return rb_assoc_new(ID2SYM(rb_intern("text")), str(value->text));
    }
}

static VALUE
permits_body(VALUE data)
{
    static const char *types[] = {"other", "words", "integer", "text", "address", "ports"};
    const bigip_variable_range *range = bigip_variable_permits((const bigip_variable *) data);
    VALUE words = rb_ary_new();
    for (size_t i = 0; i < range->word_count; ++i) {
        rb_ary_push(words, str(range->words[i]));
    }
    return rb_ary_new_from_args(5, ID2SYM(rb_intern(types[range->type <= BIGIP_RANGE_PORTS ? range->type : 0])),
                                rb_obj_freeze(words), number_value(&range->min), number_value(&range->max),
                                str(range->text));
}

static VALUE
variable_free(VALUE data)
{
    bigip_variable_free((bigip_variable *) data);
    return Qnil;
}

/* handle.variable(key, default) => [type, value] */
static VALUE
view_variable(VALUE self, VALUE key, VALUE preset)
{
    bigip_variable *variable = NULL;
    bigip_error *error = NULL;
    CHECK((RTEST(preset) ? bigip_view_variable_default : bigip_view_variable)(VIEW(self), key_of(key), &variable,
                                                                              &error));
    RB_GC_GUARD(key);
    return rb_ensure(variable_body, (VALUE) variable, variable_free, (VALUE) variable);
}

/* handle.permits(key) => [type, words, min, max, text] */
static VALUE
view_permits(VALUE self, VALUE key)
{
    bigip_variable *variable = NULL;
    bigip_error *error = NULL;
    CHECK(bigip_view_variable_range(VIEW(self), key_of(key), &variable, &error));
    RB_GC_GUARD(key);
    return rb_ensure(permits_body, (VALUE) variable, variable_free, (VALUE) variable);
}

/* The milliseconds since 1970 of the oldest answer, or nil for an archive. */
static VALUE
view_read_at(VALUE self)
{
    int64_t unix_ms = 0;
    return bigip_view_read_at(VIEW(self), &unix_ms) ? LL2NUM(unix_ms) : Qnil;
}

static VALUE
certificate_timestamp(bigip_certificate_timestamp value)
{
    return rb_assoc_new(LL2NUM(value.seconds), UINT2NUM(value.nanoseconds));
}

static VALUE
certificate_expiry_body(VALUE data)
{
    bigip_certificate_expiry *report = (bigip_certificate_expiry *) data;
    const char *states[] = {
        [BIGIP_CERTIFICATE_EXPIRES] = "expires",
        [BIGIP_CERTIFICATE_PRESENCE_UNKNOWN] = "presence_unknown",
        [BIGIP_CERTIFICATE_EXPIRY_UNREAD] = "unread",
        [BIGIP_CERTIFICATE_EXPIRY_MISSING] = "missing",
        [BIGIP_CERTIFICATE_EXPIRY_INVALID] = "invalid",
        [BIGIP_CERTIFICATE_EXPIRY_OUT_OF_RANGE] = "out_of_range",
        [BIGIP_CERTIFICATE_EXPIRY_UNAVAILABLE] = "unavailable",
    };
    const char *reasons[] = {
        [BIGIP_CERTIFICATE_NOT_REQUESTED] = "not_requested",
        [BIGIP_CERTIFICATE_NOT_VISIBLE] = "not_visible",
        [BIGIP_CERTIFICATE_TRUNCATED] = "truncated",
        [BIGIP_CERTIFICATE_UNSUPPORTED] = "unsupported",
        [BIGIP_CERTIFICATE_READ_FAILED] = "failed",
    };
    const size_t count = bigip_certificate_expiry_count(report);
    VALUE files = rb_ary_new_capa((long) count);
    for (size_t i = 0; i < count; ++i) {
        bigip_certificate_expiry_row row;
        if (!bigip_certificate_expiry_at(report, i, &row) || row.key == NULL) {
            rb_raise(rb_eRuntimeError, "Invalid native certificate expiry row");
        }
        bigip_key *key = bigip_key_copy(row.key);
        if (key == NULL) rb_raise(rb_eRuntimeError, "Missing native certificate expiry key");
        VALUE owned = key_value(key, true, Qnil);
        VALUE expires = row.state == BIGIP_CERTIFICATE_EXPIRES ? certificate_timestamp(row.expires) : Qnil;
        const char *state = row.state < sizeof states / sizeof *states ? states[row.state] : NULL;
        const char *reason = row.unread_reason < sizeof reasons / sizeof *reasons
            ? reasons[row.unread_reason] : NULL;
        rb_ary_push(files, rb_ary_new_from_args(5, owned, expires,
            ID2SYM(rb_intern(state == NULL ? "unavailable" : state)),
            reason == NULL ? Qnil : ID2SYM(rb_intern(reason)), str(row.reason_detail)));
    }
    bigip_certificate_timestamp read_at;
    VALUE read = bigip_certificate_expiry_read_at(report, &read_at) ? certificate_timestamp(read_at) : Qnil;
    bigip_certificate_expiry_refusal_record refusal;
    VALUE refused = bigip_certificate_expiry_refusal(report, &refusal)
        ? rb_ary_new_from_args(3, str(refusal.class_name), str(refusal.code), str(refusal.message)) : Qnil;
    return rb_ary_new_from_args(5, str(bigip_certificate_expiry_authority(report)), read,
        bigip_certificate_expiry_complete(report) ? Qtrue : Qfalse, refused, files);
}

static VALUE
certificate_expiry_free(VALUE data)
{
    bigip_certificate_expiry_free((bigip_certificate_expiry *) data);
    return Qnil;
}

static VALUE
view_certificate_expiry(VALUE self)
{
    bigip_certificate_expiry *report = NULL;
    bigip_error *error = NULL;
    CHECK(bigip_view_certificate_expiry(VIEW(self), &report, &error));
    return rb_ensure(certificate_expiry_body, (VALUE) report, certificate_expiry_free, (VALUE) report);
}

static VALUE
certificate_findings_body(VALUE data)
{
    bigip_certificate_findings *report = (bigip_certificate_findings *) data;
    const size_t count = bigip_certificate_findings_count(report);
    VALUE certificates = rb_ary_new_capa((long) count);
    for (size_t i = 0; i < count; ++i) {
        bigip_certificate_finding row;
        if (!bigip_certificate_findings_at(report, i, &row)) {
            rb_raise(rb_eRuntimeError, "Invalid native certificate finding");
        }
        VALUE key = rb_ary_new_from_args(3, str(row.key_algorithm), UINT2NUM(row.key_bits), str(row.key_curve));
        rb_ary_push(certificates, rb_ary_new_from_args(6, str(row.path), SIZET2NUM(row.position),
            str(row.subject), str(row.issuer), certificate_timestamp(row.expires), key));
    }

    const size_t unread_count = bigip_certificate_findings_unread_count(report);
    VALUE unread = rb_ary_new_capa((long) unread_count);
    for (size_t i = 0; i < unread_count; ++i) {
        bigip_certificate_unread row;
        if (!bigip_certificate_findings_unread_at(report, i, &row)) {
            rb_raise(rb_eRuntimeError, "Invalid native unread certificate");
        }
        rb_ary_push(unread, rb_assoc_new(str(row.path), str(row.reason)));
    }
    return rb_assoc_new(certificates, unread);
}

static VALUE
certificate_findings_free(VALUE data)
{
    bigip_certificate_findings_free((bigip_certificate_findings *) data);
    return Qnil;
}

static VALUE
view_certificate_findings(VALUE self)
{
    bigip_certificate_findings *report = NULL;
    bigip_error *error = NULL;
    CHECK(bigip_view_certificate_findings(VIEW(self), &report, &error));
    return rb_ensure(certificate_findings_body, (VALUE) report, certificate_findings_free, (VALUE) report);
}

static VALUE
ssl_profile_findings_body(VALUE data)
{
    bigip_ssl_profile_findings *report = (bigip_ssl_profile_findings *) data;
    const size_t count = bigip_ssl_profile_findings_count(report);
    VALUE profiles = rb_ary_new_capa((long) count);
    for (size_t i = 0; i < count; ++i) {
        bigip_ssl_profile_finding row;
        if (!bigip_ssl_profile_findings_at(report, i, &row)) {
            rb_raise(rb_eRuntimeError, "Invalid native SSL profile finding");
        }
        VALUE groups = Qnil;
        if (row.post_quantum_known) {
            groups = rb_ary_new_capa((long) row.post_quantum_count);
            for (size_t group = 0; group < row.post_quantum_count; ++group) {
                const char *name = bigip_ssl_profile_findings_group(report, i, group);
                if (name == NULL) rb_raise(rb_eRuntimeError, "Missing native SSL profile group");
                rb_ary_push(groups, str(name));
            }
            rb_obj_freeze(groups);
        }
        VALUE side = ID2SYM(rb_intern(row.side == BIGIP_SSL_SERVERSIDE ? "serverside" : "clientside"));
        VALUE kind = Qnil;
        if (row.cipher_kind == BIGIP_SSL_CIPHER_SUITES) kind = ID2SYM(rb_intern("suites"));
        if (row.cipher_kind == BIGIP_SSL_CIPHER_GROUP) kind = ID2SYM(rb_intern("group"));
        rb_ary_push(profiles, rb_ary_new_from_args(5, str(row.path), side, kind, str(row.ciphers), groups));
    }
    return profiles;
}

static VALUE
ssl_profile_findings_free(VALUE data)
{
    bigip_ssl_profile_findings_free((bigip_ssl_profile_findings *) data);
    return Qnil;
}

static VALUE
view_ssl_profile_findings(VALUE self)
{
    bigip_ssl_profile_findings *report = NULL;
    bigip_error *error = NULL;
    CHECK(bigip_view_ssl_profile_findings(VIEW(self), &report, &error));
    return rb_ensure(ssl_profile_findings_body, (VALUE) report, ssl_profile_findings_free, (VALUE) report);
}

/* The arguments of View.new: the authority, the observations, the differences and the handle, which
 * owns the view. */
VALUE
view_parts(bigip_view *view)
{
    VALUE owner = wrap(cViewHandle, &view_type, view, Qnil, Qnil);
    VALUE observations = rb_ary_new();
    for (size_t i = 0; i < bigip_view_count(view); ++i) {
        rb_ary_push(observations, observation_value(bigip_view_at(view, i), view, owner));
    }
    return rb_ary_new_from_args(4, str(bigip_view_authority(view)), rb_obj_freeze(observations),
                                view_differences(view, owner), owner);
}

/* The arguments of View.new for the native objects that a document sets. */
static VALUE
document_view(VALUE self, VALUE engine, VALUE document)
{
    (void) self;
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    CHECK(bigip_document_view(StringValueCStr(engine), NULL, StringValueCStr(document), NULL, &view, &error));
    RB_GC_GUARD(engine);
    RB_GC_GUARD(document);
    return view_parts(view);
}

/* The Key of one object that a block sets, or nil after the last one. */
static VALUE
view_document_object(VALUE self, VALUE pointer, VALUE index)
{
    const bigip_key *key = NULL;
    bigip_error *error = NULL;
    CHECK(bigip_view_document_object(VIEW(self), StringValueCStr(pointer), NUM2SIZET(index), &key, &error));
    RB_GC_GUARD(pointer);
    return key == NULL ? Qnil : key_value(key, false, self);
}

/* The Key of the object with a path and one of some kinds. */
static VALUE
view_named(VALUE self, VALUE kinds, VALUE path)
{
    arena *memory;
    VALUE holder = arena_new(&memory);
    const char **list = arena_alloc(memory, sizeof(char *) * (size_t) RARRAY_LEN(kinds));
    for (long i = 0; i < RARRAY_LEN(kinds); ++i) {
        list[i] = arena_text(memory, rb_ary_entry(kinds, i), "a kind");
    }
    const bigip_key *key = NULL;
    bigip_error *error = NULL;
    CHECK(bigip_view_named(VIEW(self), list, (size_t) RARRAY_LEN(kinds), arena_text(memory, path, "the path"),
                           &key, &error));
    RB_GC_GUARD(holder);
    return key_value(key, false, self);
}

void
define_view_methods(void)
{
    rb_define_singleton_method(mAdaptorNative, "document_view", document_view, 2);
    rb_define_method(cViewHandle, "document_object", view_document_object, 2);
    rb_define_method(cViewHandle, "named", view_named, 2);
    rb_define_method(cViewHandle, "links", view_links, 4);
    rb_define_method(cViewHandle, "users", view_users, 1);
    rb_define_method(cViewHandle, "check_field", view_check_field, 2);
    rb_define_method(cViewHandle, "check_parts", view_check_parts, 3);
    rb_define_method(cViewHandle, "check_kind", view_check_kind, 1);
    rb_define_method(cViewHandle, "check_object", view_check_object, 2);
    rb_define_method(cViewHandle, "pair?", view_is_pair, 3);
    rb_define_method(cViewHandle, "refused", view_refused, 0);
    rb_define_method(cViewHandle, "certificate_expiry", view_certificate_expiry, 0);
    rb_define_method(cViewHandle, "certificate_findings", view_certificate_findings, 0);
    rb_define_method(cViewHandle, "ssl_profile_findings", view_ssl_profile_findings, 0);
    rb_define_method(cViewHandle, "variable", view_variable, 2);
    rb_define_method(cViewHandle, "permits", view_permits, 1);
    rb_define_method(cViewHandle, "read_at", view_read_at, 0);
}

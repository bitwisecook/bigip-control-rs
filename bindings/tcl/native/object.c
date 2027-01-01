/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The objects of a view, their fields and their links. A command names an object by its view and its
 * ref, the list of key_out(). */

#include "internal.h"

#include "../../c/bigip/model/kinds.h"
#include "../../c/bigip/tls.h"

static int
got(Tcl_Interp *interp, State *state, bigip_got found, bigip_error *error)
{
    return found == BIGIP_GOT_FAILED ? fail(interp, state, error) : TCL_OK;
}

static int
object_in(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[], bigip_object *object)
{
    Handle *view = get_handle(interp, state, objv[0], VIEW);
    bigip_key *key = NULL;
    if (view == NULL || key_in(interp, state, NULL, objv[1], &key) != TCL_OK) {
        return TCL_ERROR;
    }
    object->view = view->pointer;
    object->observation = bigip_view_get(object->view, key);
    bigip_key_free(key);
    return object->observation != NULL ? TCL_OK : invalid(interp, "the view does not have this object");
}

int
cmd_view_authority(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *view = get_handle(interp, state, objv[0], VIEW);
    if (view == NULL) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, new_text(state, bigip_view_authority(view->pointer)));
    return TCL_OK;
}

/* A dictionary from each kind that the device refused to its -errorcode and its message. */
int
cmd_view_refused(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *view = get_handle(interp, state, objv[0], VIEW);
    if (view == NULL) {
        return TCL_ERROR;
    }
    Tcl_Obj *kinds = Tcl_NewDictObj();
    const size_t count = bigip_view_refused_count(view->pointer);
    for (size_t i = 0; i < count; ++i) {
        const char *kind = bigip_view_refused_at(view->pointer, i);
        bigip_error *error = NULL;
        if (bigip_view_check_kind(view->pointer, kind, &error) != BIGIP_SUCCEEDED) {
            Tcl_Obj *reason[] = {error_code(state, error), new_text(state, bigip_error_message(error))};
            put(kinds, kind, Tcl_NewListObj(2, reason));
        }
        bigip_error_free(error);
    }
    Tcl_SetObjResult(interp, kinds);
    return TCL_OK;
}

Tcl_Obj *
certificate_time(bigip_certificate_timestamp time)
{
    Tcl_Obj *result = Tcl_NewDictObj();
    put(result, "seconds", Tcl_NewWideIntObj((Tcl_WideInt) time.seconds));
    put(result, "nanoseconds", Tcl_NewWideIntObj((Tcl_WideInt) time.nanoseconds));
    return result;
}

static Tcl_Obj *
certificate_refusal(State *state, const bigip_certificate_expiry *report)
{
    bigip_certificate_expiry_refusal_record refusal;
    Tcl_Obj *value = Tcl_NewDictObj();
    if (bigip_certificate_expiry_refusal(report, &refusal)) {
        put(value, "class", new_text(state, refusal.class_name));
        put(value, "code", new_text(state, refusal.code));
        put(value, "message", new_text(state, refusal.message));
    }
    return value;
}

static Tcl_Obj *
certificate_file(State *state, const bigip_certificate_expiry_row *row)
{
    static const char *states[] = {
        [BIGIP_CERTIFICATE_EXPIRES] = "expires",
        [BIGIP_CERTIFICATE_PRESENCE_UNKNOWN] = "presence-unknown",
        [BIGIP_CERTIFICATE_EXPIRY_UNREAD] = "unread",
        [BIGIP_CERTIFICATE_EXPIRY_MISSING] = "missing",
        [BIGIP_CERTIFICATE_EXPIRY_INVALID] = "invalid",
        [BIGIP_CERTIFICATE_EXPIRY_OUT_OF_RANGE] = "out-of-range",
        [BIGIP_CERTIFICATE_EXPIRY_UNAVAILABLE] = "unavailable",
    };
    static const char *reasons[] = {
        [BIGIP_CERTIFICATE_NOT_REQUESTED] = "not-requested",
        [BIGIP_CERTIFICATE_NOT_VISIBLE] = "not-visible",
        [BIGIP_CERTIFICATE_TRUNCATED] = "truncated",
        [BIGIP_CERTIFICATE_UNSUPPORTED] = "unsupported",
        [BIGIP_CERTIFICATE_READ_FAILED] = "failed",
    };
    const char *availability = row->state < sizeof states / sizeof *states ? states[row->state] : NULL;
    const char *reason = row->unread_reason < sizeof reasons / sizeof *reasons ? reasons[row->unread_reason] : NULL;
    Tcl_Obj *file = Tcl_NewDictObj();
    put(file, "ref", key_out(state, row->key));
    put(file, "state", new_text(state, availability == NULL ? "unavailable" : availability));
    if (row->state == BIGIP_CERTIFICATE_EXPIRES) put(file, "expires", certificate_time(row->expires));
    if (reason != NULL) put(file, "unread_reason", new_text(state, reason));
    if (row->reason_detail != NULL) put(file, "detail", new_text(state, row->reason_detail));
    return file;
}

/* Certificate file inventory from a loaded view. No I/O. */
int
cmd_view_certificate_expiry(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *view = get_handle(interp, state, objv[0], VIEW);
    if (view == NULL) return TCL_ERROR;
    bigip_certificate_expiry *report = NULL;
    bigip_error *error = NULL;
    if (bigip_view_certificate_expiry(view->pointer, &report, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_Obj *files = Tcl_NewListObj(0, NULL);
    Tcl_IncrRefCount(files);
    size_t count = bigip_certificate_expiry_count(report);
    for (size_t i = 0; i < count; ++i) {
        bigip_certificate_expiry_row row;
        if (!bigip_certificate_expiry_at(report, i, &row) || row.key == NULL) {
            Tcl_DecrRefCount(files);
            bigip_certificate_expiry_free(report);
            return invalid(interp, "invalid native certificate expiry row");
        }
        Tcl_ListObjAppendElement(NULL, files, certificate_file(state, &row));
    }
    Tcl_Obj *result = Tcl_NewDictObj();
    bigip_certificate_timestamp read_at;
    put(result, "authority", new_text(state, bigip_certificate_expiry_authority(report)));
    put(result, "read_at", bigip_certificate_expiry_read_at(report, &read_at)
        ? certificate_time(read_at) : Tcl_NewDictObj());
    put(result, "complete", Tcl_NewBooleanObj(bigip_certificate_expiry_complete(report)));
    put(result, "refusal", certificate_refusal(state, report));
    put(result, "files", files);
    Tcl_DecrRefCount(files);
    bigip_certificate_expiry_free(report);
    Tcl_SetObjResult(interp, result);
    return TCL_OK;
}

int
cmd_view_certificate_findings(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *view = get_handle(interp, state, objv[0], VIEW);
    if (view == NULL) return TCL_ERROR;
    bigip_certificate_findings *report = NULL;
    bigip_error *error = NULL;
    if (bigip_view_certificate_findings(view->pointer, &report, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }

    Tcl_Obj *certificates = Tcl_NewListObj(0, NULL);
    Tcl_Obj *unread = Tcl_NewListObj(0, NULL);
    Tcl_IncrRefCount(certificates);
    Tcl_IncrRefCount(unread);
    size_t count = bigip_certificate_findings_count(report);
    for (size_t i = 0; i < count; ++i) {
        bigip_certificate_finding row;
        if (!bigip_certificate_findings_at(report, i, &row)) goto invalid_row;

        Tcl_Obj *key = Tcl_NewDictObj();
        put(key, "algorithm", new_text(state, row.key_algorithm));
        put(key, "bits", Tcl_NewWideIntObj((Tcl_WideInt) row.key_bits));
        if (row.key_curve != NULL) put(key, "curve", new_text(state, row.key_curve));

        Tcl_Obj *certificate = Tcl_NewDictObj();
        put(certificate, "path", new_text(state, row.path));
        put(certificate, "position", Tcl_NewWideIntObj((Tcl_WideInt) row.position));
        put(certificate, "subject", new_text(state, row.subject));
        put(certificate, "issuer", new_text(state, row.issuer));
        put(certificate, "expires", certificate_time(row.expires));
        put(certificate, "key", key);
        Tcl_ListObjAppendElement(NULL, certificates, certificate);
    }

    size_t unread_count = bigip_certificate_findings_unread_count(report);
    for (size_t i = 0; i < unread_count; ++i) {
        bigip_certificate_unread row;
        if (!bigip_certificate_findings_unread_at(report, i, &row)) goto invalid_row;

        Tcl_Obj *file = Tcl_NewDictObj();
        put(file, "path", new_text(state, row.path));
        put(file, "reason", new_text(state, row.reason));
        Tcl_ListObjAppendElement(NULL, unread, file);
    }

    Tcl_Obj *result = Tcl_NewDictObj();
    put(result, "certificates", certificates);
    put(result, "unread", unread);
    Tcl_SetObjResult(interp, result);

    Tcl_DecrRefCount(unread);
    Tcl_DecrRefCount(certificates);
    bigip_certificate_findings_free(report);
    return TCL_OK;

invalid_row:
    Tcl_DecrRefCount(unread);
    Tcl_DecrRefCount(certificates);
    bigip_certificate_findings_free(report);
    return invalid(interp, "invalid native certificate finding");
}

static Tcl_Obj *
profile_finding(State *state, const bigip_ssl_profile_findings *report, size_t index)
{
    bigip_ssl_profile_finding row;
    if (!bigip_ssl_profile_findings_at(report, index, &row)) return NULL;

    Tcl_Obj *groups = NULL;
    if (row.post_quantum_known) {
        groups = Tcl_NewListObj(0, NULL);
        Tcl_IncrRefCount(groups);
        for (size_t i = 0; i < row.post_quantum_count; ++i) {
            const char *name = bigip_ssl_profile_findings_group(report, index, i);
            if (name == NULL) {
                Tcl_DecrRefCount(groups);
                return NULL;
            }
            Tcl_ListObjAppendElement(NULL, groups, new_text(state, name));
        }
    }

    Tcl_Obj *profile = Tcl_NewDictObj();
    put(profile, "path", new_text(state, row.path));
    put(profile, "side", new_text(state, row.side == BIGIP_SSL_SERVERSIDE ? "serverside" : "clientside"));
    if (row.cipher_kind != BIGIP_SSL_CIPHERS_UNKNOWN) {
        put(profile, "cipher_kind", new_text(state, row.cipher_kind == BIGIP_SSL_CIPHER_GROUP ? "group" : "suites"));
        put(profile, "ciphers", new_text(state, row.ciphers));
    }
    if (groups != NULL) {
        put(profile, "post_quantum_groups", groups);
        Tcl_DecrRefCount(groups);
    }
    return profile;
}

int
cmd_view_ssl_profile_findings(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *view = get_handle(interp, state, objv[0], VIEW);
    if (view == NULL) return TCL_ERROR;
    bigip_ssl_profile_findings *report = NULL;
    bigip_error *error = NULL;
    if (bigip_view_ssl_profile_findings(view->pointer, &report, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }

    Tcl_Obj *profiles = Tcl_NewListObj(0, NULL);
    Tcl_IncrRefCount(profiles);
    size_t count = bigip_ssl_profile_findings_count(report);
    for (size_t i = 0; i < count; ++i) {
        Tcl_Obj *profile = profile_finding(state, report, i);
        if (profile == NULL) {
            Tcl_DecrRefCount(profiles);
            bigip_ssl_profile_findings_free(report);
            return invalid(interp, "invalid native SSL profile finding");
        }
        Tcl_ListObjAppendElement(NULL, profiles, profile);
    }
    Tcl_SetObjResult(interp, profiles);
    Tcl_DecrRefCount(profiles);
    bigip_ssl_profile_findings_free(report);
    return TCL_OK;
}

/* view_find view kind name: the ref of an object, or an empty value if the device does not have it. */
int
cmd_view_find(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *view = get_handle(interp, state, objv[0], VIEW);
    if (view == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_object object = {0};
    bigip_error *error = NULL;
    const char *name = Tcl_GetCharLength(objv[2]) > 0 ? arena_text(&arena, state, objv[2]) : NULL;
    const bigip_got found = bigip_model_find(view->pointer, arena_text(&arena, state, objv[1]), name, &object, &error);
    arena_free(&arena);
    if (found == BIGIP_GOT_VALUE) {
        Tcl_SetObjResult(interp, key_out(state, bigip_object_ref(object)));
    }
    return got(interp, state, found, error);
}

/* view_all view kind: the ref of each object of a kind, or of every kind if the kind is empty. */
int
cmd_view_all(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *view = get_handle(interp, state, objv[0], VIEW);
    if (view == NULL) {
        return TCL_ERROR;
    }
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    bigip_error *error = NULL;
    bigip_got found = BIGIP_GOT_EMPTY;
    if (Tcl_GetCharLength(objv[1]) == 0) {
        const size_t count = bigip_view_count(view->pointer);
        for (size_t i = 0; i < count; ++i) {
            const bigip_observation *observation = bigip_view_at(view->pointer, i);
            if (bigip_observation_presence(observation) != 0) {
                Tcl_ListObjAppendElement(NULL, list, key_out(state, bigip_observation_key(observation)));
            }
        }
    } else {
        Arena arena = {0};
        const char *kind = arena_text(&arena, state, objv[1]);
        bigip_object object;
        size_t cursor = 0;
        while ((found = bigip_model_next(view->pointer, kind, &cursor, &object, &error)) == BIGIP_GOT_VALUE) {
            Tcl_ListObjAppendElement(NULL, list, key_out(state, bigip_object_ref(object)));
        }
        arena_free(&arena);
    }
    Tcl_SetObjResult(interp, list);
    return got(interp, state, found, error);
}

int
cmd_object_dict(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    bigip_object object;
    if (object_in(interp, state, objv, &object) != TCL_OK) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, observation_out(state, object.observation, object.view));
    return TCL_OK;
}

/* object_value view ref field: the type and the value of a field, or an empty value if it is not set. */
int
cmd_object_value(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    bigip_object object;
    if (object_in(interp, state, objv, &object) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    const bigip_data *data = NULL;
    bigip_error *error = NULL;
    const bigip_got found = bigip_model_field(object, arena_text(&arena, state, objv[2]), &data, &error);
    arena_free(&arena);
    if (found == BIGIP_GOT_VALUE) {
        Tcl_Obj *value[] = {Tcl_NewStringObj(data_type(data), -1), data_out(state, data)};
        Tcl_SetObjResult(interp, Tcl_NewListObj(2, value));
    }
    return got(interp, state, found, error);
}

/* object_misfit ref field text: fails with the error of a value that does not have the form of its field. */
int
cmd_object_misfit(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    bigip_key *key = NULL;
    if (key_in(interp, state, NULL, objv[0], &key) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_error *error = NULL;
    bigip_view_misfit(key, arena_text(&arena, state, objv[1]), arena_text(&arena, state, objv[2]), &error);
    arena_free(&arena);
    bigip_key_free(key);
    return fail(interp, state, error);
}

/* Each link as a dictionary: the name, the field if the link starts at another object, and the ref of
 * the other object, or the -errorcode and the message that tell why the view does not have it. */
static Tcl_Obj *
links_out(State *state, const bigip_view *view, const bigip_links *links, bool users)
{
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    const size_t count = bigip_links_count(links);
    for (size_t i = 0; i < count; ++i) {
        Tcl_Obj *link = Tcl_NewDictObj();
        const bigip_key *key = bigip_links_key_at(links, i);
        const bigip_observation *target = key != NULL ? bigip_view_get(view, key) : NULL;
        put(link, "name", new_text(state, bigip_links_name_at(links, i)));
        if (users) {
            put(link, "field", new_text(state, bigip_links_field_at(links, i)));
        }
        if (target != NULL) {
            put(link, "ref", key_out(state, bigip_observation_key(target)));
        } else {
            const bigip_error *error = bigip_links_error_at(links, i);
            put(link, "errorcode", error_code(state, error));
            put(link, "message", new_text(state, bigip_error_message(error)));
        }
        Tcl_ListObjAppendElement(NULL, list, link);
    }
    return list;
}

/* object_links view ref field through kind */
int
cmd_object_links(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    bigip_object object;
    if (object_in(interp, state, objv, &object) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_error *error = NULL;
    const char *through = Tcl_GetCharLength(objv[3]) > 0 ? arena_text(&arena, state, objv[3]) : NULL;
    const char *kind = Tcl_GetCharLength(objv[4]) > 0 ? arena_text(&arena, state, objv[4]) : NULL;
    const bigip_links *links = bigip_view_lend_links(object.view, bigip_object_ref(object),
                                                     arena_text(&arena, state, objv[2]), through, kind, &error);
    arena_free(&arena);
    if (links == NULL) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, links_out(state, object.view, links, false));
    return TCL_OK;
}

int
cmd_object_users(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    bigip_object object;
    if (object_in(interp, state, objv, &object) != TCL_OK) {
        return TCL_ERROR;
    }
    bigip_error *error = NULL;
    const bigip_links *users = bigip_view_lend_users(object.view, bigip_object_ref(object), &error);
    if (users == NULL) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, links_out(state, object.view, users, true));
    return TCL_OK;
}

/* object_parts view ref field kind: a dictionary from the name of each part, or of each nested block of the
 * field, to its ref. */
int
cmd_object_parts(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    bigip_object object, part;
    if (object_in(interp, state, objv, &object) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    const char *field = arena_text(&arena, state, objv[2]);
    const char *kind = arena_text(&arena, state, objv[3]);
    Tcl_Obj *parts = Tcl_NewDictObj();
    bigip_error *error = NULL;
    bigip_got found;
    size_t cursor = 0;
    while ((found = bigip_model_next_part(object, field, kind, &cursor, &part, &error)) == BIGIP_GOT_VALUE) {
        Tcl_DictObjPut(NULL, parts, new_text(state, bigip_object_name(part)), key_out(state, bigip_object_ref(part)));
    }
    const bigip_observation *block;
    for (size_t i = 0; (block = bigip_observation_block_at(object.observation, field, i)) != NULL; ++i) {
        const bigip_key *ref = bigip_observation_key(block);
        Tcl_DictObjPut(NULL, parts, new_text(state, bigip_key_name(ref)), key_out(state, ref));
    }
    arena_free(&arena);
    Tcl_SetObjResult(interp, parts);
    return got(interp, state, found, error);
}

/* object_pair view ref view ref: true if a certificate and a key have the same public key. */
int
cmd_object_pair(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    bigip_object certificate, key;
    if (object_in(interp, state, objv, &certificate) != TCL_OK || object_in(interp, state, objv + 2, &key) != TCL_OK) {
        return TCL_ERROR;
    }
    bool matches = false;
    bigip_error *error = NULL;
    if (bigip_view_is_pair(certificate.view, bigip_object_ref(certificate), key.view, bigip_object_ref(key), &matches,
                           &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, Tcl_NewBooleanObj(matches));
    return TCL_OK;
}

static Tcl_Obj *
number_out(const bigip_variable_value *value)
{
    if (value->type == BIGIP_VARIABLE_LARGE_NUMBER) {
        return Tcl_ObjPrintf("%" PRIu64, value->large_number);
    }
    return value->type == BIGIP_VARIABLE_NUMBER ? Tcl_NewWideIntObj(value->number) : Tcl_NewObj();
}

static Tcl_Obj *
range_out(State *state, const bigip_variable_range *range)
{
    static const char *const types[] = {"other", "words", "integer", "text", "address", "ports"};
    Tcl_Obj *words = Tcl_NewListObj(0, NULL);
    for (size_t i = 0; i < range->word_count; ++i) {
        Tcl_ListObjAppendElement(NULL, words, new_text(state, range->words[i]));
    }
    Tcl_Obj *found = Tcl_NewDictObj();
    put(found, "type", Tcl_NewStringObj(types[range->type <= BIGIP_RANGE_PORTS ? range->type : 0], -1));
    put(found, "words", words);
    put(found, "min", number_out(&range->min));
    put(found, "max", number_out(&range->max));
    put(found, "text", new_text(state, range->text));
    return found;
}

/* object_variable view ref part: the {type value} of the value or the default of a database variable, or
 * the dictionary of its range. */
int
cmd_object_variable(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    static const char *const parts[] = {"value", "default", "range", NULL};
    static bigip_result (*const read[])(const bigip_view *, const bigip_key *, bigip_variable **, bigip_error **) = {
        bigip_view_variable, bigip_view_variable_default, bigip_view_variable_range};
    static const char *const types[] = {"unset", "flag", "text", "text", "text", "address", "text", "text", "outside"};
    bigip_object object;
    int part;
    if (object_in(interp, state, objv, &object) != TCL_OK ||
        Tcl_GetIndexFromObj(interp, objv[2], parts, "part", TCL_EXACT, &part) != TCL_OK) {
        return TCL_ERROR;
    }
    bigip_variable *variable = NULL;
    bigip_error *error = NULL;
    if (read[part](object.view, bigip_object_ref(object), &variable, &error) != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    const bigip_variable_value *value = bigip_variable_get(variable);
    if (part == 2) {
        Tcl_SetObjResult(interp, range_out(state, bigip_variable_permits(variable)));
    } else {
        Tcl_Obj *found[] = {
            Tcl_NewStringObj(types[value->type <= BIGIP_VARIABLE_OUTSIDE ? value->type : BIGIP_VARIABLE_TEXT], -1),
            value->type == BIGIP_VARIABLE_FLAG    ? Tcl_NewBooleanObj(value->flag)
            : value->type == BIGIP_VARIABLE_UNSET ? Tcl_NewObj()
                                                  : new_text(state, value->text)};
        Tcl_SetObjResult(interp, Tcl_NewListObj(2, found));
    }
    bigip_variable_free(variable);
    return TCL_OK;
}

/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* Connections and the drivers over them, and the drivers of an open. */

#include "internal.h"

/* The result of a C call that makes a connection or a driver: its handle, or the error. */
static int
made(Tcl_Interp *interp, State *state, bigip_result result, Type type, void *pointer, bigip_error *error)
{
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, type, pointer, NULL));
    return TCL_OK;
}

/* connection_https authority account verifies ca: the ca has -ca_file and -ca_pem of the caller. */
int
cmd_connection_https(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    int verifies;
    if (Tcl_GetBooleanFromObj(interp, objv[2], &verifies) != TCL_OK) {
        return TCL_ERROR;
    }
    Tcl_Size count;
    Tcl_Obj **ca;
    if (Tcl_ListObjGetElements(interp, objv[3], &count, &ca) != TCL_OK) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_tls_options tls = {.insecure_skip_verify = verifies == 0};
    for (Tcl_Size i = 0; i + 1 < count; i += 2) {
        const char *text = arena_text(&arena, state, ca[i + 1]);
        if (strcmp(Tcl_GetString(ca[i]), "-ca_file") == 0) {
            tls.ca_file = text;
        } else {
            tls.ca_pem = text;
        }
    }
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_connection_https(arena_text(&arena, state, objv[0]), arena_text(&arena, state, objv[1]),
                                                 &tls, &connection, &error);
    arena_free(&arena);
    return made(interp, state, result, CONNECTION, connection, error);
}

/* connection_ssh authority account known_hosts */
int
cmd_connection_ssh(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Arena arena = {0};
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_connection_ssh(arena_text(&arena, state, objv[0]), arena_text(&arena, state, objv[1]),
                                               arena_text(&arena, state, objv[2]), &connection, &error);
    arena_free(&arena);
    return made(interp, state, result, CONNECTION, connection, error);
}

/* A connection derived from a carrier. */
static int
carrier_of(Tcl_Interp *interp, State *state, Tcl_Obj *name,
           bigip_result (*make)(const bigip_connection *, bigip_connection **, bigip_error **))
{
    Handle *from = get_handle(interp, state, name, CONNECTION);
    if (from == NULL) {
        return TCL_ERROR;
    }
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    bigip_result result = make(from->pointer, &connection, &error);
    return made(interp, state, result, CONNECTION, connection, error);
}

int
cmd_connection_tmsh_over_bash(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return carrier_of(interp, state, objv[0], bigip_connection_tmsh_over_bash);
}

int
cmd_bash_driver(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *ssh = get_handle(interp, state, objv[0], CONNECTION);
    if (ssh == NULL) {
        return TCL_ERROR;
    }
    bigip_bash_driver *bash = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_bash_driver_new(ssh->pointer, &bash, &error);
    return made(interp, state, result, BASH_DRIVER, bash, error);
}

int
cmd_connection_shell_over_rest(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return carrier_of(interp, state, objv[0], bigip_connection_shell_over_rest);
}

int
cmd_connection_asm_shell(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return carrier_of(interp, state, objv[0], bigip_connection_asm_shell);
}

/* connection_file path */
int
cmd_connection_file(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Arena arena = {0};
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_connection_file(arena_text(&arena, state, objv[0]), &connection, &error);
    arena_free(&arena);
    return made(interp, state, result, CONNECTION, connection, error);
}

/* connection_bytes name content */
int
cmd_connection_bytes(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Tcl_Size length;
    const unsigned char *data = bytes_of(objv[1], &length);
    if (data == NULL) {
        return invalid(interp, "the content of a connection is bytes");
    }
    Arena arena = {0};
    bigip_bytes content = {length > 0 ? data : NULL, (size_t) length};
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_connection_bytes(arena_text(&arena, state, objv[0]), content, &connection, &error);
    arena_free(&arena);
    return made(interp, state, result, CONNECTION, connection, error);
}

/* connection_fixture fixture */
int
cmd_connection_fixture(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *fixture = get_handle(interp, state, objv[0], FIXTURE);
    if (fixture == NULL) {
        return TCL_ERROR;
    }
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_connection_fixture(fixture->pointer, &connection, &error);
    return made(interp, state, result, CONNECTION, connection, error);
}

/* connection_exchange command verifies: iControl REST through a command prefix of the program. */
int
cmd_connection_exchange(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    int verifies;
    if (Tcl_GetBooleanFromObj(interp, objv[1], &verifies) != TCL_OK) {
        return TCL_ERROR;
    }
    Callback *callback = new_callback(interp, objv[0]);
    char *message = NULL;
    const bigip_exchange *exchange = bigip_exchange_new(send_request, callback, free_callback, &message);
    if (exchange == NULL) {
        free_callback(callback);
        bigip_parse_error_free(message);
        return refuse(interp, "internal", "bigip.tcl.driver", "the library cannot make the exchange");
    }
    bigip_exchange_set_verifies_tls(exchange, verifies != 0);
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_connection_exchange(exchange, &connection, &error);
    bigip_exchange_free(exchange);
    return made(interp, state, result, CONNECTION, connection, error);
}

/* connection_with_account connection account */
int
cmd_connection_with_account(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *from = get_handle(interp, state, objv[0], CONNECTION);
    if (from == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_connection *connection = NULL;
    bigip_error *error = NULL;
    bigip_result result =
        bigip_connection_with_account(from->pointer, arena_text(&arena, state, objv[1]), &connection, &error);
    arena_free(&arena);
    return made(interp, state, result, CONNECTION, connection, error);
}

/* driver kind connection: kind is rest, tmsh, tmui or tmctl. */
int
cmd_driver(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    static const char *const KINDS[] = {"rest", "tmsh", "tmui", "tmctl", NULL};
    static bigip_result (*const MAKE[])(const bigip_connection *, bigip_driver **, bigip_error **) = {
        bigip_driver_rest, bigip_driver_tmsh, bigip_driver_tmui, bigip_driver_tmctl,
    };
    int kind;
    if (Tcl_GetIndexFromObj(interp, objv[0], KINDS, "driver", 0, &kind) != TCL_OK) {
        return TCL_ERROR;
    }
    Handle *connection = get_handle(interp, state, objv[1], CONNECTION);
    if (connection == NULL) {
        return TCL_ERROR;
    }
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    bigip_result result = MAKE[kind](connection->pointer, &driver, &error);
    return made(interp, state, result, DRIVER, driver, error);
}

/* driver_archive connection format secret source version: an empty text is none. */
int
cmd_driver_archive(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *connection = get_handle(interp, state, objv[0], CONNECTION);
    if (connection == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    const char *texts[4];
    for (int i = 0; i < 4; ++i) {
        texts[i] = Tcl_GetCharLength(objv[i + 1]) > 0 ? arena_text(&arena, state, objv[i + 1]) : NULL;
    }
    const bigip_secret_token token = {texts[1], texts[2], texts[3]};
    const bool has_token = texts[1] != NULL || texts[2] != NULL || texts[3] != NULL;
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_driver_archive_with_options(connection->pointer, texts[0], has_token ? &token : NULL,
                                                            &driver, &error);
    arena_free(&arena);
    return made(interp, state, result, DRIVER, driver, error);
}

/* driver_list drivers rule */
int
cmd_driver_list(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    if (strcmp(Tcl_GetString(objv[1]), "ordered") != 0) {
        return invalid(interp, "-rule takes the value ordered");
    }
    Tcl_Obj **items;
    Tcl_Size count;
    if (Tcl_ListObjGetElements(interp, objv[0], &count, &items) != TCL_OK) {
        return TCL_ERROR;
    }
    if (count == 0 || (size_t) count > SIZE_MAX / sizeof(const bigip_driver *)) {
        return invalid(interp, "a driver list needs a non-empty list of children");
    }
    Arena arena = {0};
    const bigip_driver **children = arena_alloc(&arena, (size_t) count * sizeof(*children));
    for (Tcl_Size i = 0; i < count; ++i) {
        Handle *child = get_handle(interp, state, items[i], DRIVER);
        if (child == NULL) {
            arena_free(&arena);
            return TCL_ERROR;
        }
        children[i] = child->pointer;
    }
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_driver_list(children, (size_t) count, BIGIP_LIST_ORDERED, &driver, &error);
    arena_free(&arena);
    return made(interp, state, result, DRIVER, driver, error);
}

/* driver_routed primary tmui asm_shell zonerunner_shell: an empty route is unused. */
int
cmd_driver_routed(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *primary = get_handle(interp, state, objv[0], DRIVER);
    if (primary == NULL) {
        return TCL_ERROR;
    }
    void *routes[3] = {NULL, NULL, NULL};
    for (int i = 0; i < 3; ++i) {
        if (Tcl_GetCharLength(objv[i + 1]) == 0) {
            continue;
        }
        Handle *route = get_handle(interp, state, objv[i + 1], i == 0 ? DRIVER : CONNECTION);
        if (route == NULL) {
            return TCL_ERROR;
        }
        routes[i] = route->pointer;
    }
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_driver_routed(primary->pointer, routes[0], routes[1], routes[2], &driver, &error);
    return made(interp, state, result, DRIVER, driver, error);
}

/* driver_cached driver max_age_ms max_bytes */
int
cmd_driver_cached(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *child = get_handle(interp, state, objv[0], DRIVER);
    uint64_t age, bytes;
    if (child == NULL ||
        unsigned_in(interp, objv[1], &age, "the cache age takes a non-negative number of milliseconds") != TCL_OK ||
        unsigned_in(interp, objv[2], &bytes, "-max-bytes takes a non-negative integer") != TCL_OK) {
        return TCL_ERROR;
    }
    if (bytes > SIZE_MAX) {
        return invalid(interp, "-max-bytes exceeds the size limit");
    }
    const bigip_cache_options options = {.max_age_ms = age, .max_bytes = (size_t) bytes};
    bigip_driver *driver = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_driver_cached(child->pointer, &options, &driver, &error);
    return made(interp, state, result, DRIVER, driver, error);
}

/* driver_tmui driver tmui */
int
cmd_driver_tmui(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *driver = get_handle(interp, state, objv[0], DRIVER);
    Handle *tmui = driver == NULL ? NULL : get_handle(interp, state, objv[1], DRIVER);
    if (tmui == NULL) {
        return TCL_ERROR;
    }
    bigip_error *error = NULL;
    return bigip_driver_set_tmui(driver->pointer, tmui->pointer, &error) == BIGIP_SUCCEEDED
               ? TCL_OK
               : fail(interp, state, error);
}

/* driver_asm driver connection and driver_shell driver connection. */
static int
carrier_option(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[],
               bigip_result (*set)(bigip_driver *, const bigip_connection *, bigip_error **))
{
    Handle *driver = get_handle(interp, state, objv[0], DRIVER);
    Handle *carrier = driver == NULL ? NULL : get_handle(interp, state, objv[1], CONNECTION);
    if (carrier == NULL) {
        return TCL_ERROR;
    }
    bigip_error *error = NULL;
    return set(driver->pointer, carrier->pointer, &error) == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

int
cmd_driver_asm(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return carrier_option(interp, state, objv, bigip_driver_set_asm);
}

int
cmd_driver_shell(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    return carrier_option(interp, state, objv, bigip_driver_set_shell);
}

int
add_drivers(Tcl_Interp *interp, State *state, bigip_drivers *drivers, const char *authority, Tcl_Obj *value)
{
    Tcl_Obj **items;
    Tcl_Size count;
    if (Tcl_ListObjGetElements(interp, value, &count, &items) != TCL_OK) {
        return TCL_ERROR;
    }
    for (Tcl_Size i = 0; i < count; ++i) {
        Handle *driver = get_handle(interp, state, items[i], DRIVER);
        if (driver == NULL) {
            return TCL_ERROR;
        }
        bigip_error *error = NULL;
        if (bigip_drivers_add(drivers, authority, driver->pointer, &error) != BIGIP_SUCCEEDED) {
            return fail(interp, state, error);
        }
    }
    return TCL_OK;
}


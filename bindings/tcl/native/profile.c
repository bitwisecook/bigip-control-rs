/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The profiles of an open: a fixture, tmsh, a driver of the program, an ordered profile or an archive. */

#include "internal.h"

#define PROFILE_USAGE "a profile is {fixture device}, {tmsh device}, {rest command ?verifies?}, " \
    "{ordered profile ?profile ...?} or {archive name bytes}"

/* Makes the profile value of {fixture device}, {tmsh device}, {rest command ?verifies?} or
 * {ordered profile ?profile ...?}. The caller frees it. */
static int
profile_in(Tcl_Interp *interp, State *state, Tcl_Obj *value, bigip_profile **profile, int depth)
{
    Tcl_Obj **parts;
    Tcl_Size count;
    if (Tcl_ListObjGetElements(interp, value, &count, &parts) != TCL_OK) {
        return TCL_ERROR;
    }
    const char *kind = count > 0 ? Tcl_GetString(parts[0]) : "";
    bigip_error *error = NULL;
    bigip_result result;
    if ((strcmp(kind, "fixture") == 0 || strcmp(kind, "tmsh") == 0) && count == 2) {
        Handle *fixture = get_handle(interp, state, parts[1], FIXTURE);
        if (fixture == NULL) {
            return TCL_ERROR;
        }
        result = kind[0] == 'f' ? bigip_profile_fixture(fixture->pointer, profile, &error)
                                : bigip_profile_fixture_tmsh(fixture->pointer, profile, &error);
    } else if (strcmp(kind, "rest") == 0 && (count == 2 || count == 3)) {
        int verifies = 0;
        if (count == 3 && Tcl_GetBooleanFromObj(interp, parts[2], &verifies) != TCL_OK) {
            return TCL_ERROR;
        }
        Callback *callback = new_callback(interp, parts[1]);
        char *message = NULL;
        const bigip_rest_driver *driver = bigip_rest_driver_new(send_request, callback, free_callback, &message);
        if (driver == NULL) {
            free_callback(callback);
            bigip_parse_error_free(message);
            return refuse(interp, "internal", "bigip.tcl.driver", "the library cannot make the driver");
        }
        bigip_rest_driver_set_verifies_tls(driver, verifies != 0);
        result = bigip_profile_driver(driver, profile, &error);
        bigip_rest_driver_free(driver);
    } else if (strcmp(kind, "ordered") == 0 && count > 1 && depth < 16) {
        /* The parts in this order. Each part stays ours, so it is freed after. */
        bigip_profile **inner = (bigip_profile **) Tcl_Alloc((size_t) (count - 1) * sizeof(bigip_profile *));
        Tcl_Size made = 0;
        int status = TCL_OK;
        for (; made < count - 1 && status == TCL_OK; ++made) {
            inner[made] = NULL;
            status = profile_in(interp, state, parts[made + 1], &inner[made], depth + 1);
        }
        result = BIGIP_SUCCEEDED;
        if (status == TCL_OK) {
            result = bigip_profile_ordered((const bigip_profile *const *) inner, (size_t) made, profile, &error);
        }
        for (Tcl_Size i = 0; i < made; ++i) {
            bigip_profile_free(inner[i]);
        }
        Tcl_Free((char *) inner);
        if (status != TCL_OK) {
            return status;
        }
    } else {
        return invalid(interp, PROFILE_USAGE);
    }
    return result == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

int
add_profile(Tcl_Interp *interp, State *state, bigip_profiles *profiles, const char *authority, Tcl_Obj *value)
{
    Tcl_Obj **parts;
    Tcl_Size count;
    if (Tcl_ListObjGetElements(interp, value, &count, &parts) != TCL_OK) {
        return TCL_ERROR;
    }
    bigip_error *error = NULL;
    bigip_result result;
    if (count == 3 && strcmp(Tcl_GetString(parts[0]), "archive") == 0) {
        Tcl_Size length;
        const unsigned char *data = bytes_of(parts[2], &length);
        if (data == NULL) {
            return invalid(interp, "the content of an archive is bytes");
        }
        Arena arena = {0};
        bigip_bytes content = {length > 0 ? data : NULL, (size_t) length};
        result = bigip_profiles_add_archive(profiles, authority, arena_text(&arena, state, parts[1]), content, &error);
        arena_free(&arena);
    } else {
        bigip_profile *profile = NULL;
        if (profile_in(interp, state, value, &profile, 0) != TCL_OK) {
            return TCL_ERROR;
        }
        result = bigip_profiles_add(profiles, authority, profile, &error);
        bigip_profile_free(profile);
    }
    return result == BIGIP_SUCCEEDED ? TCL_OK : fail(interp, state, error);
}

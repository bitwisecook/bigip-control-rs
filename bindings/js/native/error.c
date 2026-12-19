/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The errors of the records of the library.
 */

/* The fields of the error of one record of the library, or null if the text is not a record. */
static napi_value error_from_record(napi_env env, napi_callback_info info) {
    ARGS(1)
    arena texts = {0};
    const char *record = text_arg(env, args[0], &texts);
    if (record == NULL) return NULL;
    bigip_error *error = bigip_error_from_record(record);
    arena_free(&texts);
    napi_value value = error_value(env, error);
    bigip_error_free(error);
    return value;
}

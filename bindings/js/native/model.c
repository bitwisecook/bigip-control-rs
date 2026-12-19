/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The interface of the generated classes of the model.
 */

/* interfaceModule(module) gives the JSON text of the interface of one module of the catalogue, with the names of
 * JavaScript. model/_kinds.mjs builds the generated classes from it. */
static napi_value interface_module(napi_env env, napi_callback_info info) {
    ARGS(1)
    arena texts = {0};
    const char *module = text_arg(env, args[0], &texts);
    if (module == NULL) return NULL;
    char *json = NULL;
    bigip_error *error = NULL;
    const bigip_result result = bigip_interface_module("js", module, &json, &error);
    arena_free(&texts);
    if (result != BIGIP_SUCCEEDED) return failed(env, error);
    napi_value value = string_or_null(env, json);
    bigip_text_free(json);
    return pair(env, NULL, value);
}

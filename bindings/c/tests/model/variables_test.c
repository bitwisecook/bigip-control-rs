// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The typed values of database variables. Give it fixtures/variables/backup.ucs.

#include "archive.h"
#include "c/bigip/model/sys.h"

#include <stdio.h>

static bigip_sys_db named(const bigip_view *view, const char *name) {
    bigip_sys_db found;
    assert(bigip_sys_db_find(view, name, &found, NULL) == BIGIP_GOT_VALUE);
    return found;
}

static void each_value_and_default_has_its_own_type(const bigip_view *view) {
    static const struct {
        const char *name;
        bigip_variable_type value, initial;
        const char *text;
    } cases[] = {{"lab.switch", BIGIP_VARIABLE_FLAG, BIGIP_VARIABLE_FLAG, "enable"},
                 {"lab.color", BIGIP_VARIABLE_WORD, BIGIP_VARIABLE_WORD, "green"},
                 {"lab.count", BIGIP_VARIABLE_OUTSIDE, BIGIP_VARIABLE_NUMBER, "17"},
                 {"lab.large", BIGIP_VARIABLE_NUMBER, BIGIP_VARIABLE_LARGE_NUMBER, "7"},
                 {"lab.address", BIGIP_VARIABLE_ADDRESS, BIGIP_VARIABLE_UNSET, "192.0.2.1%2"}};
    for (size_t i = 0; i < sizeof cases / sizeof *cases; ++i) {
        const bigip_sys_db variable = named(view, cases[i].name);
        bigip_variable *found = NULL;
        assert(bigip_sys_db_get_typed_value(variable, &found, NULL) == BIGIP_SUCCEEDED);
        assert(bigip_variable_get(found)->type == cases[i].value);
        assert(strcmp(bigip_variable_get(found)->text, cases[i].text) == 0);
        bigip_variable_free(found);
        assert(bigip_sys_db_get_typed_default(variable, &found, NULL) == BIGIP_SUCCEEDED);
        assert(bigip_variable_get(found)->type == cases[i].initial);
        bigip_variable_free(found);
    }
}

static void a_secret_has_a_range_and_no_value(const bigip_view *view) {
    const bigip_sys_db secret = named(view, "lab.password");
    bigip_variable *found = NULL;
    bigip_error *error = NULL;
    assert(bigip_sys_db_get_typed_value(secret, &found, &error) != BIGIP_SUCCEEDED && !found);
    assert(strstr(bigip_error_message(error), "hunter2") == NULL);
    bigip_error_free(error);
    assert(bigip_sys_db_get_permits(secret, &found, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_variable_permits(found)->type == BIGIP_RANGE_TEXT);
    bigip_variable_free(found);
}

int main(int argc, char **argv) {
    assert(argc == 2);
    static const char *const kinds[] = {BIGIP_SYS_DB_KIND};
    const bigip_load_options options = {.kinds = kinds, .kind_count = 1};
    bigip_device *device = open_backup(argv[1], "ucs");
    bigip_view *view = NULL;
    assert(bigip_device_load(device, &options, &view, NULL) == BIGIP_SUCCEEDED);
    each_value_and_default_has_its_own_type(view);
    a_secret_has_a_range_and_no_value(view);
    bigip_view_free(view);
    bigip_device_free(device);
    puts("the C variables tests passed");
    return 0;
}

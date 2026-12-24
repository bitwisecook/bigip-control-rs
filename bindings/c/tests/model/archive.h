// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Opens an archive as a device, for the tests of the model.

#ifndef BIGIP_TEST_ARCHIVE_H
#define BIGIP_TEST_ARCHIVE_H

#include "c/bigip.h"

#undef NDEBUG
#include <assert.h>
#include <string.h>

static inline bigip_device *open_backup(const char *path, const char *format) {
    bigip_connection *file = NULL;
    bigip_driver *driver = NULL;
    bigip_adaptor *adaptor = NULL;
    bigip_device *device = NULL;
    assert(bigip_connection_file(path, &file, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_archive_with_options(file, format, NULL, &driver, NULL) == BIGIP_SUCCEEDED);
    bigip_drivers *drivers = bigip_drivers_new();
    assert(bigip_drivers_add(drivers, "backup", driver, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_adaptor_open(drivers, NULL, NULL, &adaptor, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_adaptor_device(adaptor, "backup", &device, NULL) == BIGIP_SUCCEEDED);
    bigip_adaptor_free(adaptor);
    bigip_drivers_free(drivers);
    bigip_driver_free(driver);
    bigip_connection_free(file);
    return device;
}

// Takes the error of a call, and tells if it has the code.
static inline bool failed_with(bigip_error *error, const char *code) {
    const bool same = error != NULL && strcmp(bigip_error_code(error), code) == 0;
    bigip_error_free(error);
    return same;
}

#endif

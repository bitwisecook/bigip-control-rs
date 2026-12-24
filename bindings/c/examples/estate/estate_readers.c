// SPDX-License-Identifier: MIT

// Compare the plan of an application with the configuration of a device, and show the steps.
//
// The program reads an SCF file in place of the device. It does not connect to a device.
//
//   ./estate_readers manifest.json snapshot.scf east

#include "../connect.h"

static uint8_t *read_manifest(const char *path, size_t *size) {
    FILE *source = fopen(path, "rb");
    if (!source) stop("cannot open manifest");
    if (fseek(source, 0, SEEK_END) != 0) stop("cannot size manifest");
    const long length = ftell(source);
    if (length <= 0 || (uintmax_t)length > SIZE_MAX) stop("invalid manifest size");
    rewind(source);
    *size = (size_t)length;
    uint8_t *data = malloc(*size);
    if (!data) stop("cannot allocate manifest");
    if (fread(data, 1, *size, source) != *size) stop("cannot read manifest");
    fclose(source);
    return data;
}

static void text(bigip_bytes bytes) {
    if (bytes.length) fwrite(bytes.data, 1, bytes.length, stdout);
}

static void print_object(bigip_plan_object id) {
    text(id.authority);
    fputc(' ', stdout);
    text(id.name);
}

int main(int argc, char **argv) {
    if (argc != 3 && argc != 4) stop("usage: estate-readers MANIFEST.json SNAPSHOT.scf [AUTHORITY]");
    // Read the manifest. It has the objects that the application needs on each device.
    const char *authority = argc == 4 ? argv[3] : "east";
    size_t size;
    uint8_t *manifest = read_manifest(argv[1], &size);
    // Open the file as the device with the name from the manifest.
    bigip_error *error = NULL;
    bigip_connection *connection = NULL;
    bigip_driver *snapshot = NULL;
    check(bigip_connection_file(argv[2], &connection, &error), &error);
    check(bigip_driver_archive_with_options(connection, "scf", NULL, &snapshot, &error), &error);
    bigip_connection_free(connection);
    bigip_drivers *drivers = bigip_drivers_new();
    check(bigip_drivers_add(drivers, authority, snapshot, &error), &error);
    bigip_driver_free(snapshot);
    // Read the objects of the plan, and compare them with the manifest.
    bigip_estate_preview *preview = NULL;
    check(bigip_drivers_preview(drivers, NULL, (bigip_bytes){manifest, size}, NULL, &preview, &error), &error);
    bigip_drivers_free(drivers);
    free(manifest);

    // Show what each object needs: a new object, a change, or nothing.
    size_t count;
    if (!bigip_fixture_preview_count(preview, &count)) stop("cannot read preview steps");
    const char *actions[] = {"invalid", "create", "update", "already_satisfied", "blocked"};
    for (size_t index = 0; index < count; ++index) {
        bigip_preview_step step;
        if (!bigip_fixture_preview_at(preview, index, &step)) stop("cannot read preview step");
        printf("preview %s ", actions[step.action]);
        print_object(step.object);
        fputc('\n', stdout);
    }
    // A diagnostic tells why the library cannot plan an object.
    if (!bigip_estate_preview_diagnostic_count(preview, &count)) stop("cannot read diagnostics");
    for (size_t index = 0; index < count; ++index) {
        bigip_preview_diagnostic diagnostic;
        if (!bigip_estate_preview_diagnostic_at(preview, index, &diagnostic)) stop("cannot read diagnostic");
        fputs("diagnostic ", stdout);
        print_object(diagnostic.object);
        fputs(": ", stdout);
        text(diagnostic.message);
        fputc('\n', stdout);
    }
    bigip_fixture_preview_free(preview);
}

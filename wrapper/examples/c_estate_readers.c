// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void check(bool success, const char *reason) {
    if (!success) {
        fprintf(stderr, "%s\n", reason);
        exit(EXIT_FAILURE);
    }
}

static void fail(char *error) {
    fprintf(stderr, "%s\n", error ? error : "cannot preview estate");
    bigip_parse_error_free(error);
    exit(EXIT_FAILURE);
}

static uint8_t *read_manifest(const char *path, size_t *size) {
    FILE *source = fopen(path, "rb");
    check(source != NULL, "cannot open manifest");
    check(fseek(source, 0, SEEK_END) == 0, "cannot size manifest");
    const long length = ftell(source);
    check(length > 0 && (uintmax_t)length <= SIZE_MAX, "invalid manifest size");
    rewind(source);
    *size = (size_t)length;
    uint8_t *data = malloc(*size);
    check(data != NULL, "cannot allocate manifest");
    check(fread(data, 1, *size, source) == *size, "cannot read manifest");
    fclose(source);
    return data;
}

static void text(bigip_bytes bytes) {
    if (bytes.length) fwrite(bytes.data, 1, bytes.length, stdout);
}

static void object(bigip_plan_object id) {
    text(id.authority);
    fputc(' ', stdout);
    text(id.name);
}

int main(int argc, char **argv) {
    check(argc == 3 || argc == 4, "usage: estate-readers MANIFEST.json SNAPSHOT.scf [AUTHORITY]");
    const char *authority = argc == 4 ? argv[3] : "east";
    size_t size;
    uint8_t *manifest = read_manifest(argv[1], &size);
    char *error = NULL;
    const bigip_archive *snapshot = bigip_archive_open(argv[2], BIGIP_ARCHIVE_SCF, NULL, &error);
    if (!snapshot) {
        free(manifest);
        fail(error);
    }
    const bigip_estate_reader reader = {{(const uint8_t *)authority, strlen(authority)}, NULL, snapshot};
    const bigip_estate_preview *preview = bigip_estate_preview_readers(
        (bigip_bytes){manifest, size}, &reader, 1, &error);
    bigip_archive_free(snapshot);
    free(manifest);
    if (!preview) fail(error);

    size_t count;
    check(bigip_fixture_preview_count(preview, &count), "cannot read preview steps");
    const char *actions[] = {"invalid", "create", "update", "already_satisfied", "blocked"};
    for (size_t index = 0; index < count; ++index) {
        bigip_preview_step step;
        check(bigip_fixture_preview_at(preview, index, &step), "cannot read preview step");
        printf("preview %s ", actions[step.action]);
        object(step.object);
        fputc('\n', stdout);
    }
    check(bigip_estate_preview_diagnostic_count(preview, &count), "cannot read diagnostics");
    for (size_t index = 0; index < count; ++index) {
        bigip_preview_diagnostic diagnostic;
        check(bigip_estate_preview_diagnostic_at(preview, index, &diagnostic), "cannot read diagnostic");
        fputs("diagnostic ", stdout);
        object(diagnostic.object);
        fputs(": ", stdout);
        text(diagnostic.message);
        fputc('\n', stdout);
    }
    bigip_fixture_preview_free(preview);
}

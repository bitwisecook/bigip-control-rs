// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include <c/bigip.h>

#include <assert.h>
#include <string.h>

static bigip_view *load(const char *path, const char *format) {
    bigip_connection *connection = NULL;
    bigip_driver *driver = NULL;
    assert(bigip_connection_file(path, &connection, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_archive_with_options(connection, format, NULL, &driver, NULL) == BIGIP_SUCCEEDED);
    bigip_connection_free(connection);
    bigip_drivers *drivers = bigip_drivers_new();
    assert(bigip_drivers_add(drivers, "archive", driver, NULL) == BIGIP_SUCCEEDED);
    bigip_driver_free(driver);
    bigip_adaptor *adaptor = NULL;
    assert(bigip_adaptor_open(drivers, NULL, NULL, &adaptor, NULL) == BIGIP_SUCCEEDED);
    bigip_drivers_free(drivers);
    bigip_device *device = NULL;
    assert(bigip_adaptor_device(adaptor, "archive", &device, NULL) == BIGIP_SUCCEEDED);
    const char *kinds[] = {
        "sys/file/ssl-cert", "ltm/profile/client-ssl", "ltm/profile/server-ssl",
        "ltm/cipher/group", "ltm/cipher/rule",
    };
    bigip_load_options options = {.kinds = kinds, .kind_count = sizeof kinds / sizeof kinds[0]};
    bigip_view *view = NULL;
    assert(bigip_device_load(device, &options, &view, NULL) == BIGIP_SUCCEEDED);
    bigip_device_free(device);
    bigip_adaptor_free(adaptor);
    return view;
}

static void certificates(const char *archive, const char *saved) {
    bigip_view *view = load(archive, "ucs");
    bigip_certificate_findings *report = NULL;
    assert(bigip_view_certificate_findings(view, &report, NULL) == BIGIP_SUCCEEDED);
    bigip_view_free(view);
    assert(bigip_certificate_findings_count(report) == 4);
    assert(bigip_certificate_findings_unread_count(report) == 0);
    bigip_certificate_finding row;
    assert(bigip_certificate_findings_at(report, 1, &row));
    assert(strcmp(row.path, "/Common/www.crt") == 0 && row.position == 1);
    assert(strcmp(row.subject, "CN=www.example.test,O=Example,C=AU") == 0);
    assert(row.issuer && strstr(row.issuer, "Example Issuing CA") != NULL);
    assert(row.expires.seconds == 1804895999 && row.expires.nanoseconds == 0);
    assert(strcmp(row.key_algorithm, "ec") == 0 && row.key_bits == 256);
    assert(strcmp(row.key_curve, "prime256v1") == 0);
    assert(bigip_certificate_findings_at(report, 2, &row));
    assert(strcmp(row.path, "/Common/www.crt") == 0 && row.position == 2);
    assert(strcmp(row.key_algorithm, "rsa") == 0 && row.key_bits == 3072 && row.key_curve == NULL);
    assert(!bigip_certificate_findings_at(report, 4, &row));
    bigip_certificate_findings_free(report);

    view = load(saved, "scf");
    assert(bigip_view_certificate_findings(view, &report, NULL) == BIGIP_SUCCEEDED);
    bigip_view_free(view);
    assert(bigip_certificate_findings_count(report) == 0);
    assert(bigip_certificate_findings_unread_count(report) == 3);
    bigip_certificate_unread unread;
    assert(bigip_certificate_findings_unread_at(report, 1, &unread));
    assert(strcmp(unread.path, "/Common/www.crt") == 0 && unread.reason && *unread.reason);
    bigip_certificate_findings_free(report);
}

static void profiles(const char *saved) {
    bigip_view *view = load(saved, "scf");
    bigip_ssl_profile_findings *report = NULL;
    assert(bigip_view_ssl_profile_findings(view, &report, NULL) == BIGIP_SUCCEEDED);
    bigip_view_free(view);
    assert(bigip_ssl_profile_findings_count(report) == 5);
    bigip_ssl_profile_finding row;
    assert(bigip_ssl_profile_findings_at(report, 0, &row));
    assert(strcmp(row.path, "/Shop/legacy") == 0 && row.side == BIGIP_SSL_CLIENTSIDE);
    assert(row.cipher_kind == BIGIP_SSL_CIPHER_SUITES && strcmp(row.ciphers, "ECDHE:!RC4") == 0);
    assert(bigip_ssl_profile_findings_at(report, 1, &row));
    assert(strcmp(row.path, "/Shop/pqc") == 0 && row.cipher_kind == BIGIP_SSL_CIPHER_GROUP);
    assert(strcmp(row.ciphers, "/Common/pqc") == 0 && row.post_quantum_known && row.post_quantum_count == 1);
    assert(strcmp(bigip_ssl_profile_findings_group(report, 1, 0), "X25519MLKEM768") == 0);
    assert(bigip_ssl_profile_findings_group(report, 1, 1) == NULL);
    assert(bigip_ssl_profile_findings_at(report, 2, &row));
    assert(strcmp(row.ciphers, "/Common/pqc") == 0 && row.post_quantum_known && row.post_quantum_count == 0);
    assert(bigip_ssl_profile_findings_at(report, 3, &row));
    assert(row.cipher_kind == BIGIP_SSL_CIPHERS_UNKNOWN && row.ciphers == NULL && !row.post_quantum_known);
    assert(bigip_ssl_profile_findings_at(report, 4, &row));
    assert(row.side == BIGIP_SSL_SERVERSIDE && strcmp(row.ciphers, "/Common/f5-default") == 0);
    bigip_ssl_profile_findings_free(report);
}

int main(int argc, char **argv) {
    assert(argc == 3);
    certificates(argv[1], argv[2]);
    profiles(argv[2]);
    return 0;
}

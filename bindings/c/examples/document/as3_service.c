// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show the pool and the certificates of each HTTPS service in an AS3 declaration.
//
// The program reads a file. It does not connect to a device, and it changes nothing.
//
//   ./as3_service declaration.json

#include "../connect.h"
#include "c/bigip/document/as3.h"

static void print_certificates(bigip_as3_service_https service) {
    bigip_error *error = NULL;

    // Follow the link to the TLS server, which is the client SSL profile of the service.
    // The getter gives no block if the service uses a profile that is already on the device.
    bigip_as3_tls_server tls;
    if (!got(bigip_as3_service_https_get_server_tls(service, &tls, &error), &error)) return;

    // Follow the link of each entry to its certificate. The private key is in the same block.
    bigip_as3_tls_server_certificates entry;
    for (size_t at = 0; got(bigip_as3_tls_server_next_certificates(tls, &at, &entry, &error), &error);) {
        bigip_as3_certificate certificate;
        if (got(bigip_as3_tls_server_certificates_get_certificate(entry, &certificate, &error), &error)) {
            const bool has_key = bigip_document_object_has(certificate.object, "privateKey");
            printf("  certificate %s, %s\n", bigip_document_object_path(certificate.object),
                   has_key ? "with its key" : "without a key");
        }
    }
}

int main(int argc, char **argv) {
    if (argc != 2) stop("usage: as3_service DECLARATION");

    // Read the declaration. The library finds each block, each default and each link.
    char *json = read_text(argv[1]);
    bigip_document *document = NULL;
    bigip_error *error = NULL;
    check(bigip_as3_parse(json, &document, &error), &error);
    free(json);

    // Show what does not follow the types of AS3. The program continues, because a warning
    // can be correct for another version of AS3.
    for (size_t i = 0; i < bigip_document_finding_count(document); i++) {
        printf("%s\n", bigip_document_finding_at(document, i)->text);
    }

    // Take each HTTPS service, in each application of each tenant.
    bigip_as3_service_https service;
    for (size_t at = 0; bigip_as3_service_https_next(document, &at, &service) == BIGIP_GOT_VALUE;) {
        // The declaration does not have to give the port. Its default is then 443.
        const bigip_document_value *port = NULL;
        if (got(bigip_as3_service_https_get_virtual_port(service, &port, &error), &error)) {
            printf("%s, port %s\n", bigip_document_object_path(service.object), port->text);
        }

        // Follow the link to the pool, and show its load balancing mode.
        bigip_as3_pool pool;
        const char *mode = "-";
        if (got(bigip_as3_service_https_get_pool(service, &pool, &error), &error)) {
            got(bigip_as3_pool_get_load_balancing_mode_text(pool, &mode, &error), &error);
            printf("  pool %s, %s\n", bigip_document_object_path(pool.object), mode);
        }

        print_certificates(service);
    }

    // The document lends every value and every path, so free it last.
    bigip_document_free(document);
    return 0;
}

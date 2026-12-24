// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show the certificate and the key of each client SSL profile of a virtual server.
//
// The program reads a UCS archive. It does not connect to a device, and it changes nothing.
//
//   ./certificate_path backup.ucs /Shop/checkout

#include "../connect.h"
#include "c/bigip/model/ltm.h"
#include "c/bigip/model/sys.h"

static void print_pair(bigip_ltm_profile_client_ssl_cert_key_chain entry) {
    bigip_error *error = NULL;

    // Follow the links to the certificate and to the key.
    bigip_sys_file_ssl_cert certificate;
    bigip_sys_file_ssl_key key;
    if (!got(bigip_ltm_profile_client_ssl_cert_key_chain_get_cert(entry, &certificate, &error), &error) ||
        !got(bigip_ltm_profile_client_ssl_cert_key_chain_get_key(entry, &key, &error), &error)) {
        return;
    }

    // Show the serial number. The library reads it from the certificate file.
    const char *serial_number = "-";
    got(bigip_sys_file_ssl_cert_get_serial_number(certificate, &serial_number, &error), &error);
    printf("certificate %s %s\n", bigip_object_name(certificate.object), serial_number);

    // Compare the public key of the certificate with the public key of the key.
    // A key with a passphrase gives an error, because the archive does not show its public key.
    bool matches;
    if (bigip_sys_file_ssl_cert_matches(certificate, key, &matches, &error) == BIGIP_SUCCEEDED) {
        puts(matches ? "the pair matches" : "the pair does not match");
    } else {
        printf("no answer: %s\n", bigip_error_code(error));
        bigip_error_free(error);
    }
}

int main(int argc, char **argv) {
    if (argc != 3) stop("usage: certificate_path ARCHIVE VIRTUAL_SERVER");

    // Open the archive as a device. A live device uses the same steps after this one.
    bigip_device *device = open_device(open_archive("ucs", argv[1]));

    // Load the virtual servers and all the objects on the two paths.
    // This is the only step that reads. The steps after it use the view.
    static const char *const kinds[] = {BIGIP_LTM_VIRTUAL_KIND};
    static const char *const follow[] = {"profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"};
    const bigip_load_options options = {.kinds = kinds, .kind_count = 1, .follow = follow, .follow_count = 2};
    bigip_view *view = NULL;
    bigip_error *error = NULL;
    check(bigip_device_load(device, &options, &view, &error), &error);

    // Find the virtual server in the view.
    bigip_ltm_virtual server;
    if (!got(bigip_ltm_virtual_find(view, argv[2], &server, &error), &error)) {
        stop("The archive does not have the virtual server");
    }

    // A virtual server can have many profiles, for example TCP and HTTP.
    // Use only the client SSL profiles, because they hold the certificates for clients.
    bigip_object any;
    for (size_t i = 0; got(bigip_ltm_virtual_next_profiles(server, BIGIP_LTM_PROFILE_CLIENT_SSL_KIND, &i, &any,
                                                           &error), &error);) {
        bigip_ltm_profile_client_ssl profile;
        if (!bigip_ltm_profile_client_ssl_of(any, &profile)) continue;

        // A profile can have more than one pair, for example one for RSA and one for ECDSA.
        bigip_ltm_profile_client_ssl_cert_key_chain entry;
        for (size_t j = 0; got(bigip_ltm_profile_client_ssl_next_cert_key_chain(profile, &j, &entry, &error), &error);) {
            print_pair(entry);
        }
    }

    // Everything above came from the view, so free the view last.
    bigip_view_free(view);
    bigip_device_free(device);
    return EXIT_SUCCESS;
}

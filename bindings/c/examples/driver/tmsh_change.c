// SPDX-License-Identifier: MIT

// Read the description of a pool with tmsh, change it, and read it again.
//
// The program changes the running configuration of the device, and does not save it. Set BIGIP_HOST,
// BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS. To use iControl REST in place of SSH, set
// BIGIP_TMSH_TRANSPORT=rest.
//
//   ./tmsh_change /Common/web "Web service"

#include "../connect.h"

static bool equals(bigip_bytes text, const char *expected) {
    return text.length == strlen(expected) && memcmp(text.data, expected, text.length) == 0;
}

// Shows the description of the pool, if it has one.
static bigip_result show(const bigip_driver *driver, const bigip_providers *providers, const char *pool,
                         bigip_error **error) {
    const bigip_tmsh_query query = {.action = BIGIP_TMSH_LIST, .component = "ltm pool", .name = pool};
    bigip_tmsh_output *output = NULL;
    const bigip_result result = bigip_driver_tmsh_read(driver, providers, &query, NULL, &output, error);
    bigip_tmsh_setting setting;
    for (size_t i = 0; bigip_tmsh_output_setting(output, 0, i, &setting); ++i) {
        if (equals(setting.name, "description")) {
            printf("%s has description %.*s\n", pool, (int)setting.value.length, (const char *)setting.value.data);
        }
    }
    bigip_tmsh_output_free(output);
    return result;
}

// Changes the description. The library puts quotes around a text where tmsh needs them.
static bigip_result change(const bigip_driver *driver, const bigip_providers *providers, const char *pool,
                           const char *description, bigip_error **error) {
    const bigip_tmsh_argument arguments[] = {
        {.kind = BIGIP_TMSH_WORD, .word = "description"}, {.kind = BIGIP_TMSH_WORD, .word = description},
    };
    const bigip_tmsh_command command = {
        .verb = BIGIP_TMSH_MODIFY, .component = "ltm pool", .name = pool, .arguments = arguments, .argument_count = 2,
    };
    // Validate the change first. The device finds the errors, and changes nothing.
    if (bigip_driver_tmsh_transaction(driver, providers, &command, 1, BIGIP_TMSH_VALIDATE, 0, NULL, error) !=
        BIGIP_SUCCEEDED) {
        return BIGIP_FAILED;
    }
    // Send the change to the running configuration.
    return bigip_driver_tmsh_run(driver, providers, &command, 0, NULL, NULL, error);
}

int main(int argc, char **argv) {
    if (argc != 3) stop("usage: tmsh_change POOL DESCRIPTION");
    const char *pool = argv[1];
    // Open tmsh on the device.
    bigip_driver *driver = open_tmsh(setting("BIGIP_TMSH_TRANSPORT", "ssh"));
    bigip_providers *providers = open_providers();
    bigip_error *error = NULL;
    // Show the description, change the pool, and show the new description.
    const bool is_changed = show(driver, providers, pool, &error) == BIGIP_SUCCEEDED &&
                            change(driver, providers, pool, argv[2], &error) == BIGIP_SUCCEEDED &&
                            show(driver, providers, pool, &error) == BIGIP_SUCCEEDED;
    // The delivery tells how far the change came, for example "not-sent".
    if (!is_changed) fprintf(stderr, "%s: %s\n", bigip_error_delivery(error), bigip_error_message(error));
    bigip_error_free(error);
    bigip_providers_free(providers);
    bigip_driver_free(driver);
    return is_changed ? EXIT_SUCCESS : EXIT_FAILURE;
}

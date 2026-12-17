// SPDX-License-Identifier: MIT

#include "c/bigip.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void print_text(bigip_bytes text) {
    if (text.length != 0) fwrite(text.data, 1, text.length, stdout);
}

static void print_member(bigip_declared_member member) {
    print_text(member.kind);
    putchar(' ');
    print_text(member.name);
}

static const char *code(bigip_read_status status) {
    switch (status) {
    case BIGIP_READ_DENIED: return "denied";
    case BIGIP_READ_UNAUTHENTICATED: return "unauthenticated";
    case BIGIP_READ_WRONG_DEVICE: return "wrong_device";
    case BIGIP_READ_BLOCKED: return "deployment_blocked";
    default: return "driver_error";
    }
}

static int fail(bigip_read_status status, char *error) {
    fprintf(stderr, "%s: %s\n", code(status), error ? error : "The request failed");
    bigip_parse_error_free(error);
    return EXIT_FAILURE;
}

static const bigip_declared_plan *plan_shop(const char *application, char **error) {
    const bigip_declared_resource before = {"tm:ltm:pool",
        "{\"name\": \"web\", \"description\": \"before\", \"members\": [{\"name\": \"192.0.2.10:80\"}]}", NULL};
    const bigip_declared_resource after = {"tm:ltm:pool",
        "{\"name\": \"web\", \"description\": \"after\", \"members\": [{\"name\": \"192.0.2.10:80\"}]}", NULL};
    const bigip_declaration previous = {application, &before, 1, NULL};
    const bigip_declaration desired = {application, &after, 1, NULL};
    return bigip_declared_plan_new(&previous, &desired, error, NULL);
}

static int apply(const bigip_rest_options *options, const bigip_declared_plan *plan) {
    char *error = NULL;
    bigip_read_status status;
    const bigip_declared_result *result = bigip_apply_declared(options, plan, true, &status, &error, NULL);
    if (!result) return fail(status, error);
    bigip_declared_result_view view;
    if (bigip_declared_result_info(result, &view)) {
        print_text(view.application);
        printf(" %u\n", (unsigned int)view.action);
    }
    bigip_declared_result_free(result);
    return EXIT_SUCCESS;
}

static int print_applications(const bigip_session *session) {
    char *error = NULL;
    bigip_read_status status;
    const bigip_declared_list *list = bigip_session_declared_applications(session, &status, &error);
    if (!list) return fail(status, error);
    bigip_declared_list_view view;
    if (bigip_declared_list_info(list, &view)) {
        print_text(view.device.member);
        putchar(' ');
        print_text(view.device.version);
        putchar(' ');
        print_text(view.device.build);
        putchar('\n');
    }
    bigip_bytes path;
    for (size_t i = 0; bigip_declared_list_path(list, i, &path); ++i) {
        print_text(path);
        putchar('\n');
    }
    bigip_declared_list_free(list);
    return EXIT_SUCCESS;
}

static int print_objects(const bigip_session *session, const char *application) {
    char *error = NULL;
    bigip_read_status status;
    const bigip_declared_read *read =
        bigip_session_declared_application(session, application, &status, &error);
    if (!read) return fail(status, error);
    bigip_declared_object object;
    for (size_t i = 0; bigip_declared_read_resource(read, i, &object); ++i) {
        print_text(object.kind);
        putchar(' ');
        print_text(object.path);
        putchar('\n');
    }
    bigip_declared_read_free(read);
    return EXIT_SUCCESS;
}

static int print_check(const bigip_session *session, const bigip_declared_plan *plan) {
    bigip_declared_change change;
    for (size_t i = 0; bigip_declared_plan_change(plan, i, &change); ++i) {
        print_member(change.resource);
        bigip_bytes property;
        for (size_t j = 0; bigip_declared_plan_property(plan, i, j, &property); ++j) {
            putchar(' ');
            print_text(property);
        }
        putchar('\n');
    }
    char *error = NULL;
    bigip_read_status status;
    const bigip_declared_check *check = bigip_session_check_declared(session, plan, &status, &error);
    if (!check) return fail(status, error);
    bigip_declared_check_view view;
    if (bigip_declared_check_info(check, &view)) printf("ready %s\n", view.ready ? "true" : "false");
    bigip_declared_blocker blocker;
    for (size_t i = 0; bigip_declared_check_blocker(check, i, &blocker); ++i) {
        print_text(blocker.message);
        putchar('\n');
    }
    const bigip_declared_comparison *comparison = bigip_declared_check_comparison(check);
    bigip_declared_unconfirmed doubt;
    for (size_t i = 0; bigip_declared_comparison_unconfirmed(comparison, i, &doubt); ++i) {
        print_member(doubt.resource);
        putchar(' ');
        print_text(doubt.property);
        putchar('\n');
    }
    bigip_declared_check_free(check);
    return EXIT_SUCCESS;
}

int main(int argc, char **argv) {
    const char *host = getenv("BIGIP_HOST");
    const char *username = getenv("BIGIP_USERNAME");
    const char *password = getenv("BIGIP_PASSWORD");
    if (argc < 2 || !host || !username || !password) {
        fputs("supply BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and the path of the application\n", stderr);
        return EXIT_FAILURE;
    }
    const char *port = getenv("BIGIP_REST_PORT");
    const char *insecure = getenv("BIGIP_REST_TEST_INSECURE");
    const bigip_rest_options options = {host, username, password,
        port ? (uint16_t)strtoul(port, NULL, 10) : 443,
        strcmp(host, "127.0.0.1") == 0 && insecure && strcmp(insecure, "1") == 0};
    char *error = NULL;
    const bigip_declared_plan *plan = plan_shop(argv[1], &error);
    if (!plan) return fail(BIGIP_READ_DRIVER_ERROR, error);
    int result;
    if (argc > 2 && strcmp(argv[2], "--apply") == 0) {
        result = apply(&options, plan);
    } else {
        const bigip_session *session = bigip_session_open_rest(&options, &error);
        if (session) {
            result = print_applications(session);
            if (result == EXIT_SUCCESS) result = print_objects(session, argv[1]);
            if (result == EXIT_SUCCESS) result = print_check(session, plan);
            bigip_session_free(session);
        } else {
            result = fail(BIGIP_READ_DRIVER_ERROR, error);
        }
    }
    bigip_declared_plan_free(plan);
    return result;
}

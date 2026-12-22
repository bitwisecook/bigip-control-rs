// SPDX-License-Identifier: MIT

#include "../connect.h"

static void print_text(bigip_bytes text) {
    if (text.length != 0) fwrite(text.data, 1, text.length, stdout);
}

static void print_member(bigip_declared_member member) {
    print_text(member.kind);
    putchar(' ');
    print_text(member.name);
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

static void print_applications(const bigip_driver *driver, const bigip_providers *providers) {
    bigip_error *error = NULL;
    bigip_declared_list *list = NULL;
    check(bigip_driver_declared_applications(driver, providers, NULL, &list, &error), &error);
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
}

static void print_objects(const bigip_driver *driver, const bigip_providers *providers, const char *application) {
    bigip_error *error = NULL;
    bigip_declared_read *read = NULL;
    check(bigip_driver_declared_application(driver, providers, application, NULL, &read, &error), &error);
    bigip_declared_object object;
    for (size_t i = 0; bigip_declared_read_resource(read, i, &object); ++i) {
        print_text(object.kind);
        putchar(' ');
        print_text(object.path);
        putchar('\n');
    }
    bigip_declared_read_free(read);
}

static void print_check(const bigip_driver *driver, const bigip_providers *providers, const bigip_declared_plan *plan) {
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
    bigip_error *error = NULL;
    bigip_declared_check *result = NULL;
    check(bigip_driver_check_declared(driver, providers, plan, NULL, &result, &error), &error);
    bigip_declared_check_view view;
    if (bigip_declared_check_info(result, &view)) printf("ready %s\n", view.ready ? "true" : "false");
    bigip_declared_blocker blocker;
    for (size_t i = 0; bigip_declared_check_blocker(result, i, &blocker); ++i) {
        print_text(blocker.message);
        putchar('\n');
    }
    const bigip_declared_comparison *comparison = bigip_declared_check_comparison(result);
    bigip_declared_unconfirmed doubt;
    for (size_t i = 0; bigip_declared_comparison_unconfirmed(comparison, i, &doubt); ++i) {
        print_member(doubt.resource);
        putchar(' ');
        print_text(doubt.property);
        putchar('\n');
    }
    bigip_declared_check_free(result);
}

int main(int argc, char **argv) {
    if (argc != 2) stop("usage: declared APPLICATION");
    char *problem = NULL;
    const bigip_declared_plan *plan = plan_shop(argv[1], &problem);
    if (!plan) stop(problem ? problem : "Cannot plan the application");
    bigip_driver *driver = open_rest();
    bigip_providers *providers = open_providers();
    print_applications(driver, providers);
    print_objects(driver, providers, argv[1]);
    print_check(driver, providers, plan);
    bigip_providers_free(providers);
    bigip_driver_free(driver);
    bigip_declared_plan_free(plan);
    return EXIT_SUCCESS;
}

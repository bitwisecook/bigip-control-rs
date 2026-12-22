// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "../../bigip.h"

#undef NDEBUG
#include <assert.h>
#include <string.h>

#define COUNT(array) (sizeof(array) / sizeof *(array))
#define WORD(text) {BIGIP_TMSH_WORD, text, NULL}
#define BEGIN {BIGIP_TMSH_BEGIN, NULL, NULL}
#define END {BIGIP_TMSH_END, NULL, NULL}

// A merge sends `load sys config merge from-terminal` as tmsh input, which goes
// to the device in base64. This is the base64 form of its first 33 bytes.
#define MERGE "bG9hZCBzeXMgY29uZmlnIG1lcmdlIGZyb20tdGVybWlu"

static const char VERSION[] =
    "{\"entries\":{\"version\":{\"nestedStats\":{\"entries\":{"
    "\"Version\":{\"description\":\"21.1.0.4\"},\"Build\":{\"description\":\"0.0.3\"}}}}}}";
static const char MACHINE[] = "{\"items\":[{\"selfDevice\":true,\"machineId\":\"lab\"}]}";
static const char DONE[] = "\\n__bigip_shell_status=0\\n";
static const char REFUSED[] = "01020036:3: not found\\n\\n__bigip_shell_status=1\\n";
#define POOL_BODY \
    "[api-status-warning] ltm/pool is deprecated\\nltm pool web {\\n    load-balancing-mode round-robin\\n" \
    "    members none\\n}\\n"
static const char POOL[] = POOL_BODY "\\n__bigip_shell_status=0\\n";

// A device in memory. It keeps the last command, and gives one answer to each.
typedef struct {
    const char *answer;
    char command[4096];
    int commands;
} device;

static bool add_text(bigip_rest_answer *answer, const char *text) {
    return bigip_rest_answer_add_body(answer, text, strlen(text));
}

static bool send_request(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    device *lab = context;
    assert(bigip_rest_answer_set_status(answer, 200));
    if (strcmp(request->target, "/mgmt/tm/sys/version") == 0) return add_text(answer, VERSION);
    if (strcmp(request->target, "/mgmt/tm/cm/device") == 0) return add_text(answer, MACHINE);
    assert(strcmp(request->method, "POST") == 0 && strcmp(request->target, "/mgmt/tm/util/bash") == 0);
    assert(request->body.length < sizeof lab->command);
    memcpy(lab->command, request->body.data, request->body.length);
    lab->command[request->body.length] = '\0';
    ++lab->commands;
    return add_text(answer, "{\"kind\":\"tm:util:bash:runstate\",\"command\":\"run\",\"commandResult\":\"") &&
           add_text(answer, lab->answer) && add_text(answer, "\"}");
}

static bool give_secret(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    (void)context;
    (void)lookup;
    return bigip_secret_answer_set(answer, "sentinel-hunter2", strlen("sentinel-hunter2"));
}

// Checks an error, and how far its change came.
static void check_error(bigip_error **error, const char *expected, const char *delivery) {
    assert(*error && strstr(bigip_error_message(*error), expected));
    assert(strcmp(bigip_error_delivery(*error), delivery) == 0);
    assert(!strstr(bigip_error_record(*error), "hunter2"));
    bigip_error_free(*error);
    *error = NULL;
}

// A tmsh driver on the shell of a REST connection, and the resolver of its providers.
typedef struct {
    const bigip_driver *driver;
    const bigip_providers *providers;
} tmsh;

static bigip_result read_pool(tmsh on, const bigip_tmsh_query *query, bigip_tmsh_output **output,
                              bigip_error **error) {
    return bigip_driver_tmsh_read(on.driver, on.providers, query, NULL, output, error);
}

static bigip_result run(tmsh on, const bigip_tmsh_command *command, double limit, bigip_tmsh_output **output,
                        bigip_error **error) {
    return bigip_driver_tmsh_run(on.driver, on.providers, command, limit, NULL, output, error);
}

static bool equal(bigip_bytes value, const char *expected) {
    return value.length == strlen(expected) && memcmp(value.data, expected, value.length) == 0;
}

static void check_output(const bigip_tmsh_output *output) {
    bigip_tmsh_output_view view;
    assert(output && bigip_tmsh_output_info(output, &view));
    assert(view.warning_count == 1 && view.has_entries && view.entry_count == 1 && view.option_count == 1);
    bigip_bytes text;
    assert(bigip_tmsh_output_warning(output, 0, &text) && equal(text, "ltm/pool is deprecated"));
    assert(!bigip_tmsh_output_warning(output, 1, &text));
    assert(bigip_tmsh_output_option(output, 0, &text) && equal(text, "all-properties"));
    bigip_tmsh_entry entry;
    assert(bigip_tmsh_output_entry(output, 0, &entry) && !bigip_tmsh_output_entry(output, 1, &entry));
    assert(equal(entry.header, "ltm pool web") && equal(entry.name, "/Common/web") && entry.setting_count == 2);
    bigip_tmsh_setting setting;
    assert(bigip_tmsh_output_setting(output, 0, 1, &setting));
    assert(equal(setting.name, "members") && equal(setting.value, "none"));
    assert(!bigip_tmsh_output_setting(output, 0, 2, &setting) && !bigip_tmsh_output_setting(output, 1, 0, &setting));
    bigip_tmsh_output_free(output);
}

static void check_reads(tmsh on, device *lab) {
    bigip_error *error = NULL;
    bigip_tmsh_output *output = NULL;
    lab->answer = POOL;
    const bigip_tmsh_query pool = {.action = BIGIP_TMSH_LIST, .component = "ltm pool", .name = "/Common/web"};
    assert(read_pool(on, &pool, &output, &error) == BIGIP_SUCCEEDED && !error);
    check_output(output);
    assert(strstr(lab->command, "tmsh -q list ltm pool /Common/web all-properties"));

    const bigip_tmsh_argument members[] = {WORD("members")};
    const bigip_tmsh_query state = {.action = BIGIP_TMSH_SHOW, .component = "ltm pool", .pattern = "/Common/w*",
                                    .arguments = members, .argument_count = 1};
    assert(read_pool(on, &state, &output, &error) == BIGIP_SUCCEEDED);
    bigip_tmsh_output_free(output);
    assert(strstr(lab->command, "show ltm pool") && strstr(lab->command, "raw field-fmt members"));

    const bigip_tmsh_query folder = {.action = BIGIP_TMSH_LIST, .component = "ltm pool", .folder = "/Common",
                                     .without_defaults = true};
    assert(read_pool(on, &folder, &output, &error) == BIGIP_SUCCEEDED);
    bigip_tmsh_output_free(output);
    assert(strstr(lab->command, "cd /Common; list ltm pool recursive"));

    const int sent = lab->commands;
    const bigip_tmsh_query wrong[] = {
        {.action = 9, .component = "ltm pool"},
        {.action = BIGIP_TMSH_LIST, .component = "ltm pool; reboot"},
        {.action = BIGIP_TMSH_LIST, .component = "ltm pool", .name = "a", .pattern = "a*"},
        {.action = BIGIP_TMSH_LIST, .component = "ltm pool", .name = "all"},
        {.action = BIGIP_TMSH_LIST},
    };
    for (size_t i = 0; i < COUNT(wrong); ++i) {
        assert(read_pool(on, &wrong[i], &output, &error) == BIGIP_FAILED && !output);
        assert(strcmp(bigip_error_class(error), "invalid") == 0);
        check_error(&error, "", "not-sent");
    }
    assert(read_pool(on, NULL, NULL, NULL) == BIGIP_FAILED);
    assert(read_pool((tmsh){NULL, NULL}, &pool, NULL, NULL) == BIGIP_FAILED);
    assert(lab->commands == sent);
}

static void check_run(tmsh on, device *lab, const bigip_tmsh_command *command, const char *sent) {
    bigip_error *error = NULL;
    bigip_tmsh_output *output = NULL;
    lab->answer = DONE;
    assert(run(on, command, 90, &output, &error) == BIGIP_SUCCEEDED && !error);
    bigip_tmsh_output_view view;
    assert(bigip_tmsh_output_info(output, &view));
    assert(view.text.length == 0 && !view.has_entries && strstr(lab->command, sent));
    bigip_tmsh_output_free(output);
}

static void check_changes(tmsh on, device *lab) {
    const bigip_tmsh_argument members[] = {WORD("members"), WORD("add"), BEGIN, WORD("192.0.2.1:80"), BEGIN,
                                           WORD("description"), WORD("two words"), END, END};
    const bigip_tmsh_command modify = {.verb = BIGIP_TMSH_MODIFY, .component = "ltm pool", .name = "/Common/web",
                                       .arguments = members, .argument_count = COUNT(members)};
    check_run(on, lab, &modify, "modify ltm pool /Common/web members add '{' 192.0.2.1:80 '{' description");
    static const char *const verbs[] = {"cp", "create", "delete", "generate", "install", "load", "modify", "mv",
                                        "publish", "reset-stats", "restart", "revoke", "run", "save", "send-mail",
                                        "start", "stop", "uninstall"};
    for (size_t i = 0; i < COUNT(verbs); ++i) {
        const bigip_tmsh_command command = {.verb = (bigip_tmsh_verb)(i + 1), .component = "ltm pool", .name = "a"};
        char sent[64] = "tmsh -q ";
        strcat(strcat(sent, verbs[i]), " ltm pool a ");
        check_run(on, lab, &command, sent);
    }
    check_run(on, lab, &(bigip_tmsh_command){.verb = BIGIP_TMSH_REBOOT}, "tmsh -q reboot ");
    check_run(on, lab, &(bigip_tmsh_command){.verb = BIGIP_TMSH_SHUTDOWN}, "tmsh -q shutdown ");
    const bigip_tmsh_query connections = {.action = BIGIP_TMSH_SHOW, .component = "sys connection"};
    check_run(on, lab,
              &(bigip_tmsh_command){.verb = BIGIP_TMSH_SAVE_TO_FILE, .query = &connections, .file = "connections"},
              "show sys connection save-to-file connections");
    check_run(on, lab,
              &(bigip_tmsh_command){.verb = BIGIP_TMSH_DELETE, .component = "ltm pool", .pattern = "/Common/w*"},
              "cd /Common; delete ltm pool");

    bigip_error *error = NULL;
    assert(bigip_driver_tmsh_transaction(on.driver, on.providers, &modify, 1, BIGIP_TMSH_VALIDATE, 0, NULL,
                                         &error) == BIGIP_SUCCEEDED);
    assert(!error && strstr(lab->command, "base64 -d"));
    static const char STANZA[] = "ltm data-group internal /Common/a {\n    type string\n}\n";
    const bigip_bytes stanza = {(const uint8_t *)STANZA, strlen(STANZA)};
    assert(bigip_driver_tmsh_merge(on.driver, on.providers, stanza, BIGIP_TMSH_APPLY, 0, NULL, &error) ==
           BIGIP_SUCCEEDED);
    assert(!error && strstr(lab->command, MERGE));
}

static void check_failures(tmsh on, device *lab) {
    bigip_error *error = NULL;
    const bigip_tmsh_command save = {.verb = BIGIP_TMSH_SAVE, .component = "sys config"};
    lab->answer = REFUSED;
    assert(run(on, &save, 0, NULL, &error) == BIGIP_FAILED);
    assert(strcmp(bigip_error_class(error), "refused") == 0 && !bigip_error_retryable(error));
    check_error(&error, "01020036:3: not found", "answered");
    lab->answer = "half an answer";
    assert(run(on, &save, 0, NULL, &error) == BIGIP_FAILED && !bigip_error_retryable(error));
    check_error(&error, "the result is not known", "maybe-delivered");

    const int sent = lab->commands;
    const bigip_secret_token token = {"checkout-probe", NULL, NULL};
    const bigip_tmsh_argument password[] = {WORD("password"), {BIGIP_TMSH_SECRET, NULL, &token}};
    const bigip_tmsh_argument open[] = {BEGIN}, closed[] = {END}, unknown[] = {{7, NULL, NULL}};
    const struct { bigip_tmsh_command command; const char *message; } wrong[] = {
        {{.verb = BIGIP_TMSH_MODIFY, .component = "ltm monitor http", .name = "p", .arguments = password,
          .argument_count = 2}, "Use SSH"},
        {{.verb = BIGIP_TMSH_RUN, .component = "util ping", .arguments = open, .argument_count = 1}, "no end"},
        {{.verb = BIGIP_TMSH_RUN, .component = "util ping", .arguments = closed, .argument_count = 1}, "no start"},
        {{.verb = BIGIP_TMSH_RUN, .component = "util ping", .arguments = unknown, .argument_count = 1}, "unknown kind"},
        {{.verb = BIGIP_TMSH_RUN, .component = "util ping", .argument_count = 1}, "invalid tmsh argument array"},
        {{.verb = BIGIP_TMSH_REBOOT, .component = "sys"}, "no component"},
        {{.verb = BIGIP_TMSH_SAVE_TO_FILE, .file = "a"}, "missing query"},
        {{.verb = BIGIP_TMSH_SAVE, .component = "sys config", .file = "a"}, "only save-to-file"},
        {{.verb = 22, .component = "ltm pool"}, "unknown tmsh verb"},
        {{.component = "ltm pool"}, "unknown tmsh verb"},
        {{.verb = BIGIP_TMSH_DELETE, .component = "ltm pool", .name = "all"}, "more than one object"},
    };
    for (size_t i = 0; i < COUNT(wrong); ++i) {
        assert(run(on, &wrong[i].command, 0, NULL, &error) == BIGIP_FAILED);
        check_error(&error, wrong[i].message, "not-sent");
    }
    assert(run(on, &save, -1, NULL, &error) == BIGIP_FAILED);
    check_error(&error, "more than zero seconds", "not-sent");
    assert(bigip_driver_tmsh_transaction(on.driver, on.providers, &save, 1, BIGIP_TMSH_APPLY, 0, NULL, &error) ==
           BIGIP_FAILED);
    check_error(&error, "only create, modify and delete", "not-sent");
    assert(bigip_driver_tmsh_transaction(on.driver, on.providers, NULL, 0, BIGIP_TMSH_APPLY, 0, NULL, &error) ==
           BIGIP_FAILED);
    check_error(&error, "no commands", "not-sent");
    assert(bigip_driver_tmsh_merge(on.driver, on.providers, (bigip_bytes){(const uint8_t *)"a", 1}, 3, 0, NULL,
                                   &error) == BIGIP_FAILED);
    check_error(&error, "unknown mode", "not-sent");

    bigip_call *call = bigip_call_new(0);
    bigip_call_cancel(call);
    assert(bigip_driver_tmsh_run(on.driver, on.providers, &save, 0, call, NULL, &error) == BIGIP_FAILED);
    assert(strcmp(bigip_error_code(error), "bigip.wait.cancelled") == 0);
    check_error(&error, "cancelled", "not-sent");
    bigip_call_free(call);
    assert(lab->commands == sent);
    bigip_tmsh_output_free(NULL);
}

int main(void) {
    device lab = {.answer = DONE};
    const bigip_exchange *exchange = bigip_exchange_new(send_request, &lab, NULL, NULL);
    const bigip_secret_resolver *secrets = bigip_secret_resolver_new(give_secret, NULL, NULL, NULL);
    bigip_providers *providers = bigip_providers_in_memory();
    assert(bigip_providers_set_secrets(providers, secrets));
    bigip_connection *rest = NULL, *shell = NULL;
    bigip_driver *direct = NULL, *driver = NULL;
    assert(bigip_connection_exchange(exchange, &rest, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_connection_shell_over_rest(rest, &shell, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_rest(rest, &direct, NULL) == BIGIP_SUCCEEDED);
    assert(bigip_driver_tmsh(shell, &driver, NULL) == BIGIP_SUCCEEDED);
    const tmsh on = {driver, providers};
    check_reads(on, &lab);
    check_changes(on, &lab);
    check_failures(on, &lab);

    bigip_error *error = NULL;
    const bigip_tmsh_command save = {.verb = BIGIP_TMSH_SAVE, .component = "sys config"};
    assert(run((tmsh){direct, providers}, &save, 0, NULL, &error) == BIGIP_FAILED);
    check_error(&error, "requires a tmsh driver", "not-sent");
    bigip_driver_free(driver);
    bigip_driver_free(direct);
    bigip_connection_free(shell);
    bigip_connection_free(rest);
    bigip_providers_free(providers);
    bigip_secret_resolver_free(secrets);
    bigip_exchange_free(exchange);
}

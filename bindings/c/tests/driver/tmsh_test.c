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

static void check_message(char **error, const char *expected) {
    assert(*error && strstr(*error, expected) && !strstr(*error, "hunter2"));
    bigip_parse_error_free(*error);
    *error = NULL;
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

static void check_reads(const bigip_session *session, const bigip_writer *writer, device *lab) {
    char *error = NULL;
    lab->answer = POOL;
    const bigip_tmsh_query pool = {.action = BIGIP_TMSH_LIST, .component = "ltm pool", .name = "/Common/web"};
    check_output(bigip_session_tmsh(session, &pool, &error));
    assert(!error && strstr(lab->command, "tmsh -q list ltm pool /Common/web all-properties"));
    lab->answer = POOL;
    check_output(bigip_writer_tmsh(writer, &pool, &error));
    lab->answer = POOL;

    const bigip_tmsh_argument members[] = {WORD("members")};
    const bigip_tmsh_query state = {.action = BIGIP_TMSH_SHOW, .component = "ltm pool", .pattern = "/Common/w*",
                                    .arguments = members, .argument_count = 1};
    bigip_tmsh_output_free(bigip_session_tmsh(session, &state, &error));
    assert(!error && strstr(lab->command, "show ltm pool") && strstr(lab->command, "raw field-fmt members"));

    const bigip_tmsh_query folder = {.action = BIGIP_TMSH_LIST, .component = "ltm pool", .folder = "/Common",
                                     .without_defaults = true};
    bigip_tmsh_output_free(bigip_session_tmsh(session, &folder, &error));
    assert(!error && strstr(lab->command, "cd /Common; list ltm pool recursive"));

    const int sent = lab->commands;
    const bigip_tmsh_query wrong[] = {
        {.action = 9, .component = "ltm pool"},
        {.action = BIGIP_TMSH_LIST, .component = "ltm pool; reboot"},
        {.action = BIGIP_TMSH_LIST, .component = "ltm pool", .name = "a", .pattern = "a*"},
        {.action = BIGIP_TMSH_LIST, .component = "ltm pool", .name = "all"},
        {.action = BIGIP_TMSH_LIST},
    };
    for (size_t i = 0; i < COUNT(wrong); ++i) {
        assert(!bigip_session_tmsh(session, &wrong[i], &error));
        check_message(&error, "");
    }
    assert(!bigip_session_tmsh(session, NULL, NULL) && !bigip_writer_tmsh(NULL, &pool, NULL));
    assert(lab->commands == sent);
}

static void check_run(const bigip_writer *writer, device *lab, const bigip_tmsh_command *command, const char *sent) {
    char *error = NULL;
    bigip_tmsh_delivery delivery = 9;
    lab->answer = DONE;
    const bigip_tmsh_output *output = bigip_tmsh_run(writer, command, 90, &delivery, &error);
    bigip_tmsh_output_view view;
    assert(output && !error && delivery == 0 && bigip_tmsh_output_info(output, &view));
    assert(view.text.length == 0 && !view.has_entries && strstr(lab->command, sent));
    bigip_tmsh_output_free(output);
}

static void check_changes(const bigip_writer *writer, device *lab) {
    const bigip_tmsh_argument members[] = {WORD("members"), WORD("add"), BEGIN, WORD("192.0.2.1:80"), BEGIN,
                                           WORD("description"), WORD("two words"), END, END};
    const bigip_tmsh_command modify = {.verb = BIGIP_TMSH_MODIFY, .component = "ltm pool", .name = "/Common/web",
                                       .arguments = members, .argument_count = COUNT(members)};
    check_run(writer, lab, &modify, "modify ltm pool /Common/web members add '{' 192.0.2.1:80 '{' description");
    static const char *const verbs[] = {"cp", "create", "delete", "generate", "install", "load", "modify", "mv",
                                        "publish", "reset-stats", "restart", "revoke", "run", "save", "send-mail",
                                        "start", "stop", "uninstall"};
    for (size_t i = 0; i < COUNT(verbs); ++i) {
        const bigip_tmsh_command command = {.verb = (bigip_tmsh_verb)(i + 1), .component = "ltm pool", .name = "a"};
        char sent[64] = "tmsh -q ";
        strcat(strcat(sent, verbs[i]), " ltm pool a ");
        check_run(writer, lab, &command, sent);
    }
    check_run(writer, lab, &(bigip_tmsh_command){.verb = BIGIP_TMSH_REBOOT}, "tmsh -q reboot ");
    check_run(writer, lab, &(bigip_tmsh_command){.verb = BIGIP_TMSH_SHUTDOWN}, "tmsh -q shutdown ");
    const bigip_tmsh_query connections = {.action = BIGIP_TMSH_SHOW, .component = "sys connection"};
    check_run(writer, lab,
              &(bigip_tmsh_command){.verb = BIGIP_TMSH_SAVE_TO_FILE, .query = &connections, .file = "connections"},
              "show sys connection save-to-file connections");
    check_run(writer, lab,
              &(bigip_tmsh_command){.verb = BIGIP_TMSH_DELETE, .component = "ltm pool", .pattern = "/Common/w*"},
              "cd /Common; delete ltm pool");

    char *error = NULL;
    bigip_tmsh_delivery delivery = 9;
    assert(bigip_tmsh_transaction(writer, &modify, 1, BIGIP_TMSH_VALIDATE, 0, &delivery, &error));
    assert(!error && delivery == 0 && strstr(lab->command, "base64 -d"));
    static const char STANZA[] = "ltm data-group internal /Common/a {\n    type string\n}\n";
    const bigip_bytes stanza = {(const uint8_t *)STANZA, strlen(STANZA)};
    assert(bigip_tmsh_merge(writer, stanza, BIGIP_TMSH_APPLY, 0, &delivery, &error));
    assert(!error && delivery == 0 && strstr(lab->command, MERGE));
}

// What edit_pool() does with the text of the pool.
typedef enum { SAME, NOTHING, ADD_COMMENT, NOT_UTF8, REFUSE } edit;

static bool edit_pool(void *context, bigip_bytes text, bigip_tmsh_new_text *result) {
    const edit *kind = context;
    char copy[512];
    assert(text.length > 8 && text.length + 10 < sizeof copy && memcmp(text.data, "ltm pool", 8) == 0);
    memcpy(copy, text.data, text.length);
    switch (*kind) {
    case SAME: return bigip_tmsh_new_text_set(result, text.data, text.length);
    case NOTHING: return true;
    case ADD_COMMENT:
        memcpy(copy + text.length, "# edited\n", 9);
        return bigip_tmsh_new_text_set(result, copy, text.length + 9);
    case NOT_UTF8: return bigip_tmsh_new_text_set(result, "\xff", 1);
    default: return false;
    }
}

static void check_edits(const bigip_writer *writer, device *lab) {
    static const struct { edit kind; const char *message; int commands; } cases[] = {
        {SAME, NULL, 1}, {NOTHING, NULL, 1}, {ADD_COMMENT, NULL, 2}, {NOT_UTF8, "utf-8", 1}, {REFUSE, "refused the change", 1},
    };
    lab->answer = POOL;
    for (size_t i = 0; i < COUNT(cases); ++i) {
        edit kind = cases[i].kind;
        const int before = lab->commands;
        bool changed = true;
        bigip_tmsh_delivery delivery = 9;
        char *error = NULL;
        const bool done = bigip_tmsh_edit(writer, "ltm pool", "/Common/web", BIGIP_TMSH_APPLY, edit_pool, &kind, 0,
                                          &changed, &delivery, &error);
        assert(done == !cases[i].message && changed == (kind == ADD_COMMENT));
        assert(delivery == (done ? 0 : BIGIP_DELIVERY_NOT_SENT) && lab->commands == before + cases[i].commands);
        if (!done) check_message(&error, cases[i].message);
        assert(!error && strstr(lab->command, kind == ADD_COMMENT ? MERGE : "list ltm pool /Common/web"));
    }
    const int before = lab->commands;
    char *error = NULL;
    assert(!bigip_tmsh_edit(writer, "ltm pool", "/Common/web", BIGIP_TMSH_APPLY, NULL, NULL, 0, NULL, NULL, &error));
    check_message(&error, "missing edit function");
    assert(!bigip_tmsh_edit(writer, "ltm pool", "all", BIGIP_TMSH_APPLY, edit_pool, NULL, 0, NULL, NULL, &error));
    check_message(&error, "more than one object");
    assert(lab->commands == before && !bigip_tmsh_new_text_set(NULL, "a", 1));
}

static void check_failures(const bigip_writer *writer, device *lab) {
    char *error = NULL;
    bigip_tmsh_delivery delivery = 0;
    const bigip_tmsh_command save = {.verb = BIGIP_TMSH_SAVE, .component = "sys config"};
    lab->answer = REFUSED;
    assert(!bigip_tmsh_run(writer, &save, 0, &delivery, &error) && delivery == BIGIP_DELIVERY_ANSWERED);
    check_message(&error, "01020036:3: not found");
    lab->answer = "half an answer";
    assert(!bigip_tmsh_run(writer, &save, 0, &delivery, &error) && delivery == BIGIP_DELIVERY_MAYBE_DELIVERED);
    check_message(&error, "the result is not known");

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
        assert(!bigip_tmsh_run(writer, &wrong[i].command, 0, &delivery, &error));
        assert(delivery == BIGIP_DELIVERY_NOT_SENT);
        check_message(&error, wrong[i].message);
    }
    assert(!bigip_tmsh_run(writer, &save, -1, NULL, &error));
    check_message(&error, "more than zero seconds");
    assert(!bigip_tmsh_transaction(writer, &save, 1, BIGIP_TMSH_APPLY, 0, &delivery, &error));
    check_message(&error, "only create, modify and delete");
    assert(!bigip_tmsh_transaction(writer, NULL, 0, BIGIP_TMSH_APPLY, 0, NULL, &error));
    check_message(&error, "no commands");
    assert(!bigip_tmsh_merge(writer, (bigip_bytes){(const uint8_t *)"a", 1}, 3, 0, NULL, &error));
    check_message(&error, "unknown mode");
    assert(!bigip_tmsh_run(NULL, &save, 0, &delivery, NULL) && delivery == BIGIP_DELIVERY_NOT_SENT);
    assert(lab->commands == sent);
    bigip_tmsh_output_free(NULL);
}

int main(void) {
    device lab = {.answer = DONE};
    char *error = NULL;
    const bigip_exchange *driver = bigip_exchange_new(send_request, &lab, NULL, &error);
    const bigip_secret_resolver *secrets = bigip_secret_resolver_new(give_secret, NULL, NULL, &error);
    const bigip_session *session = bigip_session_open_driver(driver, &error);
    const bigip_writer *writer = bigip_writer_open_driver(driver, secrets, &error);
    assert(session && writer && !error);
    check_reads(session, writer, &lab);
    check_changes(writer, &lab);
    check_edits(writer, &lab);
    check_failures(writer, &lab);
    bigip_writer_free(writer);
    bigip_session_free(session);
    bigip_secret_resolver_free(secrets);
    bigip_exchange_free(driver);
}

/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

/* The adaptor layer for Tcl: one internal command, ::bigip::_adaptor, over the C ABI in control.h.
 * The TclOO classes of the adaptor folder that inherit ::bigip::adaptor::Handle are its only callers.
 *
 * Each handle of the C ABI is in a table of the interpreter, by name. A TclOO object holds the
 * name and frees it in its destructor. A handle that another handle needs, such as the device of a
 * transaction, has a count of references, so the order of the destructors has no effect. When the
 * interpreter is deleted, the table frees each handle that is left.
 *
 * An exchange, a resolver of secrets and a credentials command are Tcl command prefixes, which run
 * only on the thread of their interpreter. Each wait uses a bigip_call: its limit is the -timeout of the wait. A thread of
 * this module makes the call of the library, and the library does the work on its own thread. The
 * thread of the interpreter waits: it runs each callback that the library gives to its queue, and
 * it cancels the call if the interpreter is cancelled (interp cancel). A callback that comes after
 * its wait runs at the next wait of the thread, or in the event loop. */

/* This file has the subcommands of an adaptor, the table of subcommands, the command and its
 * init. The other files have the other subcommands, and internal.h declares them. */

#include "internal.h"

/* The providers of a dictionary with the optional keys journal, secrets and credentials. The caller
 * frees them, also after an error. */
int
providers_in(Tcl_Interp *interp, State *state, Tcl_Obj *value, bigip_providers **out)
{
    Tcl_Obj *journal = NULL, *secrets = NULL, *credentials = NULL;
    if (Tcl_DictObjGet(interp, value, Tcl_NewStringObj("journal", -1), &journal) != TCL_OK ||
        Tcl_DictObjGet(interp, value, Tcl_NewStringObj("secrets", -1), &secrets) != TCL_OK ||
        Tcl_DictObjGet(interp, value, Tcl_NewStringObj("credentials", -1), &credentials) != TCL_OK) {
        return TCL_ERROR;
    }
    if (journal == NULL) {
        *out = bigip_providers_in_memory();
    } else {
        Arena arena = {0};
        bigip_error *error = NULL;
        bigip_result result = bigip_providers_journal(arena_text(&arena, state, journal), out, &error);
        arena_free(&arena);
        if (result != BIGIP_SUCCEEDED) {
            return fail(interp, state, error);
        }
    }
    if (secrets != NULL) {
        Callback *callback = new_callback(interp, secrets);
        char *message = NULL;
        const bigip_secret_resolver *resolver = bigip_secret_resolver_new(resolve_secret, callback, free_callback, &message);
        if (resolver == NULL) {
            free_callback(callback);
            bigip_parse_error_free(message);
            return refuse(interp, "invalid", "bigip.tcl.resolver", "the resolver failed");
        }
        bigip_providers_set_secrets(*out, resolver);
        bigip_secret_resolver_free(resolver);
    }
    if (credentials != NULL) {
        Callback *callback = new_callback(interp, credentials);
        if (!bigip_providers_set_credentials(*out, provide_credentials, callback, free_callback)) {
            free_callback(callback);
            return refuse(interp, "invalid", "bigip.tcl.credentials", "the providers did not take the credentials");
        }
    }
    return TCL_OK;
}

/* The drivers of a dictionary from an authority to a list of driver handles, in order. The caller
 * frees them, also after an error. */
static int
drivers_in(Tcl_Interp *interp, State *state, Tcl_Obj *value, bigip_drivers **out)
{
    Tcl_DictSearch search;
    Tcl_Obj *authority, *list;
    int done;
    if (Tcl_DictObjFirst(interp, value, &search, &authority, &list, &done) != TCL_OK) {
        return TCL_ERROR;
    }
    *out = bigip_drivers_new();
    int status = *out == NULL ? refuse(interp, "internal", "bigip.tcl.memory", "the library has no memory") : TCL_OK;
    Arena arena = {0};
    for (; !done && status == TCL_OK; Tcl_DictObjNext(&search, &authority, &list, &done)) {
        status = add_drivers(interp, state, *out, arena_text(&arena, state, authority), list);
    }
    Tcl_DictObjDone(&search);
    arena_free(&arena);
    return status;
}

/* open drivers providers */
static int
cmd_open(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    bigip_drivers *drivers = NULL;
    bigip_providers *providers = NULL;
    int status = drivers_in(interp, state, objv[0], &drivers);
    if (status == TCL_OK) {
        status = providers_in(interp, state, objv[1], &providers);
    }
    if (status == TCL_OK) {
        Wait wait = {.op = OP_OPEN, .subject = drivers, .argument = providers};
        status = wait_for(interp, state, &wait, 0);
        if (status == TCL_OK) {
            Tcl_SetObjResult(interp, add_handle(state, ADAPTOR, wait.out, NULL));
        }
    }
    bigip_providers_free(providers);
    bigip_drivers_free(drivers);
    return status;
}

/* Runs a request of the binding protocol, and returns the reply. */
static int
run_request(Tcl_Interp *interp, State *state, Operation op, void *subject, Tcl_Obj *const objv[])
{
    uint32_t limit;
    if (busy(interp, state) || limit_in(interp, objv[2], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    bigip_providers *providers = NULL;
    int status = providers_in(interp, state, objv[0], &providers);
    if (status == TCL_OK) {
        Arena arena = {0};
        const Invocation invocation = {providers, arena_text(&arena, state, objv[1])};
        Wait wait = {.op = op, .subject = subject, .argument = &invocation};
        status = wait_for(interp, state, &wait, limit);
        if (status == TCL_OK) {
            Tcl_SetObjResult(interp, new_text(state, wait.out));
            bigip_text_free(wait.out);
        }
        arena_free(&arena);
    }
    bigip_providers_free(providers);
    return status;
}

/* bash_capabilities bash providers timeout */
static int
cmd_bash_capabilities(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *bash = get_handle(interp, state, objv[0], BASH_DRIVER);
    uint32_t limit;
    if (bash == NULL || busy(interp, state) || limit_in(interp, objv[2], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    bigip_providers *providers = NULL;
    int status = providers_in(interp, state, objv[1], &providers);
    if (status == TCL_OK) {
        Wait wait = {.op = OP_BASH_CAPABILITIES, .subject = bash->pointer, .argument = providers};
        status = wait_for(interp, state, &wait, limit);
        if (status == TCL_OK) {
            Tcl_SetObjResult(interp, new_text(state, wait.out));
            bigip_text_free(wait.out);
        }
    }
    bigip_providers_free(providers);
    return status;
}

/* invoke driver providers request timeout */
static int
cmd_invoke(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *driver = get_handle(interp, state, objv[0], DRIVER);
    return driver == NULL ? TCL_ERROR : run_request(interp, state, OP_INVOKE, driver->pointer, objv + 1);
}

/* invoke_drivers drivers providers request timeout */
static int
cmd_invoke_drivers(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    bigip_drivers *drivers = NULL;
    int status = drivers_in(interp, state, objv[0], &drivers);
    if (status == TCL_OK) {
        status = run_request(interp, state, OP_INVOKE_DRIVERS, drivers, objv + 1);
    }
    bigip_drivers_free(drivers);
    return status;
}

/* member_endpoint name address: the endpoint of a pool member as a dictionary, or an empty value. An
 * empty address uses the one in the name. */
static int
cmd_member_endpoint(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Arena arena = {0};
    const char *address = arena_text(&arena, state, objv[1]);
    const bigip_endpoint *endpoint =
        bigip_pool_member_endpoint(arena_text(&arena, state, objv[0]), *address == '\0' ? NULL : address);
    arena_free(&arena);
    if (endpoint == NULL) {
        return TCL_OK;
    }
    Tcl_Obj *value = Tcl_NewDictObj();
    put(value, "address", new_text(state, endpoint->address));
    put(value, "family", Tcl_NewIntObj(endpoint->family));
    if (endpoint->has_route_domain) {
        put(value, "route_domain", Tcl_NewWideIntObj(endpoint->route_domain));
    }
    if (endpoint->port_spelling != NULL) {
        put(value, "port", Tcl_NewIntObj(endpoint->port));
    }
    bigip_endpoint_free(endpoint);
    Tcl_SetObjResult(interp, value);
    return TCL_OK;
}

static int
cmd_device(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *adaptor = get_handle(interp, state, objv[0], ADAPTOR);
    if (adaptor == NULL) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    bigip_device *device = NULL;
    bigip_error *error = NULL;
    bigip_result result = bigip_adaptor_device(adaptor->pointer, arena_text(&arena, state, objv[1]), &device, &error);
    arena_free(&arena);
    if (result != BIGIP_SUCCEEDED) {
        return fail(interp, state, error);
    }
    Tcl_SetObjResult(interp, add_handle(state, DEVICE, device, NULL));
    return TCL_OK;
}

static int
cmd_adaptor_run(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *adaptor = get_handle(interp, state, objv[0], ADAPTOR);
    if (adaptor == NULL || busy(interp, state)) {
        return TCL_ERROR;
    }
    Arena arena = {0};
    Wait wait = {.op = OP_ADAPTOR_RUN, .subject = adaptor->pointer, .argument = arena_text(&arena, state, objv[1])};
    int status = wait_for(interp, state, &wait, 0);
    arena_free(&arena);
    if (status != TCL_OK) {
        return TCL_ERROR;
    }
    Tcl_SetObjResult(interp, add_handle(state, RUN, wait.out, NULL));
    return TCL_OK;
}

static int
cmd_recover(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *adaptor = get_handle(interp, state, objv[0], ADAPTOR);
    if (adaptor == NULL || busy(interp, state)) {
        return TCL_ERROR;
    }
    Wait wait = {.op = OP_RECOVER, .subject = adaptor->pointer};
    if (wait_for(interp, state, &wait, 0) != TCL_OK) {
        return TCL_ERROR;
    }
    bigip_run_statuses *statuses = wait.out;
    Tcl_Obj *list = Tcl_NewListObj(0, NULL);
    size_t count = bigip_run_statuses_count(statuses);
    for (size_t i = 0; i < count; ++i) {
        Tcl_ListObjAppendElement(NULL, list, status_out(state, bigip_run_statuses_at(statuses, i)));
    }
    bigip_run_statuses_free(statuses);
    Tcl_SetObjResult(interp, list);
    return TCL_OK;
}

typedef struct {
    const char *name;
    Subcommand *function;
    int argc;
    const char *usage;
} Entry;

static const Entry ENTRIES[] = {
    {"open", cmd_open, 2, "drivers providers"},
    {"invoke", cmd_invoke, 4, "driver providers request timeout"},
    {"inventory_set", cmd_inventory_set, 4, "driver providers projections timeout"},
    {"inventory_refresh_set", cmd_inventory_refresh_set, 3, "set scopes timeout"},
    {"inventory_snapshot_set", cmd_inventory_snapshot_set, 2, "set timeout"},
    {"inventory_projection_set", cmd_inventory_projection_set, 2, "set scope"},
    {"inventory_snapshot", cmd_inventory_snapshot, 4, "driver providers projections timeout"},
    {"inventory_identity", cmd_inventory_identity, 1, "snapshot"},
    {"inventory_observation", cmd_inventory_observation, 2, "snapshot key"},
    {"inventory_link", cmd_inventory_link, 3, "snapshot key field"},
    {"inventory_scan", cmd_inventory_scan, 6, "snapshot kind partition projected fields timeout"},
    {"inventory_search", cmd_inventory_search, 7, "snapshot criteria kind partition projected fields timeout"},
    {"inventory_coverage", cmd_inventory_coverage, 1, "scan"},
    {"inventory_revision", cmd_inventory_revision, 2, "scan other"},
    {"inventory_page", cmd_inventory_page, 4, "scan pageLimit after timeout"},
    {"invoke_drivers", cmd_invoke_drivers, 4, "drivers providers request timeout"},
    {"member_endpoint", cmd_member_endpoint, 2, "name address"},
    {"free", cmd_free, 1, "handle"},
    {"log_open", cmd_log_open, 5, "source authority member version build"},
    {"log_push", cmd_log_push, 3, "reader bytes receivedAtMs"},
    {"log_interrupted", cmd_log_interrupted, 2, "reader receivedAtMs"},
    {"connection_https", cmd_connection_https, 4, "authority account verifies ca"},
    {"connection_ssh", cmd_connection_ssh, 3, "authority account knownHosts"},
    {"connection_tmsh_over_bash", cmd_connection_tmsh_over_bash, 1, "ssh"},
    {"bash_driver", cmd_bash_driver, 1, "ssh"},
    {"bash_capabilities", cmd_bash_capabilities, 3, "bash providers timeout"},
    {"connection_shell_over_rest", cmd_connection_shell_over_rest, 1, "https"},
    {"connection_asm_shell", cmd_connection_asm_shell, 1, "shell"},
    {"connection_file", cmd_connection_file, 1, "path"},
    {"connection_bytes", cmd_connection_bytes, 2, "name content"},
    {"connection_fixture", cmd_connection_fixture, 1, "fixture"},
    {"connection_exchange", cmd_connection_exchange, 2, "command verifies"},
    {"connection_with_account", cmd_connection_with_account, 2, "connection account"},
    {"driver", cmd_driver, 2, "kind connection"},
    {"driver_archive", cmd_driver_archive, 5, "connection format secret source version"},
    {"driver_list", cmd_driver_list, 2, "drivers rule"},
    {"driver_routed", cmd_driver_routed, 4, "primary tmui asm_shell zonerunner_shell"},
    {"driver_cached", cmd_driver_cached, 3, "driver max_age_ms max_bytes"},
    {"driver_name", cmd_driver_name, 2, "driver name"},
    {"driver_tmui", cmd_driver_tmui, 2, "driver tmui"},
    {"driver_asm", cmd_driver_asm, 2, "driver connection"},
    {"driver_shell", cmd_driver_shell, 2, "driver connection"},
    {"device", cmd_device, 2, "adaptor authority"},
    {"authority", cmd_authority, 1, "device"},
    {"key", cmd_key, 3, "device kind path"},
    {"load", cmd_load, 7, "device kinds keys follow whole partial timeout"},
    {"load_kept", cmd_load_kept, 8, "device kinds keys follow whole partial timeout max_age_ms"},
    {"names", cmd_names, 4, "device kind timeout max_age_ms"},
    {"present_copy", cmd_present_copy, 3, "device key timeout"},
    {"caches", cmd_caches, 1, "device"},
    {"clear_caches", cmd_clear_caches, 1, "device"},
    {"view_read_at", cmd_view_read_at, 1, "view"},
    {"view_authority", cmd_view_authority, 1, "view"},
    {"view_refused", cmd_view_refused, 1, "view"},
    {"view_certificate_findings", cmd_view_certificate_findings, 1, "view"},
    {"view_ssl_profile_findings", cmd_view_ssl_profile_findings, 1, "view"},
    {"view_certificate_expiry", cmd_view_certificate_expiry, 1, "view"},
    {"observe_tls_serving", cmd_observe_tls_serving, 6, "request path endpoint attribute ca_pem timeout"},
    {"tls_serving_trust_revision", cmd_tls_serving_trust_revision, 1, "ca_pem"},
    {"verify_tls_rollout", cmd_verify_tls_rollout, 4, "request inventory handshakes now"},
    {"observe_http_probe", cmd_observe_http_probe, 12,
     "endpoint authority vantage scope_revision resource http_host leaf_sha256 protocol method trust timeout ca_pem"},
    {"probe_tls_handshake", cmd_probe_tls_handshake, 5, "endpoint verification_name sni ca_pem timeout"},
    {"inspect_tls_handshake", cmd_inspect_tls_handshake, 6, "endpoint verification_name sni ca_pem timeout inspector"},
    {"view_dict", cmd_view_dict, 1, "view"},
    {"view_document_object", cmd_view_document_object, 3, "view pointer index"},
    {"view_named", cmd_view_named, 3, "view kinds path"},
    {"document_parse", cmd_document_parse, 3, "engine class json"},
    {"document_facts", cmd_document_facts, 1, "document"},
    {"document_root", cmd_document_root, 1, "document"},
    {"document_block", cmd_document_block, 2, "document path"},
    {"document_value", cmd_document_value, 3, "document path property"},
    {"document_others", cmd_document_others, 2, "document path"},
    {"document_json", cmd_document_json, 2, "document path"},
    {"document_view", cmd_document_view, 1, "document"},
    {"view_find", cmd_view_find, 3, "view kind name"},
    {"view_all", cmd_view_all, 2, "view kind"},
    {"object_dict", cmd_object_dict, 2, "view ref"},
    {"object_value", cmd_object_value, 3, "view ref field"},
    {"object_misfit", cmd_object_misfit, 3, "ref field text"},
    {"object_links", cmd_object_links, 5, "view ref field through kind"},
    {"object_users", cmd_object_users, 2, "view ref"},
    {"object_parts", cmd_object_parts, 4, "view ref field kind"},
    {"object_pair", cmd_object_pair, 4, "view ref view ref"},
    {"object_variable", cmd_object_variable, 3, "view ref part"},
    {"rrd_archive", cmd_rrd_archive, 6, "device origin dataset max_bytes provider timeout"},
    {"connected_estate", cmd_connected_estate, 1, "adaptor"},
    {"workload_associations", cmd_workload_associations, 4, "estate lookup resolver timeout"},
    {"download_encrypted_ucs", cmd_download_encrypted_ucs, 5, "device request channel max_bytes timeout"},
    {"statistics", cmd_statistics, 4, "device view kind timeout"},
    {"persistence_count", cmd_persistence_count, 3, "device query timeout"},
    {"transaction", cmd_transaction, 2, "device requestId"},
    {"declared_workload", cmd_declared_workload, 4, "device document owner request-id"},
    {"as3_workload", cmd_as3_workload, 5, "device declaration tenant owner request-id"},
    {"as3_retirement", cmd_as3_retirement, 4, "device tenant owner request-id"},
    {"fast_render", cmd_fast_render, 3, "device request timeout"},
    {"fast_application", cmd_fast_application, 1, "application"},
    {"fast_workload", cmd_fast_workload, 4, "device application owner request-id"},
    {"fast_retirement", cmd_fast_retirement, 5, "device tenant application owner request-id"},
    {"tenant_reviews", cmd_tenant_reviews, 1, "transaction"},
    {"temporary_files", cmd_temporary_files, 1, "run"},
    {"onboarding_read", cmd_onboarding_read, 4, "device report input timeout"},
    {"onboarding", cmd_onboarding, 6, "device reviewed secret source version request_id"},
    {"restore", cmd_restore, 2, "device stored"},
    {"adopt", cmd_adopt, 8, "device keys owner managed actor approval expected timeout"},
    {"claims", cmd_claims, 2, "device keys"},
    {"relinquish", cmd_relinquish, 6, "device keys owner actor approval timeout"},
    {"set_owner", cmd_set_owner, 2, "transaction owner"},
    {"request_id", cmd_request_id, 1, "transaction"},
    {"set", cmd_set, 4, "transaction key path value"},
    {"clear", cmd_clear, 3, "transaction key path"},
    {"pending", cmd_pending, 4, "transaction key path source"},
    {"add", cmd_add, 3, "transaction key fields"},
    {"delete", cmd_delete, 2, "transaction key"},
    {"activation", cmd_activation, 3, "transaction key mode"},
    {"follow_copies", cmd_follow_copies, 1, "transaction"},
    {"converge", cmd_converge, 5, "transaction key desired managed hasManaged"},
    {"secret", cmd_secret, 6, "transaction key path secret source version"},
    {"stored", cmd_stored, 1, "transaction"},
    {"tx_load", cmd_tx_load, 2, "transaction timeout"},
    {"tx_compare", cmd_tx_compare, 2, "transaction timeout"},
    {"preview", cmd_preview, 1, "transaction"},
    {"check", cmd_check, 1, "transaction"},
    {"accept_irreversible", cmd_accept_irreversible, 1, "transaction"},
    {"forbid_irreversible", cmd_forbid_irreversible, 1, "transaction"},
    {"accept_ordered", cmd_accept_ordered, 1, "transaction"},
    {"hold_limit", cmd_hold_limit, 2, "transaction seconds"},
    {"qualify", cmd_qualify, 2, "transaction timeout"},
    {"submit", cmd_submit, 2, "transaction timeout"},
    {"commit", cmd_commit, 2, "transaction timeout"},
    {"prepare", cmd_prepare, 2, "transaction timeout"},
    {"tx_run", cmd_tx_run, 1, "transaction"},
    {"prepared_run", cmd_prepared_run, 1, "prepared"},
    {"prepared_preview", cmd_prepared_preview, 1, "prepared"},
    {"prepared_commit", cmd_prepared_commit, 2, "prepared timeout"},
    {"prepared_stop", cmd_prepared_stop, 1, "prepared"},
    {"run_id", cmd_run_id, 1, "run"},
    {"run_status", cmd_run_status, 1, "run"},
    {"run_stop", cmd_run_stop, 1, "run"},
    {"run_outcome", cmd_run_outcome, 2, "run timeout"},
    {"committed", cmd_committed, 1, "outcome"},
    {"attempt", cmd_attempt, 1, "outcome"},
    {"outcome_run", cmd_outcome_run, 1, "outcome"},
    {"outcome_accept_irreversible", cmd_outcome_accept_irreversible, 1, "outcome"},
    {"outcome_forbid_irreversible", cmd_outcome_forbid_irreversible, 1, "outcome"},
    {"outcome_accept_ordered", cmd_outcome_accept_ordered, 1, "outcome"},
    {"revert", cmd_revert, 2, "outcome timeout"},
    {"adaptor_run", cmd_adaptor_run, 2, "adaptor id"},
    {"recover", cmd_recover, 1, "adaptor"},
    {"fixture", cmd_fixture, 2, "pool members"},
    {"fixture_verified", cmd_fixture_verified, 1, "fixture"},
    {"fixture_monitor", cmd_fixture_monitor, 3, "fixture name interval"},
    {"fixture_portal", cmd_fixture_portal, 2, "fixture profile"},
    {"fixture_serve", cmd_fixture_serve, 3, "fixture virtual profile"},
    {"fixture_virtual_profiles", cmd_fixture_virtual_profiles, 2, "fixture virtual"},
    {"fixture_ratio", cmd_fixture_ratio, 3, "fixture pool member"},
    {"fixture_password", cmd_fixture_password, 2, "fixture monitor"},
    {"fixture_counts", cmd_fixture_counts, 1, "fixture"},
    {"fixture_answer", cmd_fixture_answer, 2, "fixture request"},
    {"raise", cmd_raise, 1, "record"},
    {NULL, NULL, 0, NULL},
};

static int
adaptor_command(ClientData data, Tcl_Interp *interp, Tcl_Size objc, Tcl_Obj *const objv[])
{
    (void) data;
    if (objc < 2) {
        Tcl_WrongNumArgs(interp, 1, objv, "operation ?arg ...?");
        return TCL_ERROR;
    }
    State *state = Tcl_GetAssocData(interp, STATE_KEY, NULL);
    int index;
    if (state == NULL ||
        Tcl_GetIndexFromObjStruct(interp, objv[1], ENTRIES, sizeof(Entry), "operation", 0, &index) != TCL_OK) {
        return TCL_ERROR;
    }
    const Entry *entry = &ENTRIES[index];
    if (objc - 2 != entry->argc) {
        Tcl_WrongNumArgs(interp, 2, objv, entry->usage);
        return TCL_ERROR;
    }
    return entry->function(interp, state, objv + 2);
}

int
Bigipadaptor_Init(Tcl_Interp *interp)
{
    State *state = (State *) Tcl_Alloc(sizeof(State));
    memset(state, 0, sizeof *state);
    Tcl_InitHashTable(&state->handles, TCL_STRING_KEYS);
    state->utf8 = Tcl_GetEncoding(interp, "utf-8");
    if (state->utf8 == NULL) {
        Tcl_DeleteHashTable(&state->handles);
        Tcl_Free((char *) state);
        return TCL_ERROR;
    }
    Tcl_SetAssocData(interp, STATE_KEY, delete_state, state);
#if TCL_MAJOR_VERSION >= 9
    Tcl_CreateObjCommand2(interp, "::bigip::_adaptor", adaptor_command, NULL, NULL);
#else
    Tcl_CreateObjCommand(interp, "::bigip::_adaptor", adaptor_command, NULL, NULL);
#endif
    return TCL_OK;
}

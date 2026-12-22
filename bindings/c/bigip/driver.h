// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_DRIVER_H
#define TCL_LSP_BIGIP_BINDING_DRIVER_H

#include "call.h"
#include "secret.h"
#include "transport.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Driver layer: raw iControl REST requests, tmsh, and the applications of the Declarative API. A
 * write through a driver has no preview and no journal.
 * The rules of bigip.h for memory and errors apply. Include bigip.h to get all the layers.
 */

/** HTTP method for a route. Only methods that read are available. */
typedef uint32_t bigip_rest_method;
enum { BIGIP_REST_GET = 1, BIGIP_REST_HEAD, BIGIP_REST_OPTIONS };

/** One query parameter. */
typedef struct {
    const char *name; /**< Parameter name. */
    const char *value; /**< Value without URL encoding. */
} bigip_rest_query;

/** Request for a route in the v21 catalogue. An array can be NULL if its count is zero. */
typedef struct {
    const char *route; /**< Template of the route. */
    const char *const *parameters; /**< Values for the template segments, in path order and without URL encoding. */
    size_t parameter_count; /**< Number of values. */
    const bigip_rest_query *query; /**< Query parameters, in request order. */
    size_t query_count; /**< Number of query parameters. */
    bigip_rest_method method; /**< A BIGIP_REST_* constant. */
} bigip_rest_request;

/**
 * Returns the encoded path and query of a request. It does not connect to a device, and it
 * ignores the method. Free the target with bigip_parse_error_free().
 * See @ref c_rest_target_example for a full program.
 */
char *bigip_rest_request_target(const bigip_rest_request *request, char **error);

/**
 * One object of an application. The properties are a JSON object with the `name` of the
 * object, without a path, and its other REST properties. A field for a secret, such as
 * `password`, contains a token such as `{"secret": "name"}` and not a value.
 */
typedef struct {
    const char *kind; /**< REST kind, such as `tm:ltm:pool`. */
    const char *properties; /**< JSON object. */
    const char *settings; /**< JSON object with `fromData` or `serviceDiscovery`, or NULL. */
} bigip_declared_resource;

/** All the objects of one application of the Declarative API. */
typedef struct {
    const char *application; /**< Path of the application, such as `/Common/shop`. */
    const bigip_declared_resource *resources; /**< Objects. A new application needs at least one. */
    size_t resource_count; /**< Number of objects. */
    const char *settings; /**< JSON object with other fields of the application, or NULL. */
} bigip_declaration;

/** Request that a plan makes. BIGIP_DECLARED_UNCHANGED sends no request. */
typedef uint32_t bigip_declared_action;
enum { BIGIP_DECLARED_CREATE = 1, BIGIP_DECLARED_REPLACE, BIGIP_DECLARED_DELETE, BIGIP_DECLARED_UNCHANGED };

/** What a plan does to one object. */
typedef uint32_t bigip_declared_change_action;
enum { BIGIP_DECLARED_ADD = 1, BIGIP_DECLARED_UPDATE, BIGIP_DECLARED_REMOVE, BIGIP_DECLARED_KEEP };

/** Difference between two declarations of one application. */
typedef struct bigip_declared_plan bigip_declared_plan;

/** Application and request of a plan. */
typedef struct {
    bigip_bytes application; /**< Path of the application. */
    bigip_declared_action action; /**< Request that the plan makes. */
    size_t change_count; /**< Number of objects in the two declarations. */
} bigip_declared_plan_view;

/** Kind and name of an object in an application. */
typedef struct {
    bigip_bytes kind; /**< REST kind. */
    bigip_bytes name; /**< Name without a path. */
} bigip_declared_member;

/** What a plan does to one object. */
typedef struct {
    bigip_declared_member resource; /**< Object. */
    bigip_declared_change_action action; /**< What the plan does. */
    size_t property_count; /**< Number of properties that an update changes. */
} bigip_declared_change;

/** Fields of an error from a function for declared applications. */
typedef struct bigip_declared_failure bigip_declared_failure;

/**
 * Plans a creation (no previous declaration), a replacement, or a deletion (no desired
 * declaration). The previous declaration must be the one that made the application. The
 * function copies the declarations and does not connect to a device. Free the plan with
 * bigip_declared_plan_free(). The `failure` output is optional. It becomes NULL if there is no
 * error or the error has no fields. Free it with bigip_declared_failure_free(). See
 * @ref c_declared_example.
 */
const bigip_declared_plan *bigip_declared_plan_new(
    const bigip_declaration *previous, const bigip_declaration *desired, char **error,
    const bigip_declared_failure **failure);
/**
 * Returns the plan that goes back to the previous declaration. Free it with
 * bigip_declared_plan_free(). It is NULL if the plan deletes an application without objects,
 * because the device cannot create it again.
 */
const bigip_declared_plan *bigip_declared_plan_inverse(const bigip_declared_plan *plan);
/** Frees a plan. NULL is safe. */
void bigip_declared_plan_free(const bigip_declared_plan *plan);
/** Copies the application and the request. */
bool bigip_declared_plan_info(const bigip_declared_plan *plan, bigip_declared_plan_view *output);
/** Copies one change. The desired objects come first, and then the objects to remove. */
bool bigip_declared_plan_change(const bigip_declared_plan *plan, size_t index, bigip_declared_change *output);
/** Copies the name of one property that a change updates. */
bool bigip_declared_plan_property(const bigip_declared_plan *plan, size_t change_index, size_t property_index,
                                  bigip_bytes *output);

/** Paths of the applications on a device. */
typedef struct bigip_declared_list bigip_declared_list;

/** Device and number of applications of a list. */
typedef struct {
    bigip_read_device device; /**< Device that reported the applications. */
    size_t count; /**< Number of applications. */
} bigip_declared_list_view;

/**
 * Reads the path of each application of the Declarative API through an iControl REST
 * session. If the device changes during the read, the read fails. The result stays valid
 * after you free the session. Free it with bigip_declared_list_free(). The `status` output
 * is optional.
 */
const bigip_declared_list *bigip_session_declared_applications(
    const bigip_session *session, bigip_read_status *status, char **error);
/**
 * Reads the path of each application of the Declarative API through a REST driver. If the device
 * changes during the read, the read fails. Free the result with bigip_declared_list_free().
 * The providers give the password of the account, and can be NULL. The call can be NULL.
 */
bigip_result bigip_driver_declared_applications(const bigip_driver *driver, const bigip_providers *providers,
                                                const bigip_call *call, bigip_declared_list **list,
                                                bigip_error **error);
/** Frees a list. NULL is safe. */
void bigip_declared_list_free(const bigip_declared_list *list);
/** Copies the device and the number of applications. */
bool bigip_declared_list_info(const bigip_declared_list *list, bigip_declared_list_view *output);
/** Copies the path of one application. */
bool bigip_declared_list_path(const bigip_declared_list *list, size_t index, bigip_bytes *output);

/** One application as a device reports it now. */
typedef struct bigip_declared_read bigip_declared_read;

/** Application of a read. It is not the declaration that made the application. */
typedef struct {
    bigip_read_device device; /**< Device that reported the application. */
    bigip_bytes application; /**< Path of the application. */
    bigip_bytes settings; /**< JSON object with the other fields, or empty if the application does not exist. */
    size_t resource_count; /**< Number of objects. They can include objects that the device made. */
    bool exists; /**< False if the device does not have the application. */
    bool incomplete; /**< The device could not list the objects. The driver read only the declared objects. */
} bigip_declared_read_view;

/** Object that the device reports. */
typedef struct {
    bigip_bytes kind; /**< REST kind. */
    bigip_bytes path; /**< Full path. */
    bigip_bytes properties; /**< JSON object. It includes defaults and read-only fields. */
} bigip_declared_object;

/**
 * Reads one application through an iControl REST session. The read succeeds also if the
 * application does not exist. Free the result with bigip_declared_read_free(). The `status`
 * output is optional.
 */
const bigip_declared_read *bigip_session_declared_application(
    const bigip_session *session, const char *application, bigip_read_status *status, char **error);
/**
 * Reads one application through a REST driver. The read succeeds also if the application does not
 * exist. Free the result with bigip_declared_read_free().
 * The providers give the password of the account, and can be NULL. The call can be NULL.
 */
bigip_result bigip_driver_declared_application(const bigip_driver *driver, const bigip_providers *providers,
                                               const char *application, const bigip_call *call,
                                               bigip_declared_read **read, bigip_error **error);
/** Frees a read. NULL is safe. */
void bigip_declared_read_free(const bigip_declared_read *read);
/** Copies the state of the application. */
bool bigip_declared_read_info(const bigip_declared_read *read, bigip_declared_read_view *output);
/** Copies one object. */
bool bigip_declared_read_resource(const bigip_declared_read *read, size_t index, bigip_declared_object *output);

/** Difference between a declaration and what a device reports. */
typedef struct bigip_declared_comparison bigip_declared_comparison;

/**
 * Number of rows in each part of a comparison. If all are zero and `incomplete` is false, the
 * read confirmed the declaration.
 */
typedef struct {
    size_t missing; /**< Declared objects that the device does not report. */
    size_t unexpected; /**< Reported objects that are not in the declaration. */
    size_t unconfirmed; /**< Declared properties that the read did not confirm. */
    bool incomplete; /**< The device could not list the objects. Thus `unexpected` is zero, but other objects can exist. */
} bigip_declared_comparison_view;

/**
 * Why a read did not confirm a property. The device ignores a property that it does not
 * know, and then the property is not reported. BIGIP_DECLARED_ADDITIONAL means that the read
 * has all the declared entries and also other entries. BIGIP_DECLARED_KEPT means that the
 * replacement omits the property, and the read still has the previous value.
 */
typedef uint32_t bigip_declared_doubt;
enum { BIGIP_DECLARED_NOT_REPORTED = 1, BIGIP_DECLARED_DIFFERENT, BIGIP_DECLARED_ADDITIONAL,
       BIGIP_DECLARED_KEPT };

/** Declared property that a read did not confirm. */
typedef struct {
    bigip_declared_member resource; /**< Object. */
    bigip_bytes property; /**< Name of the property. */
    bigip_declared_doubt doubt; /**< Reason. */
} bigip_declared_unconfirmed;

/** Copies the number of rows. */
bool bigip_declared_comparison_counts(const bigip_declared_comparison *comparison,
                                      bigip_declared_comparison_view *output);
/** Copies one missing object. */
bool bigip_declared_comparison_missing(const bigip_declared_comparison *comparison, size_t index,
                                       bigip_declared_member *output);
/** Copies one unexpected object. */
bool bigip_declared_comparison_unexpected(const bigip_declared_comparison *comparison, size_t index,
                                          bigip_declared_member *output);
/** Copies one unconfirmed property. */
bool bigip_declared_comparison_unconfirmed(const bigip_declared_comparison *comparison, size_t index,
                                           bigip_declared_unconfirmed *output);

/** What prevents a plan on a device. */
typedef struct bigip_declared_check bigip_declared_check;

/** Device and result of a check. */
typedef struct {
    bigip_read_device device; /**< Device that the check read. */
    size_t blocker_count; /**< Number of blockers. */
    bool ready; /**< True if nothing prevents the plan. */
} bigip_declared_check_view;

/**
 * Why a plan cannot run now. BIGIP_DECLARED_UNQUALIFIED means that no test has proved a
 * write on this device and build. BIGIP_DECLARED_MISSING_PARTITION means that the device
 * would make the partition, and keep it after a deletion. BIGIP_DECLARED_SECRET means that
 * an object uses a secret, and the driver cannot get its value. BIGIP_DECLARED_OTHER_WRITERS
 * means that the caller did not set `only_writer`. Zero is another reason.
 */
typedef uint32_t bigip_declared_reason;
enum { BIGIP_DECLARED_UNQUALIFIED = 1, BIGIP_DECLARED_EXISTS, BIGIP_DECLARED_ABSENT,
       BIGIP_DECLARED_MISSING_PARTITION, BIGIP_DECLARED_MISSING_RESOURCE, BIGIP_DECLARED_SECRET,
       BIGIP_DECLARED_OTHER_WRITERS };

/** Reason that prevents a plan. */
typedef struct {
    bigip_bytes message; /**< Message for a person. */
    bigip_bytes partition; /**< Partition, for BIGIP_DECLARED_MISSING_PARTITION. */
    bigip_declared_member resource; /**< Object, for a missing resource or a secret. */
    bigip_declared_reason reason; /**< Reason. */
} bigip_declared_blocker;

/**
 * Finds what prevents a plan, through an iControl REST session. It changes nothing. Free the
 * result with bigip_declared_check_free(). The `status` output is optional.
 */
const bigip_declared_check *bigip_session_check_declared(
    const bigip_session *session, const bigip_declared_plan *plan, bigip_read_status *status, char **error);
/**
 * Finds what prevents a plan, through a REST driver. It changes nothing. Free the result with
 * bigip_declared_check_free().
 * The providers give the password of the account, and can be NULL. The call can be NULL.
 */
bigip_result bigip_driver_check_declared(const bigip_driver *driver, const bigip_providers *providers,
                                         const bigip_declared_plan *plan, const bigip_call *call,
                                         bigip_declared_check **check, bigip_error **error);
/** Frees a check and its comparison. NULL is safe. */
void bigip_declared_check_free(const bigip_declared_check *check);
/** Copies the device and the result. */
bool bigip_declared_check_info(const bigip_declared_check *check, bigip_declared_check_view *output);
/** Copies one blocker. */
bool bigip_declared_check_blocker(const bigip_declared_check *check, size_t index, bigip_declared_blocker *output);
/**
 * Returns the comparison of the previous declaration with the current application. It is
 * NULL if there is no previous declaration or the application does not exist. Do not free
 * it separately.
 */
const bigip_declared_comparison *bigip_declared_check_comparison(const bigip_declared_check *check);

/** Change that a device accepted. */
typedef struct bigip_declared_result bigip_declared_result;

/** Device, application and request of a change. */
typedef struct {
    bigip_read_device device; /**< Device that accepted the change. */
    bigip_bytes application; /**< Path of the application. */
    bigip_declared_action action; /**< Request that the device accepted. */
} bigip_declared_result_view;

/**
 * What goes wrong in a rehearsal. With BIGIP_DECLARED_REFUSE the device refuses the change. With
 * BIGIP_DECLARED_LOSE_RESPONSE it makes the change, and its response does not arrive.
 */
typedef uint32_t bigip_declared_fault;
enum { BIGIP_DECLARED_NO_FAULT = 0, BIGIP_DECLARED_REFUSE, BIGIP_DECLARED_LOSE_RESPONSE };

/**
 * Runs a plan on a device in memory, with the requests and checks of a real one. It does not
 * connect to a device. The device has the current declaration, or the previous declaration of the
 * plan if it is NULL. It accepts every declaration, so this does not prove that a BIG-IP device
 * does the same. The status and failure outputs are optional. Free a failure with
 * bigip_declared_failure_free().
 */
const bigip_declared_result *bigip_declared_rehearse(
    const bigip_declared_plan *plan, const bigip_declaration *current, bigip_declared_fault fault,
    bigip_read_status *status, char **error, const bigip_declared_failure **failure);
/** Frees a result and its comparison. NULL is safe. */
void bigip_declared_result_free(const bigip_declared_result *result);
/** Copies the device, the application and the request. */
bool bigip_declared_result_info(const bigip_declared_result *result, bigip_declared_result_view *output);
/**
 * Returns the comparison of the desired declaration with the application after the request.
 * It is NULL after a deletion. Do not free it separately.
 */
const bigip_declared_comparison *bigip_declared_result_comparison(const bigip_declared_result *result);

/** Application from a saved response, and its difference from a declaration. */
typedef struct bigip_declared_compared bigip_declared_compared;

/**
 * Compares a declaration with the JSON body of a response that you saved. It does not connect to
 * a device. Free the result with bigip_declared_compared_free(). The `failure` output is
 * optional.
 */
const bigip_declared_compared *bigip_declared_compare(
    const bigip_declaration *declaration, bigip_bytes response, char **error,
    const bigip_declared_failure **failure);
/** Frees a compared application. NULL is safe. */
void bigip_declared_compared_free(const bigip_declared_compared *compared);
/** Returns the application. Its device is empty. Do not free it separately. */
const bigip_declared_read *bigip_declared_compared_application(const bigip_declared_compared *compared);
/** Returns the comparison. Do not free it separately. */
const bigip_declared_comparison *bigip_declared_compared_comparison(const bigip_declared_compared *compared);

/** Why a declaration or a plan is not valid. Zero means that the failure is for a change. */
typedef uint32_t bigip_declaration_reason;
enum { BIGIP_DECLARATION_PATH = 1, BIGIP_DECLARATION_KIND, BIGIP_DECLARATION_RESPONSE_KIND,
       BIGIP_DECLARATION_PROPERTIES, BIGIP_DECLARATION_NAME, BIGIP_DECLARATION_READ_ONLY,
       BIGIP_DECLARATION_PARTITION, BIGIP_DECLARATION_SECRET, BIGIP_DECLARATION_DUPLICATE,
       BIGIP_DECLARATION_SETTING, BIGIP_DECLARATION_NO_DECLARATION, BIGIP_DECLARATION_APPLICATIONS,
       BIGIP_DECLARATION_SETTINGS, BIGIP_DECLARATION_NO_RESOURCES };

/**
 * What a failed change did. BIGIP_DECLARED_REFUSED means that a read shows the same application.
 * After BIGIP_DECLARED_UNCERTAIN, read the application before you do anything else. Zero means
 * that the failure is for a declaration.
 */
typedef uint32_t bigip_declared_outcome;
enum { BIGIP_DECLARED_BLOCKED = 1, BIGIP_DECLARED_REFUSED, BIGIP_DECLARED_UNCERTAIN, BIGIP_DECLARED_NOT_SENT };

/** How far the request of a failed change came. Zero means that the failure is for a declaration. */
typedef uint32_t bigip_declared_delivery;
enum { BIGIP_DELIVERY_NOT_SENT = 1, BIGIP_DELIVERY_MAYBE_DELIVERED, BIGIP_DELIVERY_ANSWERED };

/** Fields of an error. */
typedef struct {
    bigip_bytes application; /**< Path of the application of a change, or empty if nothing was sent. */
    size_t field_count; /**< Number of fields of a declaration error. */
    size_t blocker_count; /**< Number of blockers, for BIGIP_DECLARED_BLOCKED. */
    bigip_declaration_reason reason; /**< Reason for a declaration error. */
    bigip_declared_outcome outcome; /**< Outcome of a change. */
    bigip_declared_delivery delivery; /**< How far the request came. */
} bigip_declared_failure_view;

/** Value that the reason refers to, such as `kind`, `name` or `property`. It is never a secret. */
typedef struct {
    bigip_bytes name; /**< Name of the field. */
    bigip_bytes value; /**< Value of the field. */
} bigip_declared_field;

/** Frees a failure. NULL is safe. */
void bigip_declared_failure_free(const bigip_declared_failure *failure);
/** Copies the reason or the outcome. */
bool bigip_declared_failure_info(const bigip_declared_failure *failure, bigip_declared_failure_view *output);
/** Copies one field of a declaration error. */
bool bigip_declared_failure_field(const bigip_declared_failure *failure, size_t index, bigip_declared_field *output);
/** Copies one reason that prevented a change. */
bool bigip_declared_failure_blocker(const bigip_declared_failure *failure, size_t index,
                                    bigip_declared_blocker *output);
/**
 * Returns the application after BIGIP_DECLARED_UNCERTAIN. It is NULL if the application does not
 * exist or the read failed. Its device is empty. Do not free it separately.
 */
const bigip_declared_read *bigip_declared_failure_observed(const bigip_declared_failure *failure);

/** HTTP reply from a device. */
typedef struct bigip_rest_response bigip_rest_response;

/**
 * @anchor inspect_rest_c
 * Sends a read-only request to a route in the catalogue. An HTTP error status is also a
 * response. The function returns NULL if the request is not valid, the transport fails or
 * the device has the wrong identity. Free the response with bigip_rest_response_free().
 * See @ref c_rest_example for a full program.
 */
const bigip_rest_response *bigip_session_inspect_rest(
    const bigip_session *session, const bigip_rest_request *request, char **error);

/**
 * @anchor driver_inspect_rest_c
 * Sends a read-only request to a route in the catalogue through a REST driver. An HTTP error
 * status is also a response. Free the response with bigip_rest_response_free().
 * The providers give the password of the account, and can be NULL. The call can be NULL.
 * See @ref c_rest_example for a full program.
 */
bigip_result bigip_driver_inspect_rest(const bigip_driver *driver, const bigip_providers *providers,
                                       const bigip_rest_request *request, const bigip_call *call,
                                       bigip_rest_response **response, bigip_error **error);

/** Frees a response and its bytes. NULL is safe. */
void bigip_rest_response_free(const bigip_rest_response *response);

/** Returns the HTTP status, or zero for NULL. */
uint16_t bigip_rest_response_status(const bigip_rest_response *response);

/** Returns the original bytes of the body. */
bigip_bytes bigip_rest_response_body(const bigip_rest_response *response);

/** Returns the number of headers. A name that occurs more than once counts each time. */
size_t bigip_rest_response_header_count(const bigip_rest_response *response);

/** Copies one header. */
bool bigip_rest_response_header(const bigip_rest_response *response, size_t index, bigip_rest_header *header);

/**
 * Kind of an argument. An argument in a block is between a BIGIP_TMSH_BEGIN and a
 * BIGIP_TMSH_END, which tmsh writes as braces.
 */
typedef uint32_t bigip_tmsh_argument_kind;
enum { BIGIP_TMSH_WORD = 1, BIGIP_TMSH_BEGIN, BIGIP_TMSH_END, BIGIP_TMSH_SECRET };

/**
 * One part of a tmsh request after the component and the name. The library puts the necessary
 * quotes around a word, so a word is always one value, also if it contains a space or a brace.
 */
typedef struct {
    bigip_tmsh_argument_kind kind; /**< Kind of the argument. */
    const char *word; /**< Name, option or value, for BIGIP_TMSH_WORD. */
    const bigip_secret_token *token; /**< Secret after an option such as `password`, for BIGIP_TMSH_SECRET. */
} bigip_tmsh_argument;

/** What a query reads: the configuration, the state or the manual page of a component. */
typedef uint32_t bigip_tmsh_action;
enum { BIGIP_TMSH_LIST = 1, BIGIP_TMSH_SHOW, BIGIP_TMSH_HELP };

/**
 * Read of one tmsh component. Without a name and a pattern, it reads the objects in all folders.
 * If `name` has `*`, `?`, `[` or `]`, the library refuses it. Use `pattern` for that.
 */
typedef struct {
    bigip_tmsh_action action; /**< What to read. */
    const char *component; /**< Component such as `ltm pool`, a module such as `ltm`, or `/` for all modules. */
    const char *folder; /**< Full path of the folder to read, with the folders below it. NULL means all folders. */
    const char *name; /**< Name or full path of one object, or NULL. */
    const char *pattern; /**< Pattern for names, such as `/Common/web*`, or NULL. */
    const bigip_tmsh_argument *arguments; /**< Arguments, such as a property, or NULL if the count is zero. */
    size_t argument_count; /**< Number of arguments. */
    bool without_defaults; /**< Leave out each setting that has its default value. */
} bigip_tmsh_query;

/** Verb that changes a device. The device decides if a component accepts it. */
typedef uint32_t bigip_tmsh_verb;
enum { BIGIP_TMSH_CP = 1, BIGIP_TMSH_CREATE, BIGIP_TMSH_DELETE, BIGIP_TMSH_GENERATE, BIGIP_TMSH_INSTALL,
       BIGIP_TMSH_LOAD, BIGIP_TMSH_MODIFY, BIGIP_TMSH_MV, BIGIP_TMSH_PUBLISH, BIGIP_TMSH_RESET_STATS,
       BIGIP_TMSH_RESTART, BIGIP_TMSH_REVOKE, BIGIP_TMSH_RUN, BIGIP_TMSH_SAVE, BIGIP_TMSH_SEND_MAIL,
       BIGIP_TMSH_START, BIGIP_TMSH_STOP, BIGIP_TMSH_UNINSTALL,
       BIGIP_TMSH_REBOOT, /**< Restarts the device. It has no component. */
       BIGIP_TMSH_SHUTDOWN, /**< Stops the device. It has no component. */
       BIGIP_TMSH_SAVE_TO_FILE /**< Writes the output of `query` to `file` on the device. It has no component. */ };

/** One tmsh command that can change a device. Set the members that a verb does not use to NULL. */
typedef struct {
    bigip_tmsh_verb verb; /**< Verb. */
    const char *component; /**< Component, such as `ltm pool`. */
    const char *name; /**< Name or full path of one object, or NULL. */
    const char *pattern; /**< Pattern for the names of **all** the objects to change, or NULL. */
    const bigip_tmsh_argument *arguments; /**< Arguments, or NULL if the count is zero. */
    size_t argument_count; /**< Number of arguments. */
    const bigip_tmsh_query *query; /**< Read for BIGIP_TMSH_SAVE_TO_FILE. */
    const char *file; /**< Name of a new file in `/shared`, for BIGIP_TMSH_SAVE_TO_FILE. */
} bigip_tmsh_command;

/** Output of tmsh. */
typedef struct bigip_tmsh_output bigip_tmsh_output;

/** Parts of an output. */
typedef struct {
    bigip_bytes text; /**< Text as tmsh wrote it. After a query, it has no warnings. */
    size_t warning_count; /**< Number of warnings, for example that a component is deprecated. */
    size_t option_count; /**< Number of options that the library added and the component accepted. */
    size_t entry_count; /**< Number of objects. */
    bool has_entries; /**< False if the text is a table or other text, and not a list of objects. */
} bigip_tmsh_output_view;

/** One object in an output. */
typedef struct {
    bigip_bytes header; /**< Text before the brace, such as `ltm pool web`. */
    bigip_bytes name; /**< Name with its folder. It is empty if the object has no name. */
    bigip_bytes body; /**< Text in the braces. For an iRule, this is its source. */
    size_t setting_count; /**< Number of settings in the body. The source of an iRule has no settings. */
} bigip_tmsh_entry;

/** One setting of an object, as tmsh writes it. */
typedef struct {
    bigip_bytes name; /**< Name of the setting. */
    bigip_bytes value; /**< Value. A list or a group has its braces. */
} bigip_tmsh_setting;

/**
 * Reads any tmsh component: its configuration, its state or its manual page. The session can use
 * SSH, iControl REST or your own driver. An archive has no tmsh.
 * See the @ref c_tmsh_change_example "C tmsh example".
 * @param session Open session.
 * @param query What to read. It cannot have a secret.
 * @param error Optional output for a message.
 * @return Output to free with bigip_tmsh_output_free(), or NULL.
 */
const bigip_tmsh_output *bigip_session_tmsh(const bigip_session *session, const bigip_tmsh_query *query,
                                            char **error);
/**
 * Reads through a connection that can also change the device. See bigip_session_tmsh().
 * @param writer Connection.
 * @param query What to read.
 * @param error Optional output for a message.
 * @return Output to free with bigip_tmsh_output_free(), or NULL.
 */
const bigip_tmsh_output *bigip_writer_tmsh(const bigip_writer *writer, const bigip_tmsh_query *query,
                                           char **error);
/**
 * Reads any tmsh component through a tmsh driver: its configuration, its state or its manual page.
 * The query cannot have a secret. Free the output with bigip_tmsh_output_free().
 * The providers give the password of the account, and can be NULL. The call can be NULL.
 * See the @ref c_tmsh_change_example "C tmsh example".
 */
bigip_result bigip_driver_tmsh_read(const bigip_driver *driver, const bigip_providers *providers,
                                    const bigip_tmsh_query *query, const bigip_call *call,
                                    bigip_tmsh_output **output, bigip_error **error);
/** Frees an output. NULL is safe. */
void bigip_tmsh_output_free(const bigip_tmsh_output *output);
/** Copies the text and the counts of an output. */
bool bigip_tmsh_output_info(const bigip_tmsh_output *output, bigip_tmsh_output_view *view);
/** Copies one warning. */
bool bigip_tmsh_output_warning(const bigip_tmsh_output *output, size_t index, bigip_bytes *warning);
/** Copies one option that the library added. Without `raw`, tmsh can round a number. */
bool bigip_tmsh_output_option(const bigip_tmsh_output *output, size_t index, bigip_bytes *option);
/** Copies one object. */
bool bigip_tmsh_output_entry(const bigip_tmsh_output *output, size_t index, bigip_tmsh_entry *entry);
/** Copies one setting of the object at index `entry`. */
bool bigip_tmsh_output_setting(const bigip_tmsh_output *output, size_t entry, size_t index,
                               bigip_tmsh_setting *setting);

/**
 * How far a change came: zero after a success, BIGIP_DELIVERY_NOT_SENT, BIGIP_DELIVERY_ANSWERED if
 * the device refused it, or BIGIP_DELIVERY_MAYBE_DELIVERED if the result is not known. Then read
 * the objects before you send another change.
 */
typedef uint32_t bigip_tmsh_delivery;

/** What the device does with a transaction or a configuration: find the errors, or make all the changes. */
typedef uint32_t bigip_tmsh_mode;
enum { BIGIP_TMSH_VALIDATE = 1, BIGIP_TMSH_APPLY };

/**
 * Runs one tmsh command one time. It does not read the objects before or after, and it does not
 * save the configuration. To save it, run BIGIP_TMSH_SAVE with the component `sys config`.
 *
 * Only SSH permits a command with a secret, because iControl REST would show the value in the
 * process list of the device. The resolver of the writer gives the value of a token.
 * @param writer Connection.
 * @param command Command to run.
 * @param limit_seconds Longest time for the command, or zero for 30 seconds. Over iControl REST, a
 *     request also has the limit of its connection.
 * @param delivery Optional output that tells how far the change came.
 * @param error Optional output for a message.
 * @return Output to free with bigip_tmsh_output_free(), which has only text, or NULL.
 */
const bigip_tmsh_output *bigip_tmsh_run(const bigip_writer *writer, const bigip_tmsh_command *command,
                                        double limit_seconds, bigip_tmsh_delivery *delivery, char **error);
/**
 * Runs commands in one transaction. Each one must create, modify or delete one object. If the
 * device refuses the transaction, nothing changed.
 * @param writer Connection.
 * @param commands Array with one command or more.
 * @param count Number of commands.
 * @param mode Only find the errors, or make the changes.
 * @param limit_seconds Longest time, or zero for 30 seconds.
 * @param delivery Optional output that tells how far the change came.
 * @param error Optional output for a message.
 * @return True if the device accepted the transaction.
 */
bool bigip_tmsh_transaction(const bigip_writer *writer, const bigip_tmsh_command *commands, size_t count,
                            bigip_tmsh_mode mode, double limit_seconds, bigip_tmsh_delivery *delivery,
                            char **error);
/**
 * Merges configuration text, such as the stanzas of an SCF, into the running configuration. This is
 * the way to send an iRule. To change the text of one object, use bigip_tmsh_edit().
 *
 * Over iControl REST, and for an account whose login shell is tmsh, the text is also in the process
 * list of the device for a short time. Do not send a secret there.
 * @param writer Connection.
 * @param configuration UTF-8 text.
 * @param mode Only find the errors, or make the changes.
 * @param limit_seconds Longest time, or zero for 30 seconds.
 * @param delivery Optional output that tells how far the change came.
 * @param error Optional output for a message.
 * @return True if the device accepted the text.
 */
bool bigip_tmsh_merge(const bigip_writer *writer, bigip_bytes configuration, bigip_tmsh_mode mode,
                      double limit_seconds, bigip_tmsh_delivery *delivery, char **error);

/**
 * Runs one tmsh command one time through a tmsh driver. It does not read the objects before or
 * after, and it does not save the configuration. To save it, run BIGIP_TMSH_SAVE with the
 * component `sys config`.
 *
 * After a failure, bigip_error_delivery() tells how far the change came. If it is
 * `maybe-delivered`, read the objects before you send another change. The end of the call does not
 * stop a change that was sent.
 *
 * Only SSH permits a command with a secret, because iControl REST would show the value in the
 * process list of the device. The resolver of the providers gives the value of a token.
 * @param driver tmsh driver.
 * @param providers Password of the account and the resolver of secrets, or NULL.
 * @param command Command to run.
 * @param limit_seconds Longest time for the command, or zero for 30 seconds. Over iControl REST, a
 *     request also has the limit of its connection.
 * @param call Limit and cancellation of the wait, or NULL.
 * @param output Output with only text. Free it with bigip_tmsh_output_free().
 * @param error Optional output for the error.
 */
bigip_result bigip_driver_tmsh_run(const bigip_driver *driver, const bigip_providers *providers,
                                   const bigip_tmsh_command *command, double limit_seconds,
                                   const bigip_call *call, bigip_tmsh_output **output, bigip_error **error);
/**
 * Runs commands in one transaction, as bigip_driver_tmsh_run() does. Each one must create, modify or
 * delete one object. If the device refuses the transaction, nothing changed. The mode only finds the
 * errors, or makes the changes.
 */
bigip_result bigip_driver_tmsh_transaction(const bigip_driver *driver, const bigip_providers *providers,
                                           const bigip_tmsh_command *commands, size_t count,
                                           bigip_tmsh_mode mode, double limit_seconds,
                                           const bigip_call *call, bigip_error **error);
/**
 * Merges configuration text in UTF-8, such as the stanzas of an SCF, into the running
 * configuration, as bigip_driver_tmsh_run() does. This is the way to send an iRule. A merge does not
 * remove a member of a list. To edit one object, read it with `without_defaults`, change the text,
 * and merge it.
 *
 * Over iControl REST, and for an account whose login shell is tmsh, the text is also in the process
 * list of the device for a short time. Do not send a secret there.
 */
bigip_result bigip_driver_tmsh_merge(const bigip_driver *driver, const bigip_providers *providers,
                                     bigip_bytes configuration, bigip_tmsh_mode mode, double limit_seconds,
                                     const bigip_call *call, bigip_error **error);

/** Place for the new text of an object. It is valid only during the call of the edit function. */
typedef struct bigip_tmsh_new_text bigip_tmsh_new_text;

/** Copies the new text, which is UTF-8. Returns false if an argument is not correct. */
bool bigip_tmsh_new_text_set(bigip_tmsh_new_text *result, const void *data, size_t length);

/**
 * Changes the text of one object. There are three answers:
 *
 * - Change the object: give the full new text to bigip_tmsh_new_text_set(), and return true.
 * - Change nothing: return true, and set no text.
 * - Stop with an error: return false.
 *
 * The text is valid only during the call. A C++ exception or longjmp() must not leave the function.
 */
typedef bool (*bigip_tmsh_edit_function)(void *context, bigip_bytes text, bigip_tmsh_new_text *result);

/**
 * Changes the text of one object, as the `edit` command of tmsh does. It reads the object without
 * the default values, calls your function one time, and merges the new text. If the text is the
 * same, it sends nothing. A merge does not remove a member of a list. Another user can change the
 * object between the read and the merge. The rule of bigip_tmsh_merge() for a secret applies.
 * @param writer Connection.
 * @param component Component, such as `ltm pool`.
 * @param name Name of one object.
 * @param mode Only find the errors, or make the changes.
 * @param function Function that gives the new text.
 * @param context Pointer for the function.
 * @param limit_seconds Longest time for the merge, or zero for 30 seconds.
 * @param changed Optional output: true if the library sent a new text and the device accepted it.
 * @param delivery Optional output that tells how far the change came.
 * @param error Optional output for a message.
 * @return True after a success, also if there was nothing to change.
 */
bool bigip_tmsh_edit(const bigip_writer *writer, const char *component, const char *name, bigip_tmsh_mode mode,
                     bigip_tmsh_edit_function function, void *context, double limit_seconds, bool *changed,
                     bigip_tmsh_delivery *delivery, char **error);

#ifdef __cplusplus
}
#endif
#endif

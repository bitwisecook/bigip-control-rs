// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_TRANSPORT_H
#define TCL_LSP_BIGIP_BINDING_TRANSPORT_H

#include "call.h"
#include "secret.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Transport layer: the connection settings, sessions and writers, and the iControl REST exchange
 * that you write with your own HTTP client.
 * The rules of bigip.h for memory and errors apply. Include bigip.h to get all the layers.
 */

/** Read-only connection to a device. */
typedef struct bigip_session bigip_session;

/** Connection settings for SSH. All strings are necessary. */
typedef struct {
    const char *host; /**< Management address or DNS name. */
    const char *username; /**< SSH account. */
    const char *password; /**< SSH password. */
    const char *known_hosts; /**< Path of an OpenSSH known-hosts file. It must contain the host key. */
    uint16_t port; /**< Zero selects 22. */
} bigip_ssh_options;

/**
 * Makes a read-only tmsh session over SSH. The connection opens at the first read. The
 * library copies the options. Free the session with bigip_session_free().
 * See @ref c_tmsh_example for a full program.
 */
const bigip_session *bigip_session_open_ssh(const bigip_ssh_options *options, char **error);

/** Connection settings for HTTPS. Each request has a time limit of 30 seconds. */
typedef struct {
    const char *host; /**< Management address or DNS name. */
    const char *username; /**< BIG-IP account. */
    const char *password; /**< Account password. */
    uint16_t port; /**< Zero selects 443. */
    bool insecure; /**< True disables the validation of the server certificate. */
} bigip_rest_options;

/**
 * Opens a read-only iControl REST session and reads the identity of the device. Free the
 * session with bigip_session_free().
 */
const bigip_session *bigip_session_open_rest(const bigip_rest_options *options, char **error);

/**
 * @anchor tmsh_over_https_c
 * Opens a read-only session that runs tmsh through iControl REST. Free the session with
 * bigip_session_free(). See @ref c_tmsh_example.
 */
const bigip_session *bigip_session_open_tmsh_rest(const bigip_rest_options *options, char **error);

/** One HTTP header. Its bytes belong to the response. */
typedef struct {
    bigip_bytes name; /**< Header name. */
    bigip_bytes value; /**< Value of the header, as the device sent it. */
} bigip_rest_header;

/** Closes a session. Read results and samples stay valid. NULL is safe. */
void bigip_session_free(const bigip_session *session);

/**
 * Connection that can change a device. It is not a bigip_session, which can only read. Only the
 * writer has the secret resolver.
 */
typedef struct bigip_writer bigip_writer;

/**
 * Opens an iControl REST connection that can write, and reads the identity of the device. The
 * library copies the options.
 * @param options Connection settings. The value of a secret goes to the device in the body of an
 *     HTTPS request, so use `insecure` only for a test.
 * @param secrets Resolver for the secrets that this connection writes, or NULL.
 * @param error Optional output for a message.
 * @return Writer to free with bigip_writer_free(), or NULL.
 */
const bigip_writer *bigip_writer_open_rest(const bigip_rest_options *options,
                                           const bigip_secret_resolver *secrets, char **error);

/**
 * Makes a writer that runs tmsh over SSH. The connection opens at the first write. The value of a
 * secret goes to the standard input of tmsh, and never in a command.
 * @param options Connection settings. The library copies them.
 * @param secrets Resolver for the secrets that this connection writes, or NULL.
 * @param error Optional output for a message.
 * @return Writer to free with bigip_writer_free(), or NULL.
 */
const bigip_writer *bigip_writer_open_ssh(const bigip_ssh_options *options,
                                          const bigip_secret_resolver *secrets, char **error);

/**
 * iControl REST request that your driver sends. It is valid only during the call of the function.
 * The body can contain the value of a secret, so do not write it to a log.
 */
typedef struct {
    const char *method; /**< HTTP method, such as `GET`. */
    const char *target; /**< Path and query, without the host. */
    const bigip_rest_header *headers; /**< Headers. First contact includes protected Authorization. */
    size_t header_count; /**< Number of headers. */
    bigip_bytes body; /**< Body. It is empty for a read. */
} bigip_rest_message;

/** Place for the answer that a driver gives. It is valid only during the call of the function. */
typedef struct bigip_rest_answer bigip_rest_answer;

/** Sets the HTTP status, which is necessary. Returns false if it is not from 100 to 999. */
bool bigip_rest_answer_set_status(bigip_rest_answer *answer, uint16_t status);

/**
 * Copies one header from NUL-terminated name and value byte strings.
 * Repeated names keep their values in the order added. Returns false for an invalid header.
 */
bool bigip_rest_answer_add_header(bigip_rest_answer *answer, const char *name, const char *value);

/** Copies bytes to the end of the body. Returns false if an argument is not correct. */
bool bigip_rest_answer_add_body(bigip_rest_answer *answer, const void *data, size_t length);

/**
 * Sends one request one time with your HTTP client, and gives the answer. There are two results:
 *
 * - The device answered, with any status: give the answer to the functions above, and return true.
 * - There is no answer: return false. The library then reports that the result is not known.
 *
 * Add the credentials and a time limit, and do not follow a redirect. The library calls the function
 * in the thread that uses the session or the writer. A C++ exception or longjmp() must not leave the
 * function.
 */
typedef bool (*bigip_exchange_function)(void *context, const bigip_rest_message *request,
                                           bigip_rest_answer *answer);

/**
 * iControl REST driver that you write. Give it to a session or a writer. They share the driver, so
 * you can free your pointer immediately after the call. If more than one thread uses them, the
 * function must permit this.
 */
typedef struct bigip_exchange bigip_exchange;

/**
 * @anchor rest_driver_c
 * Makes a driver from your function. The library makes each request, and decodes and checks each
 * answer.
 * @param send Sends one request.
 * @param context First argument of the function. It can be NULL.
 * @param release Frees the context after its last use, or NULL. The library calls it when you
 *     free the driver and each object that shares it, in the thread that frees the last one.
 * @param error Optional output for a message.
 * @return Driver to free with bigip_exchange_free(), or NULL. After a failure, the context is
 *     still yours.
 *
 * See @ref c_driver_example for a full program.
 */
const bigip_exchange *bigip_exchange_new(bigip_exchange_function send, void *context,
                                               void (*release)(void *context), char **error);

/** Frees a driver. An object that shares it can continue to use it. NULL is safe. */
void bigip_exchange_free(const bigip_exchange *driver);

/**
 * Records whether your function verifies the certificate of the appliance. The library sends a
 * request with a secret only through a driver that does, because another host could read it. A new
 * driver does not. NULL is safe.
 * @param driver Driver.
 * @param verifies True if your function verifies the certificate, or the appliance is in this process.
 */
void bigip_exchange_set_verifies_tls(const bigip_exchange *driver, bool verifies);

/**
 * Runs one request of the binding protocol over your driver, in this process. It is for a binding in
 * another language, which already has its own types for the reply.
 * @param driver Driver.
 * @param request JSON request, as for bigip_invoke(), but the `input` has no `driver`. The operation
 *     must be for one device. The legacy operations of an estate need a driver of the
 *     library. The request can contain the value of a secret, so overwrite it after the call.
 * @return JSON reply, which also has each error. Free it with bigip_parse_error_free(). NULL if an
 *     argument is NULL or the library has a fault.
 */
char *bigip_exchange_invoke(const bigip_exchange *driver, const char *request);

/**
 * Opens a read-only session that uses your driver, and reads the identity of the device. Free the
 * session with bigip_session_free().
 */
const bigip_session *bigip_session_open_driver(const bigip_exchange *driver, char **error);

/**
 * Opens a writer that uses your driver, and reads the identity of the device.
 * @param driver Driver.
 * @param secrets Resolver for the secrets that this connection writes, or NULL. The library puts the
 *     value in the body of the request.
 * @param error Optional output for a message.
 * @return Writer to free with bigip_writer_free(), or NULL.
 */
const bigip_writer *bigip_writer_open_driver(const bigip_exchange *driver,
                                             const bigip_secret_resolver *secrets, char **error);

/** Frees a writer. NULL is safe. */
void bigip_writer_free(const bigip_writer *writer);

#ifdef __cplusplus
}
#endif
#endif

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_SECRET_H
#define TCL_LSP_BIGIP_BINDING_SECRET_H

#include "call.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Secret service: tokens, resolvers, secret maps and agents. More than one layer uses it.
 * The rules of bigip.h for memory and errors apply. Include bigip.h to get all the layers.
 */

/**
 * Says which secret a field uses, without its value. In the JSON of a manifest, write
 * `{"secret": "checkout-probe"}` in place of the value. The other fields have the same names.
 */
typedef struct {
    const char *secret; /**< Name of the secret, or its location if there is a source. */
    const char *source; /**< Name of the source with the location, or NULL. */
    const char *version; /**< Version of the secret. NULL lets the store select it. */
} bigip_secret_token;

/** Why a secret is not available, or why it is not on the device. */
typedef uint32_t bigip_secret_reason;
enum {
    BIGIP_SECRET_OK = 0, /**< The function succeeded. */
    BIGIP_SECRET_UNKNOWN, /**< The map has no secret with this name. */
    BIGIP_SECRET_UNKNOWN_SOURCE, /**< The map has no source with this name. */
    BIGIP_SECRET_NOT_ALLOWED, /**< The source does not permit this application to use this location. */
    BIGIP_SECRET_INVALID_LOCATION, /**< The location has an empty, `.` or `..` part. */
    BIGIP_SECRET_INVALID_TOKEN, /**< The token has text that is not permitted. */
    BIGIP_SECRET_NO_RESOLVER, /**< The writer has no resolver, or the agent has none for the kind of the source. */
    BIGIP_SECRET_NOT_FOUND, /**< The resolver does not have the secret. */
    BIGIP_SECRET_RESOLVER_FAILED, /**< The resolver failed. */
    BIGIP_SECRET_INVALID_VALUE, /**< The value is empty, is not text or starts with `$M$`. */
    BIGIP_SECRET_NOT_WRITTEN, /**< The writer did not send the change, for example because there is no such object. */
    BIGIP_SECRET_REFUSED, /**< The device refused the change. */
    BIGIP_SECRET_UNCERTAIN, /**< The device possibly has the value. Read the object before you write again. */
    BIGIP_SECRET_UNCONFIRMED, /**< The device accepted the value, but the read after the write failed. */
    BIGIP_SECRET_NOT_ENCRYPTED, /**< The device shows the value as clear text. Replace the secret at its source. */
    BIGIP_SECRET_INVALID_ARGUMENT /**< An argument is NULL or is not correct. */
};

/** Returns the name of a reason, such as `not_allowed`, or NULL. Do not free it. */
const char *bigip_secret_reason_name(bigip_secret_reason reason);

/** Value of one secret. */
typedef struct bigip_secret_value bigip_secret_value;

/** Returns the bytes of a secret. They have no NUL byte at the end. */
bigip_bytes bigip_secret_value_bytes(const bigip_secret_value *value);

/** Overwrites the secret and frees its memory. NULL is safe. */
void bigip_secret_value_free(const bigip_secret_value *value);

/** Setting of a source, such as its address or its role. */
typedef struct {
    const char *name; /**< Name of the field in the map. */
    const char *value; /**< Value as text. */
} bigip_secret_setting;

/**
 * What a resolver needs to get one secret. Without a map, the location is the text of the token,
 * and the kind, the application and the settings are empty.
 */
typedef struct {
    const char *source; /**< Name of the source in the token or in the map, or empty text. */
    const char *kind; /**< Kind of the source in the map, such as `vault`. */
    const char *location; /**< Where the secret is, such as its path in a store or its name. */
    const char *version; /**< Version to get. NULL lets the store select it. */
    const char *application; /**< Application that uses the secret. */
    const bigip_secret_setting *settings; /**< Other fields of the source, in lexical order. */
    size_t setting_count; /**< Number of settings. */
} bigip_secret_lookup;

/** Returns the value of a setting, or NULL if the source does not have it. */
const char *bigip_secret_lookup_setting(const bigip_secret_lookup *lookup, const char *name);

/**
 * Gets secrets from one place, such as a store or a file. Give it to a writer, an agent or a
 * chain. They share the resolver, so you can free your pointer immediately after the call. If
 * more than one thread uses a resolver from bigip_secret_resolver_new(), its function must permit
 * this.
 */
typedef struct bigip_secret_resolver bigip_secret_resolver;

/** Place for the value that a function gives. It is valid only during the call of the function. */
typedef struct bigip_secret_answer bigip_secret_answer;

/**
 * Copies a secret into memory that the library overwrites before it frees it. Overwrite your
 * own copy. Returns false if an argument is not correct.
 */
bool bigip_secret_answer_set(bigip_secret_answer *answer, const void *data, size_t length);

/**
 * Gets one secret from your store. There are three answers:
 *
 * - The store has the secret: give the value to bigip_secret_answer_set(), and return true.
 * - The store does not have the secret: return true, and set no value. A chain then asks the next
 *   resolver.
 * - The store cannot answer: return false.
 *
 * The library calls the function one time for each secret, in the thread that asks for it. The
 * lookup is valid only during the call. Use a time limit for each request to the store. A C++
 * exception or longjmp() must not leave the function.
 */
typedef bool (*bigip_secret_resolver_function)(void *context, const bigip_secret_lookup *lookup,
                                               bigip_secret_answer *answer);

/**
 * @anchor secret_resolver_c
 * Makes a resolver from your function.
 * @param resolve Gets one secret.
 * @param context First argument of the function. It can be NULL.
 * @param release Frees the context after its last use, or NULL. The library calls it when you
 *     free the resolver and each object that shares it, in the thread that frees the last one.
 * @param error Optional output for a message.
 * @return Resolver to free with bigip_secret_resolver_free(), or NULL. After a failure, the
 *     context is still yours.
 *
 * See @ref c_write_secret_example for a full program.
 */
const bigip_secret_resolver *bigip_secret_resolver_new(bigip_secret_resolver_function resolve, void *context,
                                                       void (*release)(void *context), char **error);

/**
 * Makes a resolver for the environment variables of the program. The secret `checkout-probe` is in
 * `CHECKOUT_PROBE`, and `kv/shop/api#key` is in `KV_SHOP_API_KEY`. The prefix, such as `SHOP_`,
 * goes in front of each name, and can be NULL. Use one if a person that you do not trust can
 * write the tokens. Free the resolver with bigip_secret_resolver_free().
 */
const bigip_secret_resolver *bigip_secret_resolver_env(const char *prefix, char **error);

/**
 * Makes a resolver for a `.env` file, with the same names as bigip_secret_resolver_env(). It reads
 * the file for each secret. Make sure that only your account can read the file. Free the resolver
 * with bigip_secret_resolver_free().
 *
 * A line is `NAME=value`, also after `export`. A `#` starts a comment at the start of a line or
 * after a space. Text between single quotes is used as it is. Text between double quotes can have
 * a backslash before `n`, `r`, `t`, `$`, a double quote or a backslash. A `$` has no special
 * meaning, and a value is always on one line. The last line with a name wins.
 */
const bigip_secret_resolver *bigip_secret_resolver_dotenv(const char *path, const char *prefix, char **error);

/**
 * Makes a resolver for a file with one `name=value` on each line. The name is the exact text of
 * the token. The value is all the text after the first `=`, without the spaces at its start and
 * end. Quotes have no special meaning. The last line with a name wins. The resolver reads the file
 * for each secret. Make sure that only your account can read it. Free the resolver with
 * bigip_secret_resolver_free().
 */
const bigip_secret_resolver *bigip_secret_resolver_key_value(const char *path, char **error);

/**
 * Makes a resolver for the arguments of main(). It copies the secrets and ignores `argv[0]`. An
 * argument is `--secret NAME=VALUE` or `--secret=NAME=VALUE`, and the name is the exact text of
 * the token. The last argument with a name wins, and `--` ends the arguments that this reads. Free
 * the resolver with bigip_secret_resolver_free().
 *
 * Other users of the computer can see the arguments of a program, so use this only for a test.
 */
const bigip_secret_resolver *bigip_secret_resolver_arguments(int argc, char *const *argv, char **error);

/**
 * Makes a resolver that asks other resolvers in order, and gives the first value. It asks the next
 * one only if a resolver does not have the secret. A resolver that fails stops the search, because
 * the next one can have an old value. Free the chain with bigip_secret_resolver_free().
 */
const bigip_secret_resolver *bigip_secret_resolver_chain(const bigip_secret_resolver *const *resolvers,
                                                         size_t count, char **error);

/** Frees a resolver. An object that shares it can continue to use it. NULL is safe. */
void bigip_secret_resolver_free(const bigip_secret_resolver *resolver);

/**
 * Asks a resolver for one secret, and returns its answer without a check of the value. The reason
 * is optional. If a built-in resolver fails, the message has its cause, such as the number of an
 * incorrect line. Use this in your own resolver. Free the value with bigip_secret_value_free().
 */
const bigip_secret_value *bigip_secret_resolver_resolve(const bigip_secret_resolver *resolver,
    const bigip_secret_lookup *lookup, bigip_secret_reason *reason, char **error);

/**
 * Gets the value of a token as a writer does. It refuses a value that BIG-IP would not read as a
 * secret. Use this if your program sends secrets to the device itself. The reason is optional.
 * Free the value with bigip_secret_value_free() immediately after the request.
 */
const bigip_secret_value *bigip_secret_resolver_get(const bigip_secret_resolver *resolver,
    const bigip_secret_token *token, bigip_secret_reason *reason, char **error);

/**
 * How a device shows a field after the write. BIGIP_SECRET_STATE_ENCRYPTED means that it shows
 * text that it encrypted with its master key. BIGIP_SECRET_STATE_NOT_SHOWN means that it accepted
 * the change, but does not show the field. REST also ignores a field that the object does not
 * have, so examine the name of the field. Zero means that the write failed.
 */
typedef uint32_t bigip_secret_state;
enum { BIGIP_SECRET_STATE_ENCRYPTED = 1, BIGIP_SECRET_STATE_NOT_SHOWN };

/**
 * Says where an agent gets each secret, and which application can use it. You maintain the map
 * on the agent. It has no secret value.
 */
typedef struct bigip_secret_map bigip_secret_map;

/**
 * @anchor secret_map_c
 * Reads a secret map from TOML text. An error does not repeat the text, because the text can
 * have a secret in the wrong place. Free the map with bigip_secret_map_free().
 * See @ref c_secrets_example for a full program.
 */
const bigip_secret_map *bigip_secret_map_parse(const char *text, char **error);

/** Frees a map and its text. NULL is safe. */
void bigip_secret_map_free(const bigip_secret_map *map);

/** Source in a secret map. */
typedef struct {
    const char *name; /**< Name that a token uses. */
    const char *kind; /**< Kind, such as `vault`. It selects the resolver of the agent. */
} bigip_secret_map_source;

/** Copies one source. The first index is 0. */
bool bigip_secret_map_source_at(const bigip_secret_map *map, size_t index, bigip_secret_map_source *output);

/** Returns a name that a token can use without a source, or NULL after the last name. */
const char *bigip_secret_map_name_at(const bigip_secret_map *map, size_t index);

/**
 * Returns the map as a JSON object. Put it in the `agents` object of a fixture document, with
 * the name of its authority. The checks then refuse a secret that this agent does not supply.
 */
const char *bigip_secret_map_json(const bigip_secret_map *map);

/**
 * Finds the source and the location of a token. It does not connect to the source. The reason
 * is optional. Free the lookup with bigip_secret_lookup_free().
 */
const bigip_secret_lookup *bigip_secret_map_lookup(const bigip_secret_map *map, const char *application,
    const bigip_secret_token *token, bigip_secret_reason *reason, char **error);

/** Frees a lookup from bigip_secret_map_lookup(), and its strings. NULL is safe. */
void bigip_secret_lookup_free(const bigip_secret_lookup *lookup);

/** Resolver of an agent for one kind of source. */
typedef struct {
    const char *kind; /**< Kind in the map, such as `vault`. */
    const bigip_secret_resolver *resolver; /**< Resolver for the sources of this kind. */
} bigip_secret_agent_resolver;

/**
 * Secret map with a resolver for each kind of source. Use it in a program that writes for more
 * than one application.
 */
typedef struct bigip_secret_agent bigip_secret_agent;

/**
 * @anchor secret_agent_c
 * Makes an agent. It copies the map and the array, so you can free them. Free the agent with
 * bigip_secret_agent_free(). See @ref c_secrets_example for a full program.
 */
const bigip_secret_agent *bigip_secret_agent_new(const bigip_secret_map *map,
    const bigip_secret_agent_resolver *resolvers, size_t count, char **error);

/** Frees an agent. Its resolvers for an application stay valid. NULL is safe. */
void bigip_secret_agent_free(const bigip_secret_agent *agent);

/**
 * Makes the resolver for a writer that writes for one application. If the agent refuses a secret,
 * bigip_write_secret() gives the reason of the agent. In a chain, the next resolver gets the request
 * only if the source does not have the secret. Free the resolver with bigip_secret_resolver_free().
 */
const bigip_secret_resolver *bigip_secret_agent_for_application(const bigip_secret_agent *agent,
                                                                const char *application, char **error);

/**
 * Gets the value of a secret. A writer with a resolver from bigip_secret_agent_for_application()
 * does this itself. The reason is optional. Free the value with bigip_secret_value_free().
 */
const bigip_secret_value *bigip_secret_agent_get(const bigip_secret_agent *agent, const char *application,
    const bigip_secret_token *token, bigip_secret_reason *reason, char **error);

/**
 * Makes sure that the agent can supply a secret now. It gets the value and discards it, because
 * only a read shows that the source gives the secret. The reason is optional.
 */
bool bigip_secret_agent_check(const bigip_secret_agent *agent, const char *application,
    const bigip_secret_token *token, bigip_secret_reason *reason, char **error);

#ifdef __cplusplus
}
#endif
#endif

/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The functions of the program: the exchanges, the resolvers and the credentials functions. The library thread
 * waits for each answer.
 */

/*
 * The hub of an environment. A sync call on the thread of the environment pumps the queue of
 * the hub while it waits. The hub has a count of references, because a callback of the library
 * can come after the environment closes.
 */
typedef struct slot slot;
typedef struct association_reply association_reply;

typedef struct {
    pthread_mutex_t lock;
    pthread_cond_t changed;
    unsigned pumping; /* sync waits on the thread of the environment */
    slot *head, *tail; /* calls of sync functions; the queue holds a reference to each */
    napi_threadsafe_function wake; /* drains the queue on the event loop when no sync wait pumps */
    unsigned refs;
    bool closing, wake_closed;
} hub;

static void hub_release(hub *self) {
    pthread_mutex_lock(&self->lock);
    const bool last = --self->refs == 0;
    pthread_mutex_unlock(&self->lock);
    if (last) {
        pthread_mutex_destroy(&self->lock);
        pthread_cond_destroy(&self->changed);
        free(self);
    }
}

static hub *hub_of(napi_env env) {
    void *data = NULL;
    napi_get_instance_data(env, &data);
    return data;
}

/* A function of the program: an exchange (DRIVER), a resolver or a credentials function. */
enum { DRIVER = 1, RESOLVER, CREDENTIALS, RRD_ARCHIVE, TLS_INSPECTION, ASSOCIATION, STAGING };
enum { RRD_ORIGIN = 1, RRD_OPEN, RRD_READ, RRD_RECEIPT, RRD_CLOSE };

typedef struct {
    arena texts;
    bigip_rrd_receipt receipt;
    uint8_t *bytes;
    size_t limit, length;
} archive_reply;

enum { TLS_REMAINING = 1, TLS_READ, TLS_WRITE, TLS_FLUSH };
enum { TLS_MAX_IO = 64 * 1024 };

typedef struct {
    uint32_t kind;
    uint8_t *bytes;
    size_t length, count;
    uint64_t remaining;
    bigip_result result;
    bigip_error *error;
    bool started, done;
} tls_operation;

static void slot_end(slot *self, bool answered);
static bool tls_deliver(napi_env env, slot *self, napi_value *value);

typedef struct {
    hub *hub;
    int kind;
    napi_threadsafe_function queue; /* to the event loop */
    napi_ref function;              /* for the pump of a sync wait */
    pthread_mutex_t lock;
    bool sync_only; /* registered by the sync entry */
    bool closed;    /* the thread-safe function is released */
    unsigned refs;  /* the library and the thread-safe function */
    slot *active_tls; /* while the library owns the borrowed inspection */
} callback;

static void callback_release(callback *self) {
    pthread_mutex_lock(&self->lock);
    const bool last = --self->refs == 0;
    pthread_mutex_unlock(&self->lock);
    if (last) {
        hub_release(self->hub);
        pthread_mutex_destroy(&self->lock);
        free(self);
    }
}

/* The library calls this after its last use of the function. */
static void library_release(void *context) {
    callback *self = context;
    pthread_mutex_lock(&self->lock);
    if (!self->closed) {
        self->closed = true;
        napi_release_threadsafe_function(self->queue, napi_tsfn_release);
    }
    pthread_mutex_unlock(&self->lock);
    callback_release(self);
}

/* Node.js calls this when the thread-safe function ends, also when its environment closes. */
static void queue_closed(napi_env env, void *data, void *hint) {
    (void)hint;
    callback *self = data;
    pthread_mutex_lock(&self->lock);
    self->closed = true;
    if (self->active_tls != NULL) slot_end(self->active_tls, false);
    pthread_mutex_unlock(&self->lock);
    if (env != NULL && self->function != NULL) napi_delete_reference(env, self->function);
    self->function = NULL;
    callback_release(self);
}

/* One call of a function of the program. The library thread waits for its answer. */
struct slot {
    callback *callback;
    uint64_t call; /* the number of the call that it serves, or 0 */
    const bigip_rest_message *message;
    bigip_rest_answer *answer;
    const bigip_rest_response *fixture; /* the reply of a fixture, until the program returns it */
    const bigip_secret_lookup *lookup;
    const bigip_bytes *part; /* STAGING: NULL requests a flush. */
    const char *authority, *account; /* CREDENTIALS */
    bigip_secret_answer *secret;
    int archive_phase;
    archive_reply *archive;
    association_reply *association;
    pthread_mutex_t lock;
    pthread_cond_t changed;
    enum { S_WAITS, S_ANSWERED, S_FAILED } state;
    unsigned refs; /* the waiting thread, queue and values that JavaScript holds */
    bool tls;
    bool serving;
    arena attribution;
    const char *member, *selector_digest;
    const bigip_tls_inspection_summary *tls_summary;
    tls_operation *tls_io;
    slot *next;
};

static void slot_release(slot *self) {
    pthread_mutex_lock(&self->lock);
    const bool last = --self->refs == 0;
    pthread_mutex_unlock(&self->lock);
    if (last) {
        bigip_rest_response_free(self->fixture);
        arena_free(&self->attribution);
        pthread_mutex_destroy(&self->lock);
        pthread_cond_destroy(&self->changed);
        if (self->tls) callback_release(self->callback);
        free(self);
    }
}

static void slot_end(slot *self, bool answered) {
    pthread_mutex_lock(&self->lock);
    if (self->state == S_WAITS) {
        self->state = answered ? S_ANSWERED : S_FAILED;
        pthread_cond_broadcast(&self->changed);
    }
    pthread_mutex_unlock(&self->lock);
}

static void finalize_slot(napi_env env, void *data, void *hint) {
    (void)env;
    (void)hint;
    slot *self = data;
    if (self->archive_phase != 0 || self->association != NULL) slot_end(self, false);
    slot_release(self);
}

static napi_value lookup_value(napi_env env, const bigip_secret_lookup *lookup) {
    napi_value object, settings;
    napi_create_object(env, &object);
    set_text(env, object, "source", lookup->source != NULL ? lookup->source : "");
    set_text(env, object, "kind", lookup->kind != NULL ? lookup->kind : "");
    set_text(env, object, "location", lookup->location != NULL ? lookup->location : "");
    set_text(env, object, "version", lookup->version);
    set_text(env, object, "application", lookup->application != NULL ? lookup->application : "");
    napi_create_object(env, &settings);
    for (size_t i = 0; i < lookup->setting_count; ++i) {
        set_text(env, settings, lookup->settings[i].name, lookup->settings[i].value);
    }
    napi_set_named_property(env, object, "settings", settings);
    return object;
}

static bool request_values(napi_env env, const bigip_rest_message *message, napi_value *args) {
    if (napi_create_string_utf8(env, message->method, NAPI_AUTO_LENGTH, &args[0]) != napi_ok ||
        napi_create_string_utf8(env, message->target, NAPI_AUTO_LENGTH, &args[1]) != napi_ok ||
        napi_create_array(env, &args[2]) != napi_ok || napi_get_null(env, &args[3]) != napi_ok) {
        return false;
    }
    for (uint32_t i = 0; i < message->header_count; ++i) {
        const bigip_bytes parts[] = {message->headers[i].name, message->headers[i].value};
        napi_value header;
        if (napi_create_array(env, &header) != napi_ok) return false;
        for (uint32_t part = 0; part < 2; ++part) {
            napi_value text;
            if (napi_create_string_latin1(env, (const char *)parts[part].data, parts[part].length, &text) != napi_ok ||
                napi_set_element(env, header, part, text) != napi_ok) {
                return false;
            }
        }
        if (napi_set_element(env, args[2], i, header) != napi_ok) return false;
    }
    return message->body.length == 0 ||
           napi_create_buffer_copy(env, message->body.length, message->body.data, NULL, &args[3]) == napi_ok;
}

/* Gives the call to its function, on the thread of the environment. */
static void deliver(napi_env env, napi_value function, slot *self) {
    napi_value args[5], receiver, external;
    size_t count;
    pthread_mutex_lock(&self->lock);
    ++self->refs;
    pthread_mutex_unlock(&self->lock);
    if (napi_create_external(env, self, finalize_slot, NULL, &external) != napi_ok) {
        slot_release(self);
        slot_end(self, false);
        return;
    }
    args[0] = external;
    if (self->callback->kind == DRIVER) {
        count = 5;
        if (!request_values(env, self->message, &args[1])) {
            slot_end(self, false);
            return;
        }
    } else if (self->callback->kind == CREDENTIALS) {
        count = 3;
        if (napi_create_string_utf8(env, self->authority, NAPI_AUTO_LENGTH, &args[1]) != napi_ok ||
            napi_create_string_utf8(env, self->account, NAPI_AUTO_LENGTH, &args[2]) != napi_ok) {
            slot_end(self, false);
            return;
        }
    } else if (self->callback->kind == RRD_ARCHIVE) {
        static const char *const phases[] = {"", "origin", "open", "read", "receipt", "close"};
        count = 3;
        if (napi_create_string_utf8(env, phases[self->archive_phase], NAPI_AUTO_LENGTH, &args[1]) != napi_ok ||
            napi_create_double(env, (double)self->archive->limit, &args[2]) != napi_ok) {
            slot_end(self, false);
            return;
        }
    } else if (self->tls) {
        count = 2;
        if (!tls_deliver(env, self, &args[1])) {
            slot_end(self, false);
            return;
        }
    } else if (self->callback->kind == ASSOCIATION) {
        count = 1;
    } else if (self->callback->kind == STAGING) {
        count = 2;
        const napi_status status = self->part == NULL ? napi_get_null(env, &args[1]) :
            napi_create_buffer_copy(env, self->part->length, self->part->data, NULL, &args[1]);
        if (status != napi_ok) {
            slot_end(self, false);
            return;
        }
    } else {
        count = 2;
        args[1] = lookup_value(env, self->lookup);
    }
    napi_get_undefined(env, &receiver);
    if (napi_call_function(env, receiver, function, count, args, NULL) != napi_ok) {
        napi_value ignored;
        napi_get_and_clear_last_exception(env, &ignored);
        slot_end(self, false);
    }
}

static void queue_call(napi_env env, napi_value function, void *context, void *data) {
    (void)context;
    slot *self = data;
    const bool owns_slot = self->tls;
    if (env == NULL || function == NULL) slot_end(self, false);
    else deliver(env, function, self);
    if (owns_slot) slot_release(self);
}

/* Sends a call to the queue of the event loop. The caller holds no lock. */
static bool post(slot *self) {
    callback *target = self->callback;
    pthread_mutex_lock(&target->lock);
    const bool posted = !target->closed &&
                        napi_call_threadsafe_function(target->queue, self, napi_tsfn_nonblocking) == napi_ok;
    pthread_mutex_unlock(&target->lock);
    return posted;
}

/*
 * A call of a sync function goes to the queue of the hub. A sync wait on the thread of the
 * environment runs it; else the event loop does. A sync wait that starts later also takes it,
 * so a run that continues after a limit never waits for an event loop that a sync wait holds.
 */
static bool enqueue(slot *self) {
    hub *owner = self->callback->hub;
    pthread_mutex_lock(&owner->lock);
    const bool open = !owner->closing;
    if (open) {
        pthread_mutex_lock(&self->lock);
        ++self->refs;
        pthread_mutex_unlock(&self->lock);
        if (owner->tail != NULL) owner->tail->next = self;
        else owner->head = self;
        owner->tail = self;
        pthread_cond_broadcast(&owner->changed);
        if (owner->pumping == 0 && !owner->wake_closed) {
            napi_call_threadsafe_function(owner->wake, NULL, napi_tsfn_nonblocking);
        }
    }
    pthread_mutex_unlock(&owner->lock);
    return open;
}

/* Takes the next call of the queue, with the reference of the queue, or NULL. */
static slot *dequeue(hub *owner) {
    pthread_mutex_lock(&owner->lock);
    slot *next = owner->head;
    if (next != NULL) {
        owner->head = next->next;
        if (owner->head == NULL) owner->tail = NULL;
        next->next = NULL;
    }
    pthread_mutex_unlock(&owner->lock);
    return next;
}

/* Runs one call of a sync function on this thread. It answers before it returns. */
static void run_queued(napi_env env, slot *next) {
    napi_value function = NULL;
    if (next->callback->function != NULL &&
        napi_get_reference_value(env, next->callback->function, &function) == napi_ok && function != NULL) {
        deliver(env, function, next);
    }
    slot_end(next, false);
    slot_release(next);
}

static void drain(napi_env env, napi_value function, void *context, void *data) {
    (void)function;
    (void)data;
    if (env == NULL) return; /* hub_closed() ends each call */
    for (slot *next; (next = dequeue(context)) != NULL;) run_queued(env, next);
}

static void wake_closed(napi_env env, void *data, void *hint) {
    (void)env;
    (void)hint;
    hub *owner = data;
    pthread_mutex_lock(&owner->lock);
    owner->wake_closed = true;
    pthread_mutex_unlock(&owner->lock);
    hub_release(owner);
}

/* Runs on a thread of the library, which waits for the answer. */
static bool call_program(slot *self) {
    const bool sent = self->callback->sync_only ? enqueue(self) : post(self);
    if (!sent) slot_end(self, false);
    pthread_mutex_lock(&self->lock);
    while (self->state == S_WAITS) pthread_cond_wait(&self->changed, &self->lock);
    const bool answered = self->state == S_ANSWERED;
    pthread_mutex_unlock(&self->lock);
    slot_release(self);
    return answered;
}

static slot *new_slot(callback *target) {
    slot *self = calloc(1, sizeof *self);
    if (self == NULL) return NULL;
    self->tls = target->kind == TLS_INSPECTION;
    pthread_condattr_t *clock = NULL;
#ifndef __APPLE__
    pthread_condattr_t monotonic;
    if (self->tls) {
        if (pthread_condattr_init(&monotonic) != 0) {
            free(self);
            return NULL;
        }
        if (pthread_condattr_setclock(&monotonic, CLOCK_MONOTONIC) != 0) {
            pthread_condattr_destroy(&monotonic);
            free(self);
            return NULL;
        }
        clock = &monotonic;
    }
#endif
    const int condition = pthread_cond_init(&self->changed, clock);
    if (clock != NULL) pthread_condattr_destroy(clock);
    if (condition != 0) {
        free(self);
        return NULL;
    }
    if (pthread_mutex_init(&self->lock, NULL) != 0) {
        pthread_cond_destroy(&self->changed);
        free(self);
        return NULL;
    }
    self->callback = target;
    self->call = bigip_call_current();
    self->refs = 1;
    if (self->tls) {
        pthread_mutex_lock(&target->lock);
        ++target->refs;
        pthread_mutex_unlock(&target->lock);
    }
    self->state = S_WAITS;
    return self;
}

static bool program_send(void *context, const bigip_rest_message *message, bigip_rest_answer *answer) {
    slot *self = new_slot(context);
    if (self == NULL) return false;
    self->message = message;
    self->answer = answer;
    return call_program(self);
}

static bool program_resolve(void *context, const bigip_secret_lookup *lookup, bigip_secret_answer *answer) {
    slot *self = new_slot(context);
    if (self == NULL) return false;
    self->lookup = lookup;
    self->secret = answer;
    return call_program(self);
}

static bool program_credentials(void *context, const char *authority, const char *account,
                                bigip_secret_answer *answer) {
    slot *self = new_slot(context);
    if (self == NULL) return false;
    self->authority = authority != NULL ? authority : "";
    self->account = account != NULL ? account : "";
    self->secret = answer;
    return call_program(self);
}

static bool stage_part(void *context, bigip_bytes part) {
    slot *self = new_slot(context);
    if (self == NULL) return false;
    self->part = &part;
    return call_program(self);
}

static bool flush_staging(void *context) {
    slot *self = new_slot(context);
    return self != NULL && call_program(self);
}

/* A callback for a dispatch function of JavaScript. */
static callback *new_callback(napi_env env, napi_value function, int kind, bool sync_only) {
    napi_value name;
    callback *self = calloc(1, sizeof *self);
    if (self == NULL) {
        napi_throw_error(env, NULL, "there is not sufficient memory");
        return NULL;
    }
    pthread_mutex_init(&self->lock, NULL);
    self->hub = hub_of(env);
    self->kind = kind;
    self->sync_only = sync_only;
    self->refs = 2;
    const char *const names[] = {
        "", "bigip-control exchange", "bigip-control resolver", "bigip-control credentials",
        "bigip-control RRD archive", "bigip-control TLS inspection",
        "bigip-control workload association", "bigip-control staging writer",
    };
    if (napi_create_string_utf8(env, names[kind], NAPI_AUTO_LENGTH, &name) != napi_ok ||
        napi_create_reference(env, function, 1, &self->function) != napi_ok ||
        napi_create_threadsafe_function(env, function, NULL, name, 0, 1, self, queue_closed, NULL, queue_call,
                                        &self->queue) != napi_ok) {
        if (self->function != NULL) napi_delete_reference(env, self->function);
        pthread_mutex_destroy(&self->lock);
        free(self);
        napi_throw_type_error(env, NULL, "expected a function");
        return NULL;
    }
    pthread_mutex_lock(&self->hub->lock);
    ++self->hub->refs;
    pthread_mutex_unlock(&self->hub->lock);
    /* The callback does not keep the program in operation; a job does that. */
    napi_unref_threadsafe_function(env, self->queue);
    return self;
}

/* The answers of JavaScript. Each is valid only while the library thread waits. */

static slot *slot_of(napi_env env, napi_value value) {
    napi_valuetype kind;
    void *data = NULL;
    if (napi_typeof(env, value, &kind) != napi_ok || kind != napi_external ||
        napi_get_value_external(env, value, &data) != napi_ok || data == NULL) {
        napi_throw_type_error(env, NULL, "expected a call of the library");
        return NULL;
    }
    return data;
}

static bool copy_text(char *out, size_t size, bigip_bytes text) {
    if (text.length >= size) return false;
    if (text.length != 0) memcpy(out, text.data, text.length);
    out[text.length] = '\0';
    return true;
}

/* Gives the reply of the fixture to the library. */
static bool give_fixture(const slot *self) {
    if (self->fixture == NULL ||
        !bigip_rest_answer_set_status(self->answer, bigip_rest_response_status(self->fixture))) {
        return false;
    }
    const size_t count = bigip_rest_response_header_count(self->fixture);
    for (size_t i = 0; i < count; ++i) {
        bigip_rest_header header;
        char name[128], value[1024];
        if (!bigip_rest_response_header(self->fixture, i, &header) || !copy_text(name, sizeof name, header.name) ||
            !copy_text(value, sizeof value, header.value) ||
            !bigip_rest_answer_add_header(self->answer, name, value)) {
            return false;
        }
    }
    const bigip_bytes body = bigip_rest_response_body(self->fixture);
    return bigip_rest_answer_add_body(self->answer, body.data, body.length);
}

/* slotAnswer(slot, status, headers, body): headers are [name, value, ...]. Without a status, the
 * program returns the reply of the fixture. */
static napi_value slot_answer(napi_env env, napi_callback_info info) {
    size_t count = 4;
    napi_value args[4], result;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 1) return NULL;
    slot *self = slot_of(env, args[0]);
    if (self == NULL) return NULL;
    bool done = false;
    pthread_mutex_lock(&self->lock);
    if (self->state == S_WAITS && self->answer != NULL) {
        done = count == 1 ? give_fixture(self) : count >= 4 && read_answer(env, self->answer, &args[1]);
        self->state = done ? S_ANSWERED : S_FAILED;
        pthread_cond_signal(&self->changed);
    }
    pthread_mutex_unlock(&self->lock);
    napi_get_boolean(env, done, &result);
    return result;
}

/* slotSecret(slot, bytes): a Uint8Array, or null if the store does not have the secret. */
static napi_value slot_secret(napi_env env, napi_callback_info info) {
    size_t count = 2;
    napi_value args[2], result;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 2) return NULL;
    slot *self = slot_of(env, args[0]);
    if (self == NULL) return NULL;
    bool done = false;
    pthread_mutex_lock(&self->lock);
    if (self->state == S_WAITS && self->secret != NULL) {
        void *data = NULL;
        size_t length = 0;
        done = is_nullish(env, args[1]) ||
               (napi_get_typedarray_info(env, args[1], NULL, &length, &data, NULL, NULL) == napi_ok &&
                bigip_secret_answer_set(self->secret, data, length));
        self->state = done ? S_ANSWERED : S_FAILED;
        pthread_cond_signal(&self->changed);
    }
    pthread_mutex_unlock(&self->lock);
    napi_get_boolean(env, done, &result);
    return result;
}

/* slotStaged(slot): the program accepted the entire part or completed its flush. */
static napi_value slot_staged(napi_env env, napi_callback_info info) {
    size_t count = 1;
    napi_value args[1];
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 1) return NULL;
    slot *self = slot_of(env, args[0]);
    if (self == NULL) return NULL;
    slot_end(self, true);
    return NULL;
}

/* slotFail(slot): the function failed, or has no answer. It gives the number of the call that it serves, or 0. */
static napi_value slot_fail(napi_env env, napi_callback_info info) {
    size_t count = 1;
    napi_value args[1], call;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 1) return NULL;
    slot *self = slot_of(env, args[0]);
    if (self == NULL) return NULL;
    napi_create_double(env, (double)self->call, &call);
    slot_end(self, false);
    return call;
}

/* slotPending(slot): true while the library thread waits. */
static napi_value slot_pending(napi_env env, napi_callback_info info) {
    size_t count = 1;
    napi_value args[1], result;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok || count < 1) return NULL;
    slot *self = slot_of(env, args[0]);
    if (self == NULL) return NULL;
    pthread_mutex_lock(&self->lock);
    const bool waits = self->state == S_WAITS;
    pthread_mutex_unlock(&self->lock);
    napi_get_boolean(env, waits, &result);
    return result;
}

/* The environment closes: no sync wait remains, and each queued call fails. */
static void hub_closed(napi_env env, void *data, void *hint) {
    (void)env;
    (void)hint;
    hub *self = data;
    pthread_mutex_lock(&self->lock);
    self->closing = true;
    slot *rest = self->head;
    self->head = self->tail = NULL;
    pthread_mutex_unlock(&self->lock);
    while (rest != NULL) {
        slot *next = rest->next;
        slot_end(rest, false);
        slot_release(rest);
        rest = next;
    }
    hub_release(self);
}

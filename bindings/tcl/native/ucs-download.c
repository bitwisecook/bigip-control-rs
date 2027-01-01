/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include "internal.h"

typedef struct {
    Callback *callback;
    Tcl_Channel channel;
} Staging;

static bool
option_is(Tcl_Channel channel, const char *option, const char *first, const char *second)
{
    Tcl_DString value;
    Tcl_DStringInit(&value);
    const bool ok = Tcl_GetChannelOption(NULL, channel, option, &value) == TCL_OK &&
        (strcmp(Tcl_DStringValue(&value), first) == 0 ||
         (second != NULL && strcmp(Tcl_DStringValue(&value), second) == 0));
    Tcl_DStringFree(&value);
    return ok;
}

static bool
binary_staging(Tcl_Channel channel, int mode)
{
    /* Tcl 9 represents binary translation as Latin-1 encoding with LF and no EOF byte. */
    return (mode & TCL_WRITABLE) != 0 &&
        option_is(channel, "-blocking", "1", NULL) &&
        option_is(channel, "-encoding", "binary", "iso8859-1") &&
        option_is(channel, "-translation", "lf", "lf lf") &&
        (option_is(channel, "-eofchar", "", "{} {}") ||
         option_is(channel, "-eofchar", "{}", NULL));
}

static bool
owned_staging(Job *job)
{
    int mode;
    Tcl_Interp *interp = job->callback->interp;
    return !Tcl_InterpDeleted(interp) &&
        Tcl_GetChannel(interp, Tcl_GetString(job->callback->command), &mode) == job->channel &&
        binary_staging(job->channel, mode);
}

/* Tcl reflection stores a cancelled write as a channel error. Re-arm only
 * that cancellation for the waiting interpreter and preserve other errors. */
static void
keep_channel_cancel(Tcl_Interp *interp, Tcl_Channel channel)
{
    Tcl_Obj *message = NULL;
    Tcl_GetChannelError(channel, &message);
    if (message == NULL) return;
    Tcl_Obj **items;
    Tcl_Size count;
    bool cancelled = false;
    if (Tcl_ListObjGetElements(NULL, message, &count, &items) == TCL_OK) {
        for (Tcl_Size i = 0; i + 1 < count; i += 2) {
            if (strcmp(Tcl_GetString(items[i]), "-errorcode") != 0) continue;
            Tcl_Obj **code;
            Tcl_Size words;
            cancelled = Tcl_ListObjGetElements(NULL, items[i + 1], &words, &code) == TCL_OK &&
                words >= 2 && strcmp(Tcl_GetString(code[0]), "TCL") == 0 &&
                strcmp(Tcl_GetString(code[1]), "CANCEL") == 0;
            break;
        }
    }
    if (cancelled) {
        Tcl_CancelEval(interp, count % 2 == 0 ? NULL : Tcl_DuplicateObj(items[count - 1]), NULL, 0);
    } else {
        Tcl_SetChannelError(channel, message);
    }
    Tcl_DecrRefCount(message);
}

bool
ucs_stage_here(Job *job)
{
    Tcl_Interp *interp = job->callback->interp;
    Tcl_InterpState saved = Tcl_SaveInterpState(interp, TCL_OK);
    bool ok = owned_staging(job);
    if (ok && job->part == NULL) {
        ok = Tcl_Flush(job->channel) == TCL_OK;
    } else if (ok) {
        /* The native callback waits while this bounded copy is on the Tcl thread. */
        Tcl_Obj *bytes = new_bytes(*job->part);
        Tcl_IncrRefCount(bytes);
        ok = Tcl_WriteObj(job->channel, bytes) == (Tcl_Size) job->part->length;
        Tcl_DecrRefCount(bytes);
    }
    if (!ok) keep_channel_cancel(interp, job->channel);
    ok = ok && owned_staging(job);
    Tcl_RestoreInterpState(interp, saved);
    return ok;
}

static bool
stage(Staging *staging, const bigip_bytes *part)
{
    Job job = {
        .kind = JOB_UCS_STAGE, .callback = staging->callback, .channel = staging->channel, .part = part,
    };
    return run_job(&job);
}

static bool
write_part(void *staging, bigip_bytes part)
{
    return stage(staging, &part);
}

static bool
flush_archive(void *staging)
{
    return stage(staging, NULL);
}

static bool
request_in(Tcl_Interp *interp, State *state, Arena *arena, Tcl_Obj *dict, bigip_encrypted_ucs_request *request)
{
    const char *const names[] = {"member", "version", "build", "name", "sha256", "size"};
    bigip_bytes text[5];
    for (size_t i = 0; i < sizeof names / sizeof *names; ++i) {
        Tcl_Obj *key = Tcl_NewStringObj(names[i], -1), *value = NULL;
        Tcl_IncrRefCount(key);
        const int status = Tcl_DictObjGet(interp, dict, key, &value);
        Tcl_DecrRefCount(key);
        if (status != TCL_OK || value == NULL) return false;
        if (i == sizeof text / sizeof *text) {
            if (unsigned_in(interp, value, &request->size, "the UCS size must be unsigned") != TCL_OK) return false;
        } else {
            text[i].data = (const uint8_t *) arena_text_count(arena, state, value, &text[i].length);
            if (memchr(text[i].data, '\0', text[i].length) != NULL) return false;
        }
    }
    request->device = (bigip_read_device){text[0], text[1], text[2]};
    request->name = (const char *) text[3].data;
    request->sha256 = (const char *) text[4].data;
    return true;
}

static Tcl_Obj *
receipt_text(State *state, bigip_bytes text)
{
    Tcl_DString converted;
    Tcl_ExternalToUtfDString(state->utf8, (const char *) text.data, (Tcl_Size) text.length, &converted);
    Tcl_Obj *value = Tcl_NewStringObj(Tcl_DStringValue(&converted), Tcl_DStringLength(&converted));
    Tcl_DStringFree(&converted);
    return value;
}

int
cmd_download_encrypted_ucs(Tcl_Interp *interp, State *state, Tcl_Obj *const objv[])
{
    Handle *device = get_handle(interp, state, objv[0], DEVICE);
    uint32_t limit;
    UcsDownload input = {0};
    if (device == NULL || busy(interp, state) ||
        unsigned_in(interp, objv[3], &input.max_bytes, "the UCS byte limit must be unsigned") != TCL_OK ||
        limit_in(interp, objv[4], &limit) != TCL_OK) {
        return TCL_ERROR;
    }
    int mode;
    Tcl_Channel channel = Tcl_GetChannel(interp, Tcl_GetString(objv[2]), &mode);
    if (channel == NULL || !binary_staging(channel, mode)) {
        return invalid(interp, "UCS staging requires an open blocking binary writable channel");
    }

    Arena arena = {0};
    if (!request_in(interp, state, &arena, objv[1], &input.request)) {
        arena_free(&arena);
        return invalid(interp, "expected UCS member, version, build, name, size and sha256");
    }
    Staging staging = {.callback = new_callback(interp, objv[2]), .channel = channel};
    /* Keep identity stable even if a transport callback closes its registration. */
    Tcl_RegisterChannel(NULL, channel);
    input.writer = (bigip_ucs_writer){&staging, write_part, flush_archive};
    Wait wait = {.op = OP_DOWNLOAD_ENCRYPTED_UCS, .subject = device->pointer, .argument = &input};
    ++device->refs;
    int status = wait_for(interp, state, &wait, limit);
    if (status == TCL_OK) {
        bigip_ucs_receipt_info view;
        if (!bigip_ucs_receipt_get_info(wait.out, &view)) {
            status = refuse(interp, "internal", "bigip.tcl.internal", "missing native UCS receipt");
        } else {
            Tcl_Obj *receipt = Tcl_NewDictObj();
            put(receipt, "member", receipt_text(state, view.device.member));
            put(receipt, "version", receipt_text(state, view.device.version));
            put(receipt, "build", receipt_text(state, view.device.build));
            put(receipt, "size", new_revision(view.size));
            put(receipt, "sha256", receipt_text(state, view.sha256));
            Tcl_SetObjResult(interp, receipt);
        }
        bigip_ucs_receipt_free(wait.out);
    }
    Tcl_UnregisterChannel(NULL, channel);
    release_handle(device);
    arena_free(&arena);
    free_callback(staging.callback);
    return status;
}

/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * Preview and Change.
 */

#include "adaptor.h"

static VALUE
preview_value(bigip_preview *preview, VALUE adaptor)
{
    VALUE changes = rb_ary_new();
    for (size_t i = 0; i < bigip_preview_change_count(preview); ++i) {
        const bigip_change *change = bigip_preview_change_at(preview, i);
        VALUE path = rb_ary_new_capa((long) change->path_count);
        for (size_t j = 0; j < change->path_count; ++j) {
            rb_ary_push(path, str(change->path[j]));
        }
        VALUE arguments[] = {key_value(bigip_key_copy(change->key), true, Qnil),
                             rb_obj_freeze(path),
                             str(change->classification),
                             data_value(&change->before),
                             str(change->operation),
                             data_value(&change->value)};
        rb_ary_push(changes, rb_funcallv(cChange, id_new, 6, arguments));
    }
    VALUE blockers = rb_ary_new();
    for (size_t i = 0; i < bigip_preview_blocker_count(preview); ++i) {
        rb_ary_push(blockers, error_value(bigip_preview_blocker_at(preview, i), adaptor));
    }
    VALUE arguments[] = {str(bigip_preview_digest(preview)), bigip_preview_ready(preview) ? Qtrue : Qfalse,
                         rb_obj_freeze(changes), rb_obj_freeze(blockers), str(bigip_preview_json(preview))};
    return rb_funcallv(cPreview, id_new, 5, arguments);
}


VALUE
convert_preview(VALUE data)
{
    struct preview_conversion *self = (struct preview_conversion *) data;
    return preview_value(self->preview, self->adaptor);
}

VALUE
free_preview(VALUE data)
{
    bigip_preview_free(((struct preview_conversion *) data)->preview);
    return Qnil;
}

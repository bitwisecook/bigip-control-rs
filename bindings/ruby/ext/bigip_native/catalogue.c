/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 *
 * The catalogue of the generated classes.
 */

#include "adaptor.h"

/* ---------------------------------------------------------------- the catalogue of the generated classes */

/* The JSON text of the interface of one module of the catalogue, with the names of Ruby.
 * lib/bigip/model/kinds.rb builds the generated classes from it. */
static VALUE
catalogue_module(VALUE self, VALUE module)
{
    (void) self;
    char *json = NULL;
    bigip_error *error = NULL;
    if (bigip_interface_module("ruby", StringValueCStr(module), &json, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    VALUE text = rb_utf8_str_new_cstr(json);
    bigip_text_free(json);
    RB_GC_GUARD(module);
    return text;
}

/* The JSON text of the classes of the documents of an engine. lib/bigip/document/documents.rb
 * builds the classes from it. */
static VALUE
document_module(VALUE self, VALUE engine)
{
    (void) self;
    char *json = NULL;
    bigip_error *error = NULL;
    if (bigip_document_module("ruby", StringValueCStr(engine), &json, &error) != BIGIP_SUCCEEDED) {
        raise_error(error, Qnil, Qnil);
    }
    VALUE text = rb_utf8_str_new_cstr(json);
    bigip_text_free(json);
    RB_GC_GUARD(engine);
    return text;
}

void
define_catalogue_methods(void)
{
    rb_define_singleton_method(mAdaptorNative, "catalogue_module", catalogue_module, 1);
    rb_define_singleton_method(mAdaptorNative, "document_module", document_module, 1);
}

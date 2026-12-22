/* Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
 * SPDX-License-Identifier: MIT
 */

#include <ruby.h>

void bigip_adaptor_init(void);

/* Adds the native methods of the adaptor (adaptor.c and the files beside it) to the classes of
 * lib/bigip/adaptor. BigIP::AdaptorNative calls this one time, after it defines the classes. */
static VALUE
init_adaptor(VALUE module)
{
    (void) module;
    static int done = 0;
    if (!done) {
        bigip_adaptor_init();
        done = 1;
    }
    return Qnil;
}

void
Init_bigip_native(void)
{
    VALUE module = rb_define_module_under(rb_define_module("BigIP"), "Native");
    rb_define_module_function(module, "init_adaptor", init_adaptor, 0);
    rb_funcall(rb_path2class("BigIP"), rb_intern("private_constant"), 1, ID2SYM(rb_intern("Native")));
}

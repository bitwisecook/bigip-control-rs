// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;

/** An application that FAST rendered. {@link Device#fastRender} gives it. */
public final class FastApplication {
    final NativeMemory handle;
    private final Cleaner.Cleanable cleanable;
    private final String template;
    private final String tenant;
    private final String name;
    private final String declaration;

    FastApplication(long pointer) {
        handle = new NativeMemory("application", pointer, Native::fastApplicationFree);
        cleanable = NativeMemory.own(this, handle);
        var texts = handle.use(Native::fastApplicationTexts);
        template = FromNative.text(texts[0]);
        tenant = FromNative.text(texts[1]);
        name = FromNative.text(texts[2]);
        declaration = FromNative.text(texts[3]);
    }

    /** {@return the name of the template, such as {@code examples/simple_tcp}} */
    public String template() { return template; }

    /** {@return the tenant, which is also the partition} */
    public String tenant() { return tenant; }

    /** {@return the name of the application in the tenant} */
    public String name() { return name; }

    /** {@return the AS3 declaration with only this application, as JSON with a token for each secret} */
    public String declaration() { return declaration; }

    @Override
    public String toString() { return "FastApplication[/" + tenant + '/' + name + " from " + template + ']'; }
}

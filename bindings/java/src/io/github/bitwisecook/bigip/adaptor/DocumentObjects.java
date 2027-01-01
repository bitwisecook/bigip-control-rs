// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import io.github.bitwisecook.bigip.NativeText;
import java.util.List;
import java.util.Optional;

/** The native objects that a document names. Only the packages of this binding use it. */
public final class DocumentObjects {
    private DocumentObjects() {}

    /**
     * Returns the native objects that a document sets.
     *
     * @param engine name of the engine
     * @param document JSON text of the document
     * @return a view of the objects
     */
    public static View view(String engine, String document) {
        return FromNative.ownedView(Native.documentView(NativeText.encode(engine, "engine"),
            NativeText.encode(document, "document")));
    }

    /**
     * Returns a native object of a block.
     *
     * @param view view from {@link #view}
     * @param pointer JSON pointer of the block
     * @param index place of the object. The main object is the first one
     * @return the key, or empty after the last object
     */
    public static Optional<Key> at(View view, String pointer, int index) {
        var place = NativeText.encode(pointer, "pointer");
        return Optional.ofNullable(handle(view).use(own -> Native.viewDocumentObject(own, place, index)))
            .map(FromNative::key);
    }

    /**
     * Returns the object with a path and one of some kinds.
     *
     * @param view view from a load
     * @param kinds the kinds that the object can have
     * @param path full path of the object
     * @return the key
     */
    public static Key named(View view, List<String> kinds, String path) {
        var texts = ToNative.texts(kinds, "kind");
        var name = NativeText.encode(path, "path");
        return FromNative.key(handle(view).use(own -> Native.viewNamed(own, texts, name)));
    }

    private static NativeMemory handle(View view) {
        if (view.handle == null) throw new IllegalStateException("The view is not from a load");
        return view.handle;
    }
}

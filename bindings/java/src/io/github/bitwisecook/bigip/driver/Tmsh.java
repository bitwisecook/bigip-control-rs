// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Objects;
import java.util.Optional;
import java.util.function.Consumer;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.transport.NativeExchange;

/**
 * Requests and results of tmsh, the command line of BIG-IP. A {@link Query} reads any component with
 * {@link io.github.bitwisecook.bigip.adaptor.ReadSession#tmsh ReadSession.tmsh}. A {@link Command} changes the device
 * with a {@link TmshWriter}.
 *
 * {@snippet file="driver/BigipTmshChange.java"}
 */
public final class Tmsh {
    private Tmsh() {}

    /**
     * Part of a request after the component and the name. The library puts the necessary quotes around a
     * word, so a word is always one value.
     */
    public sealed interface Argument {
        /**
         * Name, option or value.
         * @param text text of the word
         */
        record Word(String text) implements Argument {
            /** Makes sure that the text is not null. */
            public Word { Objects.requireNonNull(text, "text"); }
        }

        /**
         * List or group of settings, which tmsh has in braces.
         * @param arguments arguments in the braces
         */
        record Block(List<Argument> arguments) implements Argument {
            /** Keeps an immutable copy of the arguments. */
            public Block { arguments = List.copyOf(arguments); }
        }

        /**
         * Place for a secret, after an option such as {@code password}. Only SSH permits it.
         * @param token secret
         */
        record Secret(SecretToken token) implements Argument {
            /** Makes sure that the token is not null. */
            public Secret { Objects.requireNonNull(token, "token"); }
        }

        /**
         * Makes a word.
         * @param text text of the word
         * @return the argument
         */
        static Argument of(String text) { return new Word(text); }

        /**
         * Makes a block.
         * @param arguments arguments in the braces
         * @return the argument
         */
        static Argument block(Argument... arguments) { return new Block(List.of(arguments)); }

        /**
         * Makes a block of words.
         * @param words words in the braces
         * @return the argument
         */
        static Argument block(String... words) {
            return new Block(Arrays.stream(words).map(Argument::of).toList());
        }

        /**
         * Makes the place for a secret.
         * @param token secret
         * @return the argument
         */
        static Argument secret(SecretToken token) { return new Secret(token); }
    }

    /**
     * Read of one component: its configuration, its state or its manual page. A component is for example
     * {@code ltm pool}, a module such as {@code ltm}, or {@code /} for all modules. Without a name and a
     * pattern, it reads the objects in all folders. Each method returns a new query.
     */
    public static final class Query {
        private final int action;
        private final String component, folder, name, pattern;
        private final List<Argument> arguments;
        private final boolean withoutDefaults;

        private Query(int action, String component, String folder, String name, String pattern,
                      List<Argument> arguments, boolean withoutDefaults) {
            this.action = action;
            this.component = Objects.requireNonNull(component, "component");
            this.folder = folder;
            this.name = name;
            this.pattern = pattern;
            this.arguments = arguments;
            this.withoutDefaults = withoutDefaults;
        }

        private static Query of(int action, String component) {
            return new Query(action, component, null, null, null, List.of(), false);
        }

        /**
         * Reads configuration. Without arguments, the output has all properties.
         * @param component component
         * @return the query
         */
        public static Query list(String component) { return of(1, component); }

        /**
         * Reads the state or the statistics, with exact numbers.
         * @param component component
         * @return the query
         */
        public static Query show(String component) { return of(2, component); }

        /**
         * Reads the manual page.
         * @param component component
         * @return the query
         */
        public static Query help(String component) { return of(3, component); }

        /**
         * Reads only one object. The library refuses a pattern here.
         * @param name name or full path
         * @return the new query
         */
        public Query named(String name) {
            return new Query(action, component, folder, Objects.requireNonNull(name, "name"), null, arguments,
                withoutDefaults);
        }

        /**
         * Reads the objects with a name that agrees with a pattern.
         * @param pattern pattern, such as {@code /Common/web*}
         * @return the new query
         */
        public Query matching(String pattern) {
            return new Query(action, component, folder, null, Objects.requireNonNull(pattern, "pattern"), arguments,
                withoutDefaults);
        }

        /**
         * Reads only the objects in one folder and in the folders below it.
         * @param folder full path, such as {@code /Common}
         * @return the new query
         */
        public Query inFolder(String folder) {
            return new Query(action, component, Objects.requireNonNull(folder, "folder"), name, pattern, arguments,
                withoutDefaults);
        }

        /**
         * Leaves out each setting that has its default value, as a saved configuration does.
         * @return the new query
         */
        public Query withoutDefaults() {
            return new Query(action, component, folder, name, pattern, arguments, true);
        }

        /**
         * Adds an argument, such as a property.
         * @param argument argument
         * @return the new query
         */
        public Query argument(Argument argument) {
            return new Query(action, component, folder, name, pattern, with(arguments, argument), withoutDefaults);
        }

        /**
         * Adds words, such as a property.
         * @param words words
         * @return the new query
         */
        public Query arguments(String... words) {
            var query = this;
            for (var word : words) query = query.argument(Argument.of(word));
            return query;
        }

        private byte[][] encode() { return request(component, folder, name, pattern, null, arguments); }

        /**
         * Runs the query on a native connection. Only the packages of this binding use it.
         *
         * @param connection native session or writer
         * @param isWriter true if the connection is a writer
         * @return the output
         * @throws IOException if the query fails
         */
        public Output run(long connection, boolean isWriter) throws IOException {
            NativeExchange.forget();
            return Output.take(Native.read(connection, isWriter, action, withoutDefaults, encode()));
        }
    }

    /** Verb that changes a device. The device decides if a component accepts it. */
    public enum Verb {
        /** Copies an object. */ CP,
        /** Makes an object. */ CREATE,
        /** Deletes an object. */ DELETE,
        /** Generates data, such as a signature. */ GENERATE,
        /** Installs software or a key. */ INSTALL,
        /** Loads a configuration. */ LOAD,
        /** Changes an object. */ MODIFY,
        /** Moves an object, or gives it a new name. */ MV,
        /** Publishes a draft. */ PUBLISH,
        /** Sets statistics to zero. */ RESET_STATS,
        /** Restarts a service. */ RESTART,
        /** Revokes a licence. */ REVOKE,
        /** Runs a program or a request. */ RUN,
        /** Saves the configuration. */ SAVE,
        /** Sends a message. */ SEND_MAIL,
        /** Starts a service. */ START,
        /** Stops a service. */ STOP,
        /** Removes software. */ UNINSTALL;

        private int code() { return ordinal() + 1; }
    }

    /** Command that can change a device. Each method returns a new command. */
    public static final class Command {
        private static final int REBOOT = 19, SHUTDOWN = 20, SAVE_TO_FILE = 21;

        private final int verb;
        private final String component, name, pattern, file;
        private final List<Argument> arguments;
        private final Query query;

        private Command(int verb, String component, String name, String pattern, List<Argument> arguments,
                        Query query, String file) {
            this.verb = verb;
            this.component = component;
            this.name = name;
            this.pattern = pattern;
            this.arguments = arguments;
            this.query = query;
            this.file = file;
        }

        /**
         * Makes a command.
         * @param verb verb
         * @param component component, such as {@code ltm pool}
         * @return the command
         */
        public static Command of(Verb verb, String component) {
            return new Command(verb.code(), Objects.requireNonNull(component, "component"), null, null, List.of(),
                null, null);
        }

        /**
         * Restarts the device. An argument can select a slot or a boot volume.
         * @return the command
         */
        public static Command reboot() { return new Command(REBOOT, null, null, null, List.of(), null, null); }

        /**
         * Stops the device. An argument can select a slot.
         * @return the command
         */
        public static Command shutdown() { return new Command(SHUTDOWN, null, null, null, List.of(), null, null); }

        /**
         * Writes the output of a {@code show} to a new file in {@code /shared} on the device. Only some
         * components accept this.
         * @param query what to show
         * @param file name of the file, without a folder
         * @return the command
         */
        public static Command toFile(Query query, String file) {
            return new Command(SAVE_TO_FILE, null, null, null, List.of(), Objects.requireNonNull(query, "query"),
                Objects.requireNonNull(file, "file"));
        }

        /**
         * Selects one object. The library refuses a name that can select more than one.
         * @param name name or full path
         * @return the new command
         */
        public Command named(String name) {
            return new Command(verb, component, Objects.requireNonNull(name, "name"), null, arguments, query, file);
        }

        /**
         * Changes <strong>each</strong> object of one folder with a name that agrees with a pattern.
         * @param pattern pattern, such as {@code /Common/web*}
         * @return the new command
         */
        public Command matching(String pattern) {
            return new Command(verb, component, null, Objects.requireNonNull(pattern, "pattern"), arguments, query,
                file);
        }

        /**
         * Adds an argument after the name.
         * @param argument argument
         * @return the new command
         */
        public Command argument(Argument argument) {
            return new Command(verb, component, name, pattern, with(arguments, argument), query, file);
        }

        /**
         * Adds words after the name.
         * @param words words
         * @return the new command
         */
        public Command arguments(String... words) {
            var command = this;
            for (var word : words) command = command.argument(Argument.of(word));
            return command;
        }

        int verb() { return verb; }

        byte[][] encode() { return request(component, null, name, pattern, file, arguments); }

        /** Returns the query of a command that writes a file, or null. */
        byte[][] encodeQuery() { return query == null ? null : query.encode(); }

        int queryAction() { return query == null ? 0 : query.action; }

        boolean queryWithoutDefaults() { return query != null && query.withoutDefaults; }

        void tokens(Consumer<SecretToken> found) { Tmsh.tokens(arguments, found); }
    }

    /**
     * One setting of an object, as tmsh writes it.
     * @param name name of the setting
     * @param value value. A list or a group has its braces
     */
    public record Setting(String name, String value) {}

    /**
     * One object in an output.
     * @param header text before the brace, such as {@code ltm pool web}
     * @param name name with its folder, if the object has one
     * @param body text in the braces. For an iRule, this is its source
     * @param settings settings, in their order. The source of an iRule has no settings
     */
    public record Entry(String header, Optional<String> name, String body, List<Setting> settings) {}

    /**
     * Output of a query.
     * @param text text as tmsh wrote it, without the warnings
     * @param warnings warnings, for example that a component is deprecated
     * @param options options that the library added and the component accepted. Without {@code raw}, tmsh
     *     can round a number
     * @param entries objects, or empty if the text is a table or other text
     */
    public record Output(String text, List<String> warnings, List<String> options, Optional<List<Entry>> entries) {
        /** Copies a native output, and frees it. */
        static Output take(long output) {
            try {
                var rows = Native.entries(output);
                return new Output(NativeText.decode(Native.text(output)), strings(Native.lines(output, false)),
                    strings(Native.lines(output, true)),
                    rows == null ? Optional.empty() : Optional.of(Arrays.stream(rows).map(Output::entry).toList()));
            } finally {
                Native.free(output);
            }
        }

        private static List<String> strings(byte[][] lines) {
            return Arrays.stream(lines).map(NativeText::decode).toList();
        }

        private static Entry entry(byte[][] row) {
            var settings = new ArrayList<Setting>();
            for (int i = 3; i < row.length; i += 2) {
                settings.add(new Setting(NativeText.decode(row[i]), NativeText.decode(row[i + 1])));
            }
            return new Entry(NativeText.decode(row[0]), Optional.ofNullable(row[1]).map(NativeText::decode),
                NativeText.decode(row[2]), List.copyOf(settings));
        }
    }

    /** What the device does with a transaction or a configuration. */
    public enum Mode {
        /** Finds the errors, and changes nothing. */ VALIDATE,
        /** Makes all the changes or none. */ APPLY;

        int code() { return ordinal() + 1; }
    }

    /** How far a change came. */
    public enum Delivery {
        /** The device did not get the change. */ NOT_SENT,
        /** The result is not known. Read the objects before you send another change. */ MAYBE_DELIVERED,
        /** The device refused the change. */ ANSWERED
    }

    /** The device did not confirm a change. The message has no value of a secret. */
    public static final class ChangeException extends IOException {
        private static final long serialVersionUID = 1;
        /** How far the change came. */
        private final Delivery delivery;

        ChangeException(Delivery delivery, String message) {
            super(message);
            this.delivery = delivery;
        }

        /**
         * Returns how far the change came.
         * @return the delivery
         */
        public Delivery delivery() { return delivery; }
    }

    private static List<Argument> with(List<Argument> arguments, Argument argument) {
        var longer = new ArrayList<>(arguments);
        longer.add(Objects.requireNonNull(argument, "argument"));
        return List.copyOf(longer);
    }

    private static void tokens(List<Argument> arguments, Consumer<SecretToken> found) {
        for (var argument : arguments) {
            if (argument instanceof Argument.Secret secret) found.accept(secret.token());
            if (argument instanceof Argument.Block block) tokens(block.arguments(), found);
        }
    }

    private static byte[] optional(String text, String argument) {
        return text == null ? null : NativeText.encode(text, argument);
    }

    /** The first five are texts or null. Each argument then starts with its kind. */
    private static byte[][] request(String component, String folder, String name, String pattern, String file,
                                    List<Argument> arguments) {
        var parts = new ArrayList<byte[]>(Arrays.asList(optional(component, "component"), optional(folder, "folder"),
            optional(name, "object name"), optional(pattern, "pattern"), optional(file, "file name")));
        add(parts, arguments);
        return parts.toArray(byte[][]::new);
    }

    private static void add(List<byte[]> parts, List<Argument> arguments) {
        for (var argument : arguments) {
            if (argument instanceof Argument.Word word) {
                parts.add(NativeText.encode("w" + word.text(), "argument"));
            } else if (argument instanceof Argument.Block block) {
                parts.add(new byte[] {'{'});
                add(parts, block.arguments());
                parts.add(new byte[] {'}'});
            } else if (argument instanceof Argument.Secret secret) {
                parts.add(new byte[] {'s'});
                parts.addAll(Arrays.asList(token(secret.token())));
            }
        }
    }

    static byte[][] token(SecretToken token) {
        return new byte[][] {NativeText.encode(token.secret(), "secret"),
            optional(token.source().orElse(null), "source"), optional(token.version().orElse(null), "version")};
    }

    static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        private static native long read(long connection, boolean isWriter, int action, boolean withoutDefaults,
                                        byte[][] query) throws IOException;
        private static native byte[] text(long output);
        /** Returns the options or the warnings. */
        private static native byte[][] lines(long output, boolean options);
        /** Returns the header, the name or null, the body and the settings of each object, or null. */
        private static native byte[][][] entries(long output);
        private static native void free(long output);

        static native long openRest(byte[] host, byte[] username, byte[] password, int port, boolean verifyTls)
            throws IOException;
        static native long openSsh(byte[] host, byte[] username, byte[] password, byte[] knownHosts, int port)
            throws IOException;
        /** Takes a driver of {@link NativeExchange}. */
        static native long openDriver(long driver) throws IOException;
        static native void freeWriter(long writer);
        /** Each secret has three parts of a token and the value. */
        static native long run(long writer, int verb, byte[][] command, int queryAction, boolean withoutDefaults,
                               byte[][] query, double limit, byte[][] secrets) throws IOException;
        static native void transaction(long writer, int[] verbs, byte[][][] commands, int mode, double limit,
                                       byte[][] secrets) throws IOException;
        static native void merge(long writer, byte[] configuration, int mode, double limit) throws IOException;

        private static void fail(byte[] message) throws IOException {
            throw NativeExchange.explain(new IOException(text(message)));
        }

        private static void refuse(byte[] message, int delivery) throws IOException {
            throw NativeExchange.explain(new ChangeException(Delivery.values()[delivery - 1], text(message)));
        }

        private static String text(byte[] message) {
            return message == null ? "tmsh request failed" : NativeText.decode(message);
        }
    }
}

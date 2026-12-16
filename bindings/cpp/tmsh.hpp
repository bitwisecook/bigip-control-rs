// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_TMSH_HPP
#define TCL_LSP_BIGIP_TMSH_HPP

#include "secrets.hpp"

#include <chrono>
#include <list>
#include <variant>

namespace bigip {

/**
 * Part of a tmsh request after the component and the name: a word, a block or a secret. The library
 * puts the necessary quotes around a word, so a word is always one value.
 */
class TmshArgument {
public:
    /** Makes a name, an option or a value. */
    TmshArgument(std::string word) : value_(std::move(word)) {}
    /** Makes a name, an option or a value. */
    TmshArgument(const char *word) : value_(std::string(word)) {}
    /** Makes a list or a group of settings, which tmsh has in braces. */
    TmshArgument(std::vector<TmshArgument> block) : value_(std::move(block)) {}
    /** Makes the place for a secret, after an option such as `password`. Only SSH permits it. */
    TmshArgument(SecretToken token) : value_(std::move(token)) {}

    /** Returns the word, the block or the token. */
    const std::variant<std::string, std::vector<TmshArgument>, SecretToken> &value() const noexcept { return value_; }

private:
    std::variant<std::string, std::vector<TmshArgument>, SecretToken> value_;
};

namespace detail {
/** Keeps the memory of a C request, and does not move it. */
class NativeTmshText {
public:
    NativeTmshText() = default;
    NativeTmshText(const NativeTmshText &) = delete;
    NativeTmshText &operator=(const NativeTmshText &) = delete;

    /** Keeps a copy of a text. */
    const char *text(const std::string &value) { return strings_.emplace_back(managed_string(value)).c_str(); }
    /** Keeps a copy of a text, or gives a null pointer. */
    const char *text(const std::optional<std::string> &value) { return value ? text(*value) : nullptr; }
    /** Keeps the flat list of the arguments. */
    const std::vector<bigip_tmsh_argument> &arguments(const std::vector<TmshArgument> &arguments) {
        auto &flat = arguments_.emplace_back();
        add(flat, arguments);
        return flat;
    }

private:
    void add(std::vector<bigip_tmsh_argument> &flat, const std::vector<TmshArgument> &arguments) {
        for (const auto &argument : arguments) {
            if (const auto *word = std::get_if<std::string>(&argument.value())) {
                flat.push_back({BIGIP_TMSH_WORD, text(*word), nullptr});
            } else if (const auto *token = std::get_if<SecretToken>(&argument.value())) {
                flat.push_back({BIGIP_TMSH_SECRET, nullptr, tokens_.emplace_back(*token).get()});
            } else {
                flat.push_back({BIGIP_TMSH_BEGIN, nullptr, nullptr});
                add(flat, std::get<std::vector<TmshArgument>>(argument.value()));
                flat.push_back({BIGIP_TMSH_END, nullptr, nullptr});
            }
        }
    }

    std::list<std::string> strings_;
    std::list<NativeSecretToken> tokens_;
    std::list<std::vector<bigip_tmsh_argument>> arguments_;
};
}

/**
 * Read of one tmsh component: its configuration, its state or its manual page. A component is for
 * example `ltm pool`, a module such as `ltm`, or `/` for all modules. Without a name and a pattern,
 * it reads the objects in all folders.
 */
class TmshQuery {
public:
    /** Reads configuration. Without arguments, the output has all properties. */
    static TmshQuery list(std::string component) { return {BIGIP_TMSH_LIST, std::move(component)}; }
    /** Reads the state or the statistics, with exact numbers. */
    static TmshQuery show(std::string component) { return {BIGIP_TMSH_SHOW, std::move(component)}; }
    /** Reads the manual page. */
    static TmshQuery help(std::string component) { return {BIGIP_TMSH_HELP, std::move(component)}; }

    /** Reads only the object with this name or full path. The library refuses a pattern here. */
    TmshQuery named(std::string name) const {
        auto query = *this;
        query.name_ = std::move(name);
        query.pattern_.reset();
        return query;
    }
    /** Reads the objects with a name that agrees with a pattern, such as `/Common/web*`. */
    TmshQuery matching(std::string pattern) const {
        auto query = *this;
        query.pattern_ = std::move(pattern);
        query.name_.reset();
        return query;
    }
    /** Reads only the objects in this folder and in the folders below it, such as `/Common`. */
    TmshQuery in_folder(std::string folder) const {
        auto query = *this;
        query.folder_ = std::move(folder);
        return query;
    }
    /** Leaves out each setting that has its default value, as a saved configuration does. */
    TmshQuery without_defaults() const {
        auto query = *this;
        query.without_defaults_ = true;
        return query;
    }
    /** Adds an argument, such as a property. */
    TmshQuery argument(TmshArgument argument) const {
        auto query = *this;
        query.arguments_.push_back(std::move(argument));
        return query;
    }

private:
    friend class ReadSession;
    friend class TmshCommand;
    friend class TmshWriter;

    TmshQuery(bigip_tmsh_action action, std::string component) : action_(action), component_(std::move(component)) {}

    bigip_tmsh_query native(detail::NativeTmshText &memory) const {
        const auto &arguments = memory.arguments(arguments_);
        return {action_, memory.text(component_), memory.text(folder_), memory.text(name_), memory.text(pattern_),
                arguments.data(), arguments.size(), without_defaults_};
    }

    bigip_tmsh_action action_;
    std::string component_;
    std::optional<std::string> folder_, name_, pattern_;
    std::vector<TmshArgument> arguments_;
    bool without_defaults_ = false;
};

/** One object in the output of tmsh. */
struct TmshEntry {
    std::string header; /**< Text before the brace, such as `ltm pool web`. */
    std::optional<std::string> name; /**< Name with its folder, if the object has one. */
    std::string body; /**< Text in the braces. For an iRule, this is its source. */
    /** Settings as tmsh writes them, in their order. The source of an iRule has no settings. */
    std::vector<std::pair<std::string, std::string>> settings;
};

/** Output of a TmshQuery. */
struct TmshOutput {
    std::string text; /**< Text as tmsh wrote it, without the warnings. */
    std::vector<std::string> warnings; /**< Warnings, for example that a component is deprecated. */
    /** Options that the library added and the component accepted. Without `raw`, tmsh can round a number. */
    std::vector<std::string> options;
    /** Objects. This is empty if the text is a table or other text. */
    std::optional<std::vector<TmshEntry>> entries;
};

/** Verb that changes a device. The device decides if a component accepts it. */
enum class TmshVerb : std::uint32_t {
    cp = BIGIP_TMSH_CP, create = BIGIP_TMSH_CREATE, delete_ = BIGIP_TMSH_DELETE, generate = BIGIP_TMSH_GENERATE,
    install = BIGIP_TMSH_INSTALL, load = BIGIP_TMSH_LOAD, modify = BIGIP_TMSH_MODIFY, mv = BIGIP_TMSH_MV,
    publish = BIGIP_TMSH_PUBLISH, reset_stats = BIGIP_TMSH_RESET_STATS, restart = BIGIP_TMSH_RESTART,
    revoke = BIGIP_TMSH_REVOKE, run = BIGIP_TMSH_RUN, save = BIGIP_TMSH_SAVE, send_mail = BIGIP_TMSH_SEND_MAIL,
    start = BIGIP_TMSH_START, stop = BIGIP_TMSH_STOP, uninstall = BIGIP_TMSH_UNINSTALL
};

/** tmsh command that can change a device. Only a TmshWriter can run it. */
class TmshCommand {
public:
    /** Makes a command for a component, such as `ltm pool`. */
    TmshCommand(TmshVerb verb, std::string component)
        : verb_(static_cast<bigip_tmsh_verb>(verb)), component_(std::move(component)) {}
    /** Restarts the device. An argument can select a slot or a boot volume. */
    static TmshCommand reboot() { return TmshCommand(BIGIP_TMSH_REBOOT); }
    /** Stops the device. An argument can select a slot. */
    static TmshCommand shutdown() { return TmshCommand(BIGIP_TMSH_SHUTDOWN); }
    /** Writes the output of a `show` to a new file in `/shared` on the device. Only some components accept this. */
    static TmshCommand to_file(TmshQuery query, std::string file) {
        TmshCommand command(BIGIP_TMSH_SAVE_TO_FILE);
        command.query_ = std::move(query);
        command.file_ = std::move(file);
        return command;
    }

    /** Sets the name of the object. The library refuses a name that can select more than one object. */
    TmshCommand named(std::string name) const {
        auto command = *this;
        command.name_ = std::move(name);
        command.pattern_.reset();
        return command;
    }
    /** Changes **each** object of one folder with a name that agrees with a pattern, such as `/Common/web*`. */
    TmshCommand matching(std::string pattern) const {
        auto command = *this;
        command.pattern_ = std::move(pattern);
        command.name_.reset();
        return command;
    }
    /** Adds an argument after the name. */
    TmshCommand argument(TmshArgument argument) const {
        auto command = *this;
        command.arguments_.push_back(std::move(argument));
        return command;
    }

private:
    friend class TmshWriter;

    explicit TmshCommand(bigip_tmsh_verb verb) : verb_(verb) {}

    bigip_tmsh_command native(detail::NativeTmshText &memory, std::list<bigip_tmsh_query> &queries) const {
        const auto &arguments = memory.arguments(arguments_);
        return {verb_, memory.text(component_), memory.text(name_), memory.text(pattern_), arguments.data(),
                arguments.size(), query_ ? &queries.emplace_back(query_->native(memory)) : nullptr, memory.text(file_)};
    }

    bigip_tmsh_verb verb_;
    std::optional<std::string> component_, name_, pattern_, file_;
    std::vector<TmshArgument> arguments_;
    std::optional<TmshQuery> query_;
};

/** What the device does with a transaction or a configuration. */
enum class TmshMode : std::uint32_t {
    validate = BIGIP_TMSH_VALIDATE, /**< Find the errors, and change nothing. */
    apply = BIGIP_TMSH_APPLY /**< Make all the changes or none. */
};

/** How far a change came. */
enum class TmshDelivery : std::uint32_t {
    not_sent = BIGIP_DELIVERY_NOT_SENT, /**< The device did not get the change. */
    maybe_delivered = BIGIP_DELIVERY_MAYBE_DELIVERED, /**< The result is not known. Read the objects first. */
    answered = BIGIP_DELIVERY_ANSWERED /**< The device refused the change. */
};

/** The device did not confirm a change. The message has no value of a secret. */
class TmshError : public std::runtime_error {
public:
    /// Makes an error.
    TmshError(TmshDelivery delivery, const std::string &message) : std::runtime_error(message), delivery_(delivery) {}
    /** Returns how far the change came. */
    TmshDelivery delivery() const noexcept { return delivery_; }

private:
    TmshDelivery delivery_;
};

namespace detail {
using TmshOutputHandle = std::unique_ptr<const bigip_tmsh_output, decltype(&bigip_tmsh_output_free)>;

inline TmshOutput tmsh_output(const bigip_tmsh_output *output) {
    bigip_tmsh_output_view info{};
    bigip_tmsh_output_info(output, &info);
    TmshOutput result{std::string(view(info.text)), {}, {}, std::nullopt};
    bigip_bytes text{};
    for (std::size_t i = 0; bigip_tmsh_output_warning(output, i, &text); ++i) result.warnings.emplace_back(view(text));
    for (std::size_t i = 0; bigip_tmsh_output_option(output, i, &text); ++i) result.options.emplace_back(view(text));
    if (!info.has_entries) return result;
    auto &entries = result.entries.emplace();
    entries.reserve(info.entry_count);
    bigip_tmsh_entry entry{};
    for (std::size_t i = 0; bigip_tmsh_output_entry(output, i, &entry); ++i) {
        auto &row = entries.emplace_back();
        row.header = view(entry.header);
        if (entry.name.length) row.name = std::string(view(entry.name));
        row.body = view(entry.body);
        bigip_tmsh_setting setting{};
        for (std::size_t j = 0; bigip_tmsh_output_setting(output, i, j, &setting); ++j) {
            row.settings.emplace_back(view(setting.name), view(setting.value));
        }
    }
    return result;
}

template <typename Read>
TmshOutput tmsh_read(Read read) {
    const NativeCall call;
    char *message = nullptr;
    const TmshOutputHandle output(read(&message), bigip_tmsh_output_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!output) call.fail(std::runtime_error(error ? error.get() : "Cannot read through tmsh"));
    return tmsh_output(output.get());
}
}

/**
 * Changes a device through tmsh. It sends each change one time. It does not read the objects before
 * or after, and it does not save the configuration. To save it, run TmshVerb::save with `sys config`.
 * See @ref cpp_tmsh_change_example.
 */
class TmshWriter {
private:
    template <typename Change>
    static auto change(Change send) {
        const detail::NativeCall call;
        bigip_tmsh_delivery delivery = 0;
        char *message = nullptr;
        const auto result = send(&delivery, &message);
        const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
        if (!result) {
            call.fail(TmshError(static_cast<TmshDelivery>(delivery), error ? error.get() : "Cannot change the device"));
        }
        return result;
    }

public:
    /** Opens a connection for writes as Writer does. SSH, iControl REST and your own driver can change a device. */
    template <typename Connection>
    explicit TmshWriter(const Connection &connection, const std::optional<SecretSource> &secrets = std::nullopt)
        : writer_(connection, secrets) {}

    /**
     * Returns the writer with a different limit for each change. The limit is 30 seconds if you do
     * not set it. Over iControl REST, a request also has the limit of its connection.
     */
    TmshWriter within(std::chrono::duration<double> limit) && {
        if (!(limit.count() > 0)) throw std::invalid_argument("The limit must be more than zero seconds");
        limit_ = limit.count();
        return std::move(*this);
    }

    /** Reads through the same connection. A failure throws std::runtime_error. */
    TmshOutput read(const TmshQuery &query) const {
        detail::NativeTmshText memory;
        const auto native = query.native(memory);
        return detail::tmsh_read([&](char **error) { return bigip_writer_tmsh(writer_.writer_.get(), &native, error); });
    }

    /**
     * Runs one command, and returns its text.
     * @throws TmshError If the command is not valid or the device did not confirm it.
     */
    std::string run(const TmshCommand &command) const {
        detail::NativeTmshText memory;
        std::list<bigip_tmsh_query> queries;
        const auto native = command.native(memory, queries);
        const detail::TmshOutputHandle output(change([&](auto *delivery, char **error) {
            return bigip_tmsh_run(writer_.writer_.get(), &native, limit_, delivery, error);
        }), bigip_tmsh_output_free);
        return detail::tmsh_output(output.get()).text;
    }

    /**
     * Runs commands in one transaction. Each one must create, modify or delete one object.
     * @throws TmshError If a command is not valid or the device did not confirm the transaction. If the
     *     device refused it, nothing changed.
     */
    void transaction(const std::vector<TmshCommand> &commands, TmshMode mode) const {
        detail::NativeTmshText memory;
        std::list<bigip_tmsh_query> queries;
        std::vector<bigip_tmsh_command> natives;
        for (const auto &command : commands) natives.push_back(command.native(memory, queries));
        change([&](auto *delivery, char **error) {
            return bigip_tmsh_transaction(writer_.writer_.get(), natives.data(), natives.size(),
                                          static_cast<bigip_tmsh_mode>(mode), limit_, delivery, error);
        });
    }

    /**
     * Merges configuration text, such as the stanzas of an SCF. This is the way to send an iRule. Do
     * not send a secret over iControl REST: the process list of the device shows the text for a short time.
     * @throws TmshError If the device did not confirm the merge.
     */
    void merge(std::string_view configuration, TmshMode mode) const {
        const bigip_bytes text{reinterpret_cast<const std::uint8_t *>(configuration.data()), configuration.size()};
        change([&](auto *delivery, char **error) {
            return bigip_tmsh_merge(writer_.writer_.get(), text, static_cast<bigip_tmsh_mode>(mode), limit_, delivery, error);
        });
    }

    /**
     * Changes the text of one object, as the `edit` command of tmsh does. The function gets the text
     * without the default values, and returns the new text, which the writer merges. A merge does not
     * remove a member of a list. Another user can change the object between the read and the merge.
     * @return False if the text is the same. Then the writer sends nothing.
     * @throws TmshError If the read failed or the device did not confirm the merge.
     */
    template <typename Edit>
    bool edit(std::string component, std::string name, TmshMode mode, Edit edit) const {
        std::string current;
        try {
            current = read(TmshQuery::list(std::move(component)).named(std::move(name)).without_defaults()).text;
        } catch (const std::runtime_error &error) {
            std::throw_with_nested(TmshError(TmshDelivery::not_sent, error.what()));
        }
        const std::string text = edit(static_cast<const std::string &>(current));
        if (text == current) return false;
        merge(text, mode);
        return true;
    }

private:
    Writer writer_;
    double limit_ = 0;
};

inline TmshOutput ReadSession::tmsh(const TmshQuery &query) const {
    detail::NativeTmshText memory;
    const auto native = query.native(memory);
    return detail::tmsh_read([&](char **error) { return bigip_session_tmsh(session_.get(), &native, error); });
}

}

#endif

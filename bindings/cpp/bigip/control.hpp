// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_CONTROL_HPP
#define TCL_LSP_BIGIP_BINDING_CONTROL_HPP

#include "call.hpp"
#include "secret.hpp"
#include "transport.hpp"
#include "model.hpp"
#include "../../c/bigip/control.h"
#include "../../c/bigip/report.h"

#include <algorithm>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <exception>
#include <functional>
#include <iterator>
#include <limits>
#include <map>
#include <memory>
#include <new>
#include <optional>
#include <ostream>
#include <stdexcept>
#include <string>
#include <string_view>
#include <system_error>
#include <type_traits>
#include <utility>
#include <variant>
#include <vector>

/**
 * @file
 * The front door: open an adaptor, get the device of an authority, load objects into a view, and
 * change them through a transaction, which gives a durable run and its outcome.
 *
 * Rules for every class here:
 *
 * - A handle, such as Adaptor, Device, Key, View, Transaction, Preview, Run, Prepared and Outcome,
 *   owns its object of the C library. You can move it but not copy it. The destructor frees the
 *   object.
 * - A std::string_view that a handle gives stays valid until that handle is destroyed. An
 *   Observation, a KeyView and a Change are views into their View or Preview.
 * - Each failure throws. The exception derives from bigip::error and from one standard type, as
 *   the taxonomy says. There is no second form with a result type: use the C API for that.
 * - Each function that does I/O takes a bigip::Call. With no Call, the work runs on the thread of
 *   the caller and has no limit. With a Call, the work runs on a thread of the library, and the wait
 *   ends when another thread calls Call::cancel() or when the limit of the Call passes. Then the
 *   wait throws bigip::cancelled_error, never bigip::deadline_error. A cancel before the admission
 *   ends the request: there is no run, and nothing is sent. After the admission, the run continues:
 *   error::run_id() has it, and Transaction::run() gives it.
 * - C++ is sync only.
 */

namespace bigip {

struct RrdArchiveOrigin;
struct RrdArchiveRequest;
struct RrdArchive;
class RrdArchiveProvider;

// ---------------------------------------------------------------------------------------------
// Errors

/** Value of a std::error_code in bigip::category(): the class of the taxonomy. Zero is not used. */
enum class error_class : int {
    invalid = 1, /**< The request is not correct. */
    unsupported, /**< The build, the driver or the module cannot do this. */
    missing_input, /**< A secret, a file or a value is not available. */
    unauthenticated, /**< The device refused the credentials. */
    denied, /**< The role or the partition does not permit the operation. */
    not_found, /**< The object, the file or the task does not exist. */
    conflict, /**< The object exists, a lock is held, or a fence exists. */
    stale, /**< The baseline changed after the plan. */
    refused, /**< The device examined the change and refused it. */
    unavailable, /**< The device or a service did not answer, after the retries. */
    exhausted, /**< A limit of the device or of the caller. */
    deadline, /**< A phase deadline of the run passed before an effect was possibly delivered. */
    cancelled, /**< The caller cancelled, or the limit of a wait passed. */
    integrity, /**< A digest, a readback or an invariant does not agree. */
    internal, /**< A fault in the library. */
    in_doubt, /**< An effect was possibly applied. Never a network or timeout condition. */
    partial, /**< Some items failed and others succeeded. */
    unknown /**< A class that this version does not know. It is never retryable. */
};

namespace detail {
inline const char *class_text(error_class value) noexcept {
    switch (value) {
    case error_class::invalid: return "invalid";
    case error_class::unsupported: return "unsupported";
    case error_class::missing_input: return "missing-input";
    case error_class::unauthenticated: return "unauthenticated";
    case error_class::denied: return "denied";
    case error_class::not_found: return "not-found";
    case error_class::conflict: return "conflict";
    case error_class::stale: return "stale";
    case error_class::refused: return "refused";
    case error_class::unavailable: return "unavailable";
    case error_class::exhausted: return "exhausted";
    case error_class::deadline: return "deadline";
    case error_class::cancelled: return "cancelled";
    case error_class::integrity: return "integrity";
    case error_class::internal: return "internal";
    case error_class::in_doubt: return "in-doubt";
    case error_class::partial: return "partial";
    case error_class::unknown: break;
    }
    return "unknown";
}

inline error_class class_of(std::string_view text) noexcept {
    for (int value = static_cast<int>(error_class::invalid); value < static_cast<int>(error_class::in_doubt); ++value) {
        if (text == class_text(static_cast<error_class>(value))) return static_cast<error_class>(value);
    }
    return error_class::unknown;
}

class ErrorCategory final : public std::error_category {
public:
    const char *name() const noexcept override { return "bigip"; }
    std::string message(int value) const override { return class_text(static_cast<error_class>(value)); }
    // Only a class with the same meaning maps to a standard condition. An error in doubt maps to none.
    std::error_condition default_error_condition(int value) const noexcept override {
        switch (static_cast<error_class>(value)) {
        case error_class::unsupported: return std::errc::not_supported;
        case error_class::unauthenticated:
        case error_class::denied: return std::errc::permission_denied;
        case error_class::exhausted: return std::errc::resource_unavailable_try_again;
        case error_class::cancelled: return std::errc::operation_canceled;
        default: return {value, *this};
        }
    }
};

/** The fields of one error, copied from the C library. */
struct ErrorRecord {
    std::string kind, code, class_name, message, retry, delivery;
    bool retryable = false;
    bool in_doubt = false;
    std::optional<std::string> run, attempt, winner, operation, device, source, step;
    std::optional<std::uint16_t> native_status;
    std::optional<std::chrono::seconds> retry_after;
    std::size_t attempts = 0;
    int error_number = 0;
    std::shared_ptr<const ErrorRecord> cause;
    std::vector<std::pair<std::string, std::shared_ptr<const ErrorRecord>>> outcomes;
    std::string record;
};
}

/** The category of the library. Its value is an error_class. */
inline const std::error_category &category() noexcept {
    static const detail::ErrorCategory instance;
    return instance;
}

/** Makes a std::error_code of the library. */
inline std::error_code make_error_code(error_class value) noexcept { return {static_cast<int>(value), category()}; }

}

namespace std {
template <> struct is_error_code_enum<bigip::error_class> : true_type {};
}

namespace bigip {

/**
 * The fields of an error of the taxonomy. Each exception of the library derives from this mixin and
 * from one standard type, so `catch (const std::exception &)` and `catch (const bigip::error &)` both
 * work. Transaction::check() and Preview::blockers() give it as a value. The fields never hold the
 * value of a secret.
 */
class error {
public:
    /** For the library. */
    explicit error(std::shared_ptr<const detail::ErrorRecord> record) noexcept : record_(std::move(record)) {}
    virtual ~error() = default;

    /** Kind: `error`, `in-doubt`, `lost-race` or `partial`. */
    const std::string &kind() const noexcept { return record_->kind; }
    /**
     * Stable code with a namespace, such as `bigip.preview.changed`. The name is not code(),
     * because std::system_error has a code() too.
     */
    const std::string &code_text() const noexcept { return record_->code; }
    /** Class of the taxonomy as text, such as `stale`. An error in doubt has the class of its last cause. */
    const std::string &class_name() const noexcept { return record_->class_name; }
    /** Message for people. */
    const std::string &message() const noexcept { return record_->message; }
    /** Advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or `operator-action`. */
    const std::string &retry() const noexcept { return record_->retry; }
    /** Delivery that the transport reported, such as `not-sent` or `maybe-delivered`. */
    const std::string &delivery() const noexcept { return record_->delivery; }
    /** The one retry question: true if the same call can run again. */
    bool retryable() const noexcept { return record_->retryable; }
    /**
     * The run ID from an uncertain result or a wait that stopped after admission,
     * or an empty optional when the error has no ID. Copy the ID before the error
     * is destroyed if you need to keep it. Reopen it in the same journal with
     * @ref bigip::Adaptor::run "Adaptor::run()". See @ref cpp_checked_run_lookup "the checked-run example".
     */
    const std::optional<std::string> &run_id() const noexcept { return record_->run; }
    /** Attempt of an error in doubt. */
    const std::optional<std::string> &attempt() const noexcept { return record_->attempt; }
    /** Run that won a lost race. */
    const std::optional<std::string> &winner() const noexcept { return record_->winner; }
    /** HTTP status of the device. */
    std::optional<std::uint16_t> native_status() const noexcept { return record_->native_status; }
    /** Name of the operation, such as `adaptor.commit`. */
    const std::optional<std::string> &operation() const noexcept { return record_->operation; }
    /** Authority of the device. */
    const std::optional<std::string> &device() const noexcept { return record_->device; }
    /** Layer and driver, such as `driver:rest`. */
    const std::optional<std::string> &source() const noexcept { return record_->source; }
    /** Native step that the device refused. A refused_error has it. */
    const std::optional<std::string> &step() const noexcept { return record_->step; }
    /** Delay of `after-delay` advice. */
    std::optional<std::chrono::seconds> retry_after() const noexcept { return record_->retry_after; }
    /** Number of failed tries of the exchange. */
    std::size_t attempts() const noexcept { return record_->attempts; }
    /** True for an error in doubt: an effect was possibly applied. Never send again. */
    bool in_doubt() const noexcept { return record_->in_doubt; }
    /**
     * The nearest std::errc of the class, such as errc::connection_refused for an unavailable_error.
     * An error in doubt and a partial error have none, because they are never a network failure or
     * a timeout.
     */
    std::optional<std::errc> errc() const noexcept {
        if (record_->in_doubt || record_->kind == "partial" || record_->error_number == 0) return std::nullopt;
        return static_cast<std::errc>(record_->error_number);
    }
    /**
     * The error of the layer below. A thrown error also holds it as a std::nested_exception, so
     * std::rethrow_if_nested gives it.
     */
    std::optional<error> cause() const;
    /**
     * The items of a partial error, such as the participants of an estate: each name with its error,
     * or no error if the item succeeded. Another error has no items.
     */
    std::vector<std::pair<std::string, std::optional<error>>> outcomes() const;
    /** The whole record as JSON, with the outcomes of a partial error. */
    const std::string &record() const noexcept { return record_->record; }

    /** The class in bigip::category(). An error in doubt and a partial error have their own value. */
    std::error_code error_code() const noexcept {
        if (record_->kind == "in-doubt") return make_error_code(error_class::in_doubt);
        if (record_->kind == "partial") return make_error_code(error_class::partial);
        return make_error_code(detail::class_of(record_->class_name));
    }

    /** Throws the exception of this error, with its type. The cause is nested in it. */
    [[noreturn]] void raise() const;

    /**
     * The error of a record from record(), such as a record from another process.
     * @throws invalid_error If the text is not the record of an error.
     */
    static error from_record(std::string_view json);

protected:
    static std::string what_text(const detail::ErrorRecord &record) {
        return record.message + " (" + record.code + ")";
    }
    const detail::ErrorRecord &fields() const noexcept { return *record_; }

private:
    std::shared_ptr<const detail::ErrorRecord> record_;
};

#define BIGIP_ERROR_TYPE(name, base)                                                                             \
    class name : public base, public error {                                                                     \
    public:                                                                                                      \
        explicit name(const std::shared_ptr<const detail::ErrorRecord> &record)                                  \
            : base(what_text(*record)), error(record) {}                                                         \
    };
#define BIGIP_SYSTEM_ERROR_TYPE(name, value)                                                                     \
    class name : public std::system_error, public error {                                                        \
    public:                                                                                                      \
        explicit name(const std::shared_ptr<const detail::ErrorRecord> &record)                                  \
            : std::system_error(make_error_code(error_class::value), what_text(*record)), error(record) {}       \
    };

/** `invalid`: the request is not correct. Fix the input. */
BIGIP_ERROR_TYPE(invalid_error, std::invalid_argument)
/** `unsupported`: the build, the driver or the module cannot do this. It matches errc::not_supported. */
BIGIP_SYSTEM_ERROR_TYPE(unsupported_error, unsupported)
/** `missing-input`: a secret, a file or a value is not available. */
BIGIP_ERROR_TYPE(missing_input_error, std::runtime_error)
/** `unauthenticated`: the device refused the credentials. It matches errc::permission_denied. */
BIGIP_SYSTEM_ERROR_TYPE(unauthenticated_error, unauthenticated)
/** `denied`: the role or the partition does not permit the operation. It matches errc::permission_denied. */
BIGIP_SYSTEM_ERROR_TYPE(denied_error, denied)
/** `not-found`: the object, the file or the task does not exist. */
BIGIP_ERROR_TYPE(not_found_error, std::out_of_range)
/** `bigip.view.not-loaded`: the view did not load a link or a kind. Load it, then read again. */
BIGIP_ERROR_TYPE(not_loaded_error, std::out_of_range)
/** `conflict`: the object exists, a lock is held, or a fence exists. */
BIGIP_ERROR_TYPE(conflict_error, std::runtime_error)
/** `stale`: the baseline changed after the plan. Read again and plan again. */
BIGIP_ERROR_TYPE(stale_error, std::runtime_error)
/** `refused`: the device examined the change and refused it. */
BIGIP_ERROR_TYPE(refused_error, std::runtime_error)
/**
 * `unavailable`: the device or a service did not answer, after the retries. Its code() has the errc
 * of the cause, such as errc::connection_refused or errc::connection_reset. error_code() is in
 * bigip::category().
 */
class unavailable_error : public std::system_error, public error {
public:
    explicit unavailable_error(const std::shared_ptr<const detail::ErrorRecord> &record)
        : std::system_error(record->error_number == 0
                                ? make_error_code(error_class::unavailable)
                                : std::make_error_code(static_cast<std::errc>(record->error_number)),
                            what_text(*record)),
          error(record) {}
};
/** `exhausted`: a limit of the device or of the caller. It matches errc::resource_unavailable_try_again. */
BIGIP_SYSTEM_ERROR_TYPE(exhausted_error, exhausted)
/** `deadline`: a phase deadline of the run passed before an effect was possibly delivered. */
BIGIP_ERROR_TYPE(deadline_error, std::runtime_error)
/** `integrity`: a digest, a readback or an invariant does not agree. Stop, and report. */
BIGIP_ERROR_TYPE(integrity_error, std::runtime_error)
/** `internal`: a fault in the library. */
BIGIP_ERROR_TYPE(internal_error, std::logic_error)
/** A class that this version does not know. It is never retryable. */
BIGIP_ERROR_TYPE(unknown_error, std::runtime_error)
/**
 * An effect was possibly applied. Keep run_id(), and use Adaptor::run() and Run::outcome() later.
 * Never send again. It is never a network or timeout error.
 */
BIGIP_ERROR_TYPE(in_doubt_error, std::runtime_error)
/** Some items or participants failed and others succeeded. outcomes() has each item. */
BIGIP_ERROR_TYPE(partial_error, std::runtime_error)

#undef BIGIP_ERROR_TYPE
#undef BIGIP_SYSTEM_ERROR_TYPE

/** A different run committed the same fence. Read the winner(). */
class lost_race_error : public conflict_error {
public:
    explicit lost_race_error(const std::shared_ptr<const detail::ErrorRecord> &record) : conflict_error(record) {}
};

/**
 * `cancelled`: Call::cancel() ended a wait, with the code `bigip.wait.cancelled`, or the limit of
 * the Call passed, as timeout_error. It matches errc::operation_canceled. It ends the wait and never
 * the run. After the admission, run_id() has the run, and Transaction::run() gives it. Before the
 * admission, the request ends: there is no run, and nothing is sent.
 */
class cancelled_error : public std::system_error, public error {
public:
    explicit cancelled_error(const std::shared_ptr<const detail::ErrorRecord> &record)
        : cancelled_error(make_error_code(error_class::cancelled), record) {}

protected:
    cancelled_error(std::error_code code, const std::shared_ptr<const detail::ErrorRecord> &record)
        : std::system_error(code, what_text(*record)), error(record) {}
};

/**
 * `bigip.wait.timeout`: the limit of a Call passed. It is a cancelled_error, with the native timeout
 * of C++: its code() is errc::timed_out. Its class is `cancelled`, never `deadline`.
 */
class timeout_error : public cancelled_error {
public:
    explicit timeout_error(const std::shared_ptr<const detail::ErrorRecord> &record)
        : cancelled_error(std::make_error_code(std::errc::timed_out), record) {}
};

namespace detail {
inline std::string error_text(const char *text) { return text ? text : ""; }

inline std::optional<std::string> error_optional(const char *text) {
    return text ? std::optional<std::string>(text) : std::nullopt;
}

inline std::shared_ptr<const ErrorRecord> error_record(const bigip_error *native) {
    auto record = std::make_shared<ErrorRecord>();
    record->in_doubt = bigip_error_is_in_doubt(native);
    record->operation = error_optional(bigip_error_operation(native));
    record->device = error_optional(bigip_error_device(native));
    record->source = error_optional(bigip_error_source(native));
    record->step = error_optional(bigip_error_step(native));
    if (const auto seconds = bigip_error_retry_after(native)) {
        record->retry_after = std::chrono::seconds(static_cast<std::chrono::seconds::rep>(seconds));
    }
    record->attempts = bigip_error_attempts(native);
    record->error_number = bigip_error_errno(native);
    if (const auto *cause = bigip_error_cause(native)) record->cause = error_record(cause);
    for (std::size_t i = 0; i < bigip_error_outcome_count(native); ++i) {
        const auto *failure = bigip_error_outcome_error(native, i);
        record->outcomes.emplace_back(error_text(bigip_error_outcome_name(native, i)),
                                      failure ? error_record(failure) : nullptr);
    }
    record->kind = error_text(bigip_error_kind(native));
    record->code = error_text(bigip_error_code(native));
    record->class_name = error_text(bigip_error_class(native));
    record->message = error_text(bigip_error_message(native));
    record->retry = error_text(bigip_error_retry(native));
    record->delivery = error_text(bigip_error_delivery(native));
    record->retryable = bigip_error_retryable(native);
    record->run = error_optional(bigip_error_run(native));
    record->attempt = error_optional(bigip_error_attempt(native));
    record->winner = error_optional(bigip_error_winner(native));
    if (const auto status = bigip_error_native_status(native)) record->native_status = status;
    record->record = error_text(bigip_error_record(native));
    // An open set: a class that this version does not know is never retryable.
    if (class_of(record->class_name) == error_class::unknown) record->retryable = false;
    return record;
}

/** An argument that the binding refuses before it calls the C library. */
inline std::shared_ptr<const ErrorRecord> argument_record(const std::string &message) {
    auto record = std::make_shared<ErrorRecord>();
    record->kind = "error";
    record->code = "bigip.c.argument";
    record->class_name = "invalid";
    record->message = message;
    record->retry = "never";
    record->delivery = "not-sent";
    record->record = "{}";
    return record;
}

/** Gives the typed exception of a record to `apply`, which throws it. */
template <typename Apply>
void with_typed(const std::shared_ptr<const ErrorRecord> &record, Apply &&apply) {
    if (record->kind == "in-doubt") return apply(in_doubt_error(record));
    if (record->kind == "partial") return apply(partial_error(record));
    if (record->kind == "lost-race") return apply(lost_race_error(record));
    if (record->code == "bigip.wait.timeout") return apply(timeout_error(record));
    if (record->code == "bigip.view.not-loaded") return apply(not_loaded_error(record));
    switch (class_of(record->class_name)) {
    case error_class::invalid: return apply(invalid_error(record));
    case error_class::unsupported: return apply(unsupported_error(record));
    case error_class::missing_input: return apply(missing_input_error(record));
    case error_class::unauthenticated: return apply(unauthenticated_error(record));
    case error_class::denied: return apply(denied_error(record));
    case error_class::not_found: return apply(not_found_error(record));
    case error_class::conflict: return apply(conflict_error(record));
    case error_class::stale: return apply(stale_error(record));
    case error_class::refused: return apply(refused_error(record));
    case error_class::unavailable: return apply(unavailable_error(record));
    case error_class::exhausted: return apply(exhausted_error(record));
    case error_class::deadline: return apply(deadline_error(record));
    case error_class::cancelled: return apply(cancelled_error(record));
    case error_class::integrity: return apply(integrity_error(record));
    case error_class::internal: return apply(internal_error(record));
    default: return apply(unknown_error(record));
    }
}

/**
 * Throws the typed exception of a record. The error of the layer below is nested in it, as
 * std::throw_with_nested does. `root` is the exception of a driver or a resolver: it is nested in
 * the last error of the chain.
 */
[[noreturn]] inline void throw_typed(const std::shared_ptr<const ErrorRecord> &record, std::exception_ptr root) {
    const auto nest = [&record] {
        with_typed(record, [](const auto &typed) { std::throw_with_nested(typed); });
    };
    if (record->cause) {
        try {
            throw_typed(record->cause, std::move(root));
        } catch (...) {
            nest();
        }
    } else if (root) {
        try {
            std::rethrow_exception(root);
        } catch (...) {
            nest();
        }
    }
    with_typed(record, [](const auto &typed) { throw typed; });
    throw internal_error(record);
}

[[noreturn]] inline void throw_argument(const std::string &message) {
    throw invalid_error(argument_record(message));
}

/** Copies a text for C. A NUL byte throws invalid_error. */
inline std::string c_text(std::string_view value) {
    if (value.find('\0') != std::string_view::npos) throw_argument("A text argument contains a NUL byte");
    return std::string(value);
}

inline std::uint32_t limit_ms(std::chrono::milliseconds timeout) {
    if (timeout.count() < 0) throw_argument("The limit of the call is less than zero");
    using Limit = std::numeric_limits<std::uint32_t>;
    return timeout.count() > static_cast<std::chrono::milliseconds::rep>(Limit::max())
               ? Limit::max()
               : static_cast<std::uint32_t>(timeout.count());
}

inline std::uint64_t age_ms(std::chrono::milliseconds age) {
    if (age.count() < 0) throw_argument("The age of an answer is less than zero");
    return static_cast<std::uint64_t>(age.count());
}

/**
 * Calls one function of control.h. A failure throws the typed exception. The exception of a driver
 * or a resolver that ran on this thread during the call is nested in it.
 */
template <typename Call>
void control_call(Call call) {
    const NativeCall native;
    bigip_error *raw = nullptr;
    if (call(&raw) == BIGIP_SUCCEEDED) return;
    const std::unique_ptr<bigip_error, decltype(&bigip_error_free)> owned(raw, bigip_error_free);
    if (!owned) throw internal_error(argument_record("The C library failed without an error"));
    throw_typed(error_record(owned.get()), native.take());
}

/** Checks one time that the library is from the release of the headers. */
inline void check_abi() {
    static const bool checked = [] {
        control_call([](bigip_error **error) { return bigip_abi_check(BIGIP_ABI_VERSION, error); });
        return true;
    }();
    static_cast<void>(checked);
}

template <typename Type, void (*Free)(Type *)>
struct Free_ {
    void operator()(Type *value) const noexcept { Free(value); }
};
template <typename Type, void (*Free)(Type *)>
using Owned = std::unique_ptr<Type, Free_<Type, Free>>;
}

inline void error::raise() const { detail::throw_typed(record_, nullptr); }

inline std::optional<error> error::cause() const {
    if (!record_->cause) return std::nullopt;
    return error(record_->cause);
}

inline std::vector<std::pair<std::string, std::optional<error>>> error::outcomes() const {
    std::vector<std::pair<std::string, std::optional<error>>> out;
    for (const auto &[name, failure] : record_->outcomes) {
        out.emplace_back(name, failure ? std::optional<error>(error(failure)) : std::nullopt);
    }
    return out;
}

inline error error::from_record(std::string_view json) {
    const auto text = detail::c_text(json);
    const std::unique_ptr<bigip_error, decltype(&bigip_error_free)> owned(bigip_error_from_record(text.c_str()),
                                                                          bigip_error_free);
    if (!owned) detail::throw_argument("The text is not the record of an error");
    return error(detail::error_record(owned.get()));
}

// ---------------------------------------------------------------------------------------------
// Call

/**
 * The limit and the cancellation of the waits that use it. Give it to each function that does I/O.
 * You can move it but not copy it. Destroy it only after each wait that uses it has returned.
 *
 * ```cpp
 * bigip::Call call(std::chrono::seconds(30));          // the limit counts from now
 * std::thread stop([&call] { wait_for_stop(); call.cancel(); });
 * const auto outcome = tx.commit(call);                // throws bigip::cancelled_error
 * ```
 */
class Call {
public:
    /** A call with no limit. Call::cancel() ends its waits. */
    Call() : Call(std::chrono::milliseconds::zero()) {}
    /**
     * A call with a limit, which counts from now, for each wait that uses it. Zero has no limit.
     * @throws invalid_error If the limit is less than zero.
     */
    explicit Call(std::chrono::milliseconds limit) : call_(bigip_call_new(detail::limit_ms(limit))) {
        if (!call_) throw std::bad_alloc();
    }

    /** No call: the work runs on the thread of the caller, with no limit. It is the default of each wait. */
    static const Call &none() noexcept {
        static const Call none{nullptr};
        return none;
    }

    /** Ends each wait that uses the call, now and later. Any thread can call it. */
    void cancel() const noexcept { bigip_call_cancel(call_.get()); }
    /** True after cancel(). */
    bool cancelled() const noexcept { return call_ && bigip_call_cancelled(call_.get()); }
    /** The C handle, or nullptr for none(). It stays valid while the Call lives. */
    const bigip_call *native() const noexcept { return call_.get(); }

private:
    explicit Call(std::nullptr_t) noexcept {}
    detail::Owned<bigip_call, bigip_call_free> call_;
};

// ---------------------------------------------------------------------------------------------
// Values

/** An address, as text such as `10.0.0.1%2`. */
struct AddressText {
    std::string text; /**< The address as the source wrote it. */
    friend bool operator==(const AddressText &a, const AddressText &b) { return a.text == b.text; }
};

/** An endpoint, as text such as `/Common/web1:80`. parse_endpoint() gives its parts. */
struct EndpointText {
    std::string text; /**< The endpoint as the source wrote it. */
    friend bool operator==(const EndpointText &a, const EndpointText &b) { return a.text == b.text; }
};

class Value;

/** A list of values, such as the names of the members of a pool. */
struct List {
    std::vector<Value> items; /**< The items. */
    std::string text = {}; /**< The text form that the source gave. Empty as input. */
};

/**
 * A value of a field. The variant holds nothing for a null, text, an integer, a flag, an address,
 * an endpoint or a list. The constructors take the C++ type for each, so `5` is an integer and
 * `"x"` is text, never a flag.
 */
class Value {
public:
    /** The alternatives. std::monostate is a null. */
    using Variant = std::variant<std::monostate, std::string, std::int64_t, bool, AddressText, EndpointText, List>;

    Value() noexcept = default;
    Value(bool flag) : value_(flag) {}
    template <typename Integer,
              typename = std::enable_if_t<std::is_integral_v<Integer> && !std::is_same_v<Integer, bool>>>
    Value(Integer integer) : value_(static_cast<std::int64_t>(integer)) {}
    Value(const char *text) : value_(std::string(text)) {}
    Value(std::string_view text) : value_(std::string(text)) {}
    Value(std::string text) : value_(std::move(text)) {}
    Value(AddressText address) : value_(std::move(address)) {}
    Value(EndpointText endpoint) : value_(std::move(endpoint)) {}
    Value(List list) : value_(std::move(list)) {}

    /** The variant, for std::visit, std::get and std::holds_alternative. */
    const Variant &variant() const noexcept { return value_; }
    /** True for a null. */
    bool is_null() const noexcept { return std::holds_alternative<std::monostate>(value_); }
    /** The alternative of a type, or nullptr. */
    template <typename Type>
    const Type *get_if() const noexcept { return std::get_if<Type>(&value_); }

private:
    Variant value_;
};

inline bool operator==(const List &a, const List &b);
inline bool operator==(const Value &a, const Value &b) { return a.variant() == b.variant(); }
inline bool operator!=(const Value &a, const Value &b) { return !(a == b); }
inline bool operator==(const List &a, const List &b) { return a.items == b.items; }

/** A value that another resource gives later. Qualify refuses until a later edit gives it. */
struct Pending {
    std::string source; /**< What gives the value, such as `the cloud address`. */
};

/** A desired value of a converge: a value, a null, or a Pending value. */
using Desired = std::variant<Value, Pending>;

/** A field and its value, for Transaction::add() and Transaction::converge(). */
struct FieldValue {
    std::string_view name; /**< Catalogue name. */
    Desired value = Value(); /**< Value. A null in a converge gives the field back its default. */
};

/** The path of a field, such as `{"members", "/Common/web1:80", "ratio"}`. */
using Path = std::vector<std::string_view>;

namespace detail {
inline Value value_of(const bigip_data &data) {
    const auto text = [&data] { return data.text ? std::string(data.text) : std::string(); };
    switch (data.type) {
    case BIGIP_DATA_TEXT: return Value(text());
    case BIGIP_DATA_INTEGER: return Value(data.integer);
    case BIGIP_DATA_FLAG: return Value(data.flag);
    case BIGIP_DATA_ADDRESS: return Value(AddressText{text()});
    case BIGIP_DATA_ENDPOINT: return Value(EndpointText{text()});
    case BIGIP_DATA_LIST: {
        List list{{}, text()};
        list.items.reserve(data.count);
        for (std::size_t i = 0; i < data.count; ++i) list.items.push_back(value_of(data.items[i]));
        return Value(std::move(list));
    }
    default: return Value();
    }
}

/** Keeps the texts and the items of values while C reads them. */
class NativeValues {
public:
    bigip_data add(const Value &value) {
        bigip_data data{};
        std::visit([&](const auto &item) { fill(data, item); }, value.variant());
        return data;
    }

    const char *text(std::string_view value) {
        texts_.push_back(c_text(value));
        return texts_.back().c_str();
    }

    const char *const *texts(const std::vector<std::string_view> &values) {
        std::vector<const char *> pointers;
        for (const auto &value : values) pointers.push_back(text(value));
        arrays_.push_back(std::move(pointers));
        return arrays_.back().data();
    }

private:
    void fill(bigip_data &data, std::monostate) { data.type = BIGIP_DATA_NONE; }
    void fill(bigip_data &data, const std::string &item) { data.type = BIGIP_DATA_TEXT; data.text = text(item); }
    void fill(bigip_data &data, std::int64_t item) { data.type = BIGIP_DATA_INTEGER; data.integer = item; }
    void fill(bigip_data &data, bool item) { data.type = BIGIP_DATA_FLAG; data.flag = item; }
    void fill(bigip_data &data, const AddressText &item) { data.type = BIGIP_DATA_ADDRESS; data.text = text(item.text); }
    void fill(bigip_data &data, const EndpointText &item) { data.type = BIGIP_DATA_ENDPOINT; data.text = text(item.text); }
    void fill(bigip_data &data, const List &item) {
        std::vector<bigip_data> items;
        for (const auto &value : item.items) items.push_back(add(value));
        lists_.push_back(std::move(items));
        data.type = BIGIP_DATA_LIST;
        data.items = lists_.back().data();
        data.count = lists_.back().size();
        data.text = item.text.empty() ? nullptr : text(item.text);
    }

    // A deque keeps each element at its address when it grows.
    std::deque<std::string> texts_;
    std::deque<std::vector<const char *>> arrays_;
    std::deque<std::vector<bigip_data>> lists_;
};
}

// ---------------------------------------------------------------------------------------------
// Keys and views

class Key;

namespace model {
class Object;
template <typename Self>
class Ref;
}

namespace detail {
struct Handles;
}

/** The key of an object, lent by a Key or an Observation: its catalogue kind and its full name. */
class KeyView {
public:
    /** Catalogue kind, such as `ltm/pool`. */
    std::string_view kind() const noexcept { return bigip_key_kind(key_); }
    /** Full name, such as `/Common/checkout`. */
    std::string_view name() const noexcept { return bigip_key_name(key_); }
    /** The key of the object that has a part, or std::nullopt for a key of no part. */
    std::optional<KeyView> parent() const noexcept {
        const auto *parent = bigip_key_parent(key_);
        return parent ? std::optional<KeyView>(KeyView(parent)) : std::nullopt;
    }
    /**
     * The key of a part, such as a member of a pool: `ltm/pool/members` and `/Common/web1:80`.
     * Transaction::add() and Transaction::remove() take it. It does not depend on this key. No I/O.
     */
    Key part(std::string_view kind, std::string_view name) const;
    /** Two keys of parts are equal only if the same object has them. */
    friend bool operator==(const KeyView &a, const KeyView &b) noexcept {
        return a.kind() == b.kind() && a.name() == b.name() && a.parent() == b.parent();
    }
    friend bool operator!=(const KeyView &a, const KeyView &b) noexcept { return !(a == b); }

private:
    friend class Key;
    friend class Device;
    friend class View;
    friend class Observation;
    friend class Transaction;
    friend class Preview;
    friend class Claim;
    friend struct detail::Handles;
    explicit KeyView(const bigip_key *key) noexcept : key_(key) {}
    const bigip_key *key_;
};

/** The key of an object: its catalogue kind and its full name. A copy is cheap. It converts to a KeyView. */
class Key {
public:
    /**
     * The key of an object of a catalogue kind, such as `ltm/pool`. The name of the only object of its
     * kind is empty. No I/O.
     * @throws invalid_error If the catalogue does not have the kind.
     */
    Key(std::string_view kind, std::string_view name) {
        const auto kind_text = detail::c_text(kind);
        const auto name_text = detail::c_text(name);
        bigip_key *key = nullptr;
        detail::control_call(
            [&](bigip_error **error) { return bigip_key_new(kind_text.c_str(), name_text.c_str(), &key, error); });
        key_ = {key, bigip_key_free};
    }
    /** A copy of a lent key. */
    Key(KeyView key) { *this = key.parent() ? Key(*key.parent()).part(key.kind(), key.name()) : Key(key.kind(), key.name()); }
    /** The key of an object of the model, or of its name. */
    template <typename Named, typename = std::enable_if_t<
                                  std::is_convertible_v<decltype(std::declval<const Named &>().ref()), KeyView>>>
    Key(const Named &named) : Key(KeyView(named.ref())) {}

    std::string_view kind() const noexcept { return bigip_key_kind(key_.get()); }
    std::string_view name() const noexcept { return bigip_key_name(key_.get()); }
    operator KeyView() const noexcept { return KeyView(key_.get()); }
    /** As KeyView::parent(). The view is valid while this key lives. */
    std::optional<KeyView> parent() const noexcept { return KeyView(key_.get()).parent(); }
    /** As KeyView::part(). */
    Key part(std::string_view kind, std::string_view name) const { return KeyView(key_.get()).part(kind, name); }

private:
    friend class KeyView;
    friend class Device;
    friend struct detail::Handles;
    explicit Key(bigip_key *key) : key_(key, bigip_key_free) {}
    std::shared_ptr<const bigip_key> key_;
};

/** The copy that traffic uses in the place of an original, from Device::present_copy(). */
struct PresentCopy {
    Key key;
    /** The digest of its state, which changes with each change of the copy. */
    std::string version;
};

inline Key KeyView::part(std::string_view kind, std::string_view name) const {
    const auto kind_text = detail::c_text(kind);
    const auto name_text = detail::c_text(name);
    bigip_key *part = nullptr;
    detail::control_call(
        [&](bigip_error **error) { return bigip_key_part(key_, kind_text.c_str(), name_text.c_str(), &part, error); });
    return Key(part);
}

/** State of a field. */
enum class FieldState : std::uint32_t {
    known = BIGIP_FIELD_KNOWN, /**< The field has a value. */
    null = BIGIP_FIELD_NULL, /**< The source gave an explicit null. */
    unset = BIGIP_FIELD_UNSET, /**< The source proved that the field is not set. */
    unread = BIGIP_FIELD_UNREAD, /**< The source did not give the field. */
    opaque = BIGIP_FIELD_OPAQUE /**< A value that the catalogue does not describe. The value is its text. */
};

/** One field of an observation. */
struct Field {
    std::string_view name; /**< Catalogue name. */
    FieldState state; /**< State. */
    Value value; /**< Value of a known field, and the text of an opaque one. Otherwise a null. */
};

/** The value of a field from one driver of the device. */
struct SourceField {
    std::string_view source; /**< The driver, such as `rest`. */
    Field field; /**< Its value. */
};

/**
 * One field that two or more drivers of a device give with different values. The view keeps the
 * value of the first driver in the order of the profile. The views are valid while the View lives.
 */
struct SourceDifference {
    KeyView key; /**< The object or the part. */
    std::string_view field; /**< Catalogue name. */
    std::optional<Field> kept; /**< The value that the view keeps, or std::nullopt. */
    std::string_view source; /**< The first driver in the order of the profile. */
    std::vector<SourceField> others; /**< The value of each other driver. */
};

/** Whether an object exists. */
enum class Presence : std::int32_t {
    absent = 0, /**< A read proved that the object does not exist. */
    present = 1, /**< The object exists. */
    unknown = -1 /**< No source can tell. */
};

/** Object classification from observed evidence. */
enum class ClassificationKind : std::uint32_t {
    unknown = BIGIP_CLASSIFICATION_UNKNOWN,
    system = BIGIP_CLASSIFICATION_SYSTEM,
    user = BIGIP_CLASSIFICATION_USER
};

/** Classification and marker provenance. The strings borrow the observation. */
struct Classification {
    ClassificationKind kind = ClassificationKind::unknown;
    std::string_view field;
    std::string_view source;
    std::optional<std::uint64_t> revision;
};

/** The facts about one object from one source. Valid while the owning View or RestInventory lives. */
class Observation {
public:
    KeyView key() const noexcept { return KeyView(bigip_observation_key(observation_)); }
    /** Source of the facts, such as `rest` or `archive`. */
    std::string_view source() const noexcept { return bigip_observation_source(observation_); }
    /**
     * The driver that gave a field: source(), or another driver of the device when the driver of
     * source() does not give the field.
     */
    std::string_view source_of(std::string_view name) const {
        const auto text = detail::c_text(name);
        const auto *driver = bigip_observation_field_source(observation_, text.c_str());
        return driver ? std::string_view(driver) : source();
    }
    /** The driver of each field that another driver of the device gave, by catalogue name. */
    std::map<std::string_view, std::string_view> sources() const {
        std::map<std::string_view, std::string_view> sources;
        const auto own = source();
        const auto count = bigip_observation_field_count(observation_);
        for (std::size_t i = 0; i < count; ++i) {
            const char *name = bigip_observation_field_at(observation_, i)->name;
            const auto *driver = bigip_observation_field_source(observation_, name);
            if (driver && own != driver) sources.emplace(name, driver);
        }
        return sources;
    }
    /**
     * Each field that another driver gives with a different value: the value of each other driver,
     * by catalogue name. The field keeps the value of the first driver.
     */
    std::map<std::string_view, std::vector<SourceField>> differences() const;
    Presence presence() const noexcept { return static_cast<Presence>(bigip_observation_presence(observation_)); }
    /** Revision of the object, if the source gives one. */
    std::optional<std::uint64_t> revision() const noexcept {
        std::uint64_t revision = 0;
        if (!bigip_observation_revision(observation_, &revision)) return std::nullopt;
        return revision;
    }
    /** Returns the observed classification and its source without I/O. */
    Classification classification() const noexcept {
        const auto evidence = bigip_observation_classification(observation_);
        if (!evidence.field) return {};
        return {static_cast<ClassificationKind>(evidence.kind), evidence.field, evidence.source,
                evidence.has_revision ? std::optional<std::uint64_t>(evidence.revision) : std::nullopt};
    }
    /** Each field, in name order. */
    std::vector<Field> fields() const {
        std::vector<Field> fields;
        const auto count = bigip_observation_field_count(observation_);
        for (std::size_t i = 0; i < count; ++i) fields.push_back(field_of(*bigip_observation_field_at(observation_, i)));
        return fields;
    }
    /** A field by catalogue name, or std::nullopt if the source did not give it. */
    std::optional<Field> field(std::string_view name) const {
        const auto text = detail::c_text(name);
        const auto *field = bigip_observation_field(observation_, text.c_str());
        if (!field) return std::nullopt;
        return field_of(*field);
    }
    /** A field by catalogue name. @throws std::out_of_range If the source did not give it. */
    Field at(std::string_view name) const {
        auto found = field(name);
        if (!found) throw std::out_of_range("The observation has no field " + std::string(name));
        return std::move(*found);
    }
    /** Number of parts, such as the members of a pool. */
    std::size_t part_count() const noexcept { return bigip_observation_part_count(observation_); }
    /** Name of a part, such as `/Common/web1:80`. */
    std::string_view part_name(std::size_t index) const {
        const auto *name = index < part_count() ? bigip_observation_part_name(observation_, index) : nullptr;
        if (!name) throw std::out_of_range("The observation has no such part");
        return name;
    }
    /** A part by index. */
    Observation part(std::size_t index) const {
        const auto *part = index < part_count() ? bigip_observation_part_at(observation_, index) : nullptr;
        if (!part) throw std::out_of_range("The observation has no such part");
        return Observation(part, view_);
    }
    /** A part by name, or std::nullopt. */
    std::optional<Observation> part(std::string_view name) const {
        for (std::size_t i = 0; i < part_count(); ++i) {
            if (part_name(i) == name) return part(i);
        }
        return std::nullopt;
    }
    /** The nested blocks of a field, such as `explicit-proxy` of an HTTP profile, in the order of the device. */
    std::vector<Observation> blocks(const char *field) const {
        std::vector<Observation> blocks;
        while (const auto *block = bigip_observation_block_at(observation_, field, blocks.size())) {
            blocks.push_back(Observation(block, view_));
        }
        return blocks;
    }

private:
    friend class View;
    friend class RestInventory;
    friend class InventorySnapshot;
    friend class InventoryPage;
    friend struct detail::Handles;
    Observation(const bigip_observation *observation, const bigip_view *view) noexcept
        : observation_(observation), view_(view) {}
    static Field field_of(const bigip_field &field) {
        return {field.name, static_cast<FieldState>(field.state), detail::value_of(field.value)};
    }
    const bigip_observation *observation_;
    const bigip_view *view_;
};

/** A kind that the device refused in a partial load. */
struct RefusedKind {
    std::string kind; /**< Catalogue kind, such as `asm/policy`. */
    error reason; /**< Why the device refused it. */
};

/**
 * A loaded view. It never changes, and access does no I/O. A copy is cheap, and shares the objects.
 *
 * The typed functions need the header of the module, such as bigip/model/ltm.hpp:
 *
 * ```cpp
 * const auto server = view.at<ltm::Virtual>("/Shop/checkout");
 * for (const auto &pool : view.all<ltm::Pool>()) std::cout << pool.name() << '\n';
 * ```
 *
 * To iterate the view gives each observation, in key order: the facts without the types of the model.
 */
class View {
public:
    /** Iterator over the observations. */
    class iterator {
    public:
        using iterator_category = std::forward_iterator_tag;
        using value_type = Observation;
        using difference_type = std::ptrdiff_t;
        using pointer = void;
        using reference = Observation;
        Observation operator*() const { return Observation(bigip_view_at(view_, index_), view_); }
        iterator &operator++() noexcept { ++index_; return *this; }
        iterator operator++(int) noexcept { auto copy = *this; ++index_; return copy; }
        friend bool operator==(const iterator &a, const iterator &b) noexcept { return a.index_ == b.index_; }
        friend bool operator!=(const iterator &a, const iterator &b) noexcept { return a.index_ != b.index_; }

    private:
        friend class View;
        iterator(const bigip_view *view, std::size_t index) noexcept : view_(view), index_(index) {}
        const bigip_view *view_;
        std::size_t index_;
    };

    std::string_view authority() const noexcept { return bigip_view_authority(view_.get()); }
    std::size_t size() const noexcept { return bigip_view_count(view_.get()); }
    bool empty() const noexcept { return size() == 0; }
    iterator begin() const noexcept { return iterator(view_.get(), 0); }
    iterator end() const noexcept { return iterator(view_.get(), size()); }
    /**
     * The object of a kind with a name. The only object of its kind needs no name.
     * @throws not_found_error If the device does not have it.
     * @throws not_loaded_error If the load did not read it.
     */
    template <typename Kind>
    Kind at(std::string_view name = {}) const;
    /** The object of a name, such as `ltm::Pool::named("/Common/web")`. */
    template <typename Kind>
    Kind at(const model::Ref<Kind> &name) const;
    /**
     * The object of a kind with a name, or std::nullopt if the device does not have it.
     * @throws not_loaded_error If the load did not read it, so the view cannot tell.
     */
    template <typename Kind>
    std::optional<Kind> find(std::string_view name = {}) const;
    /**
     * Each object of a kind. An empty vector is a proof that the device has none.
     * @throws not_loaded_error If the load did not read the kind.
     */
    template <typename Kind>
    std::vector<Kind> all() const;
    /** Each object, of any kind. Object::as() gives its type. */
    std::vector<model::Object> objects() const;
    /** The time of the oldest answer in this view, or std::nullopt if the source does not tell it. */
    std::optional<std::chrono::system_clock::time_point> read_at() const noexcept {
        std::int64_t unix_ms = 0;
        if (!bigip_view_read_at(view_.get(), &unix_ms)) return std::nullopt;
        return std::chrono::system_clock::time_point(std::chrono::milliseconds(unix_ms));
    }
    /** The kinds that the device refused. Only a load with LoadOptions::partial has them. */
    std::vector<RefusedKind> refused() const {
        std::vector<RefusedKind> refused;
        for (std::size_t i = 0; i < bigip_view_refused_count(view_.get()); ++i) {
            const char *kind = bigip_view_refused_at(view_.get(), i);
            bigip_error *raw = nullptr;
            static_cast<void>(bigip_view_check_kind(view_.get(), kind, &raw));
            const std::unique_ptr<bigip_error, decltype(&bigip_error_free)> owned(raw, bigip_error_free);
            refused.push_back({kind, error(detail::error_record(owned.get()))});
        }
        return refused;
    }
    /** The observation of a key, or std::nullopt if the view does not have it. */
    std::optional<Observation> find(KeyView key) const noexcept {
        const auto *found = bigip_view_get(view_.get(), key.key_);
        if (!found) return std::nullopt;
        return Observation(found, view_.get());
    }
    /** The observation of a key. @throws std::out_of_range If the view does not have it. */
    Observation at(KeyView key) const {
        auto found = find(key);
        if (!found) throw std::out_of_range("The view has no object " + std::string(key.name()));
        return *found;
    }
    /**
     * Each field that two drivers of the device give with different values, in key order, the parts
     * after their object. Empty for a read of one driver.
     */
    std::vector<SourceDifference> differences() const { return differences_of(view_.get()); }

private:
    friend class Device;
    friend class Observation;
    friend struct detail::Handles;
    explicit View(bigip_view *view) : view_(view, bigip_view_free) {}
    explicit View(std::shared_ptr<const bigip_view> view) : view_(std::move(view)) {}
    static std::vector<SourceDifference> differences_of(const bigip_view *view) {
        // The C library gives one entry for each other driver, next to each other.
        std::vector<SourceDifference> differences;
        const auto count = bigip_view_difference_count(view);
        for (std::size_t i = 0; i < count; ++i) {
            const auto &entry = *bigip_view_difference_at(view, i);
            const KeyView key(entry.key);
            const std::string_view field = entry.field;
            const std::string_view source = entry.kept_source;
            if (differences.empty() || differences.back().key != key || differences.back().field != field ||
                differences.back().source != source) {
                std::optional<Field> kept;
                if (entry.kept) kept = Observation::field_of(*entry.kept);
                differences.push_back({key, field, std::move(kept), source, {}});
            }
            differences.back().others.push_back({entry.source, Observation::field_of(*entry.other)});
        }
        return differences;
    }
    std::shared_ptr<const bigip_view> view_;
};

namespace detail {
/** The C handles, for the typed objects of the model. */
struct Handles {
    static const bigip_view *of(const View &view) noexcept { return view.view_.get(); }
    static const bigip_key *of(KeyView key) noexcept { return key.key_; }
    static KeyView key(const bigip_key *key) noexcept { return KeyView(key); }
    static Key copy_key(const bigip_key *key) { return Key(bigip_key_copy(key)); }
    /** A view that something else owns. */
    static View view(std::shared_ptr<const bigip_view> view) { return View(std::move(view)); }
    /** The observation of an object or a part. */
    static Observation at(const View &view, const bigip_key *key) {
        const auto *found = bigip_view_get(view.view_.get(), key);
        if (!found) throw_argument("The view has no object " + std::string(bigip_key_name(key)));
        return Observation(found, view.view_.get());
    }
};
}

inline std::map<std::string_view, std::vector<SourceField>> Observation::differences() const {
    std::map<std::string_view, std::vector<SourceField>> differences;
    const KeyView own = key();
    for (auto &difference : View::differences_of(view_)) {
        if (difference.key != own) continue;
        auto &others = differences[difference.field];
        for (auto &other : difference.others) others.push_back(std::move(other));
    }
    return differences;
}

// ---------------------------------------------------------------------------------------------
// Preview, run and outcome

/** One change of a preview. The views are valid while the Preview lives. */
struct Change {
    KeyView key;                        /**< The object or the part. */
    std::vector<std::string_view> path; /**< Path of the field. */
    std::string_view classification; /**< Such as `managed_change`, `pending` or `no_change`. */
    Value before; /**< Value before the change, or a null. */
    std::string_view operation; /**< Edit: `set`, `clear`, `pending`, `secret` and others. */
    Value value; /**< Value of the edit, or a null. A secret has no value here. */
};

/** A preview: the changes, the units and the blockers. */
class Preview {
public:
    /** One ordered group: the objects that one driver changes in its own native transaction. */
    struct Group {
        std::string_view driver; /**< The driver, such as `tmsh`. */
        std::vector<KeyView> keys; /**< The objects. The views are valid while the Preview lives. */
    };

    /** Digest that a stored preview and an approval name. */
    std::string_view digest() const noexcept { return bigip_preview_digest(preview_.get()); }
    /** True when the baseline requirements are met and no blocker prevents the change. */
    bool ready() const noexcept { return bigip_preview_ready(preview_.get()); }
    /** The whole preview as JSON: changes, units, requirements and blockers. */
    std::string_view json() const noexcept { return bigip_preview_json(preview_.get()); }
    /** Describes the proposed changes. The preview owns the borrowed data in each change. */
    std::vector<Change> changes() const {
        std::vector<Change> changes;
        const auto count = bigip_preview_change_count(preview_.get());
        for (std::size_t i = 0; i < count; ++i) {
            const auto &change = *bigip_preview_change_at(preview_.get(), i);
            Change item{KeyView(change.key),   {},
                        change.classification, detail::value_of(change.before),
                        change.operation,      detail::value_of(change.value)};
            for (std::size_t p = 0; p < change.path_count; ++p) item.path.emplace_back(change.path[p]);
            changes.push_back(std::move(item));
        }
        return changes;
    }
    /** Each reason why the change cannot go. error::raise() throws one. */
    std::vector<error> blockers() const {
        std::vector<error> blockers;
        const auto count = bigip_preview_blocker_count(preview_.get());
        for (std::size_t i = 0; i < count; ++i) {
            blockers.emplace_back(detail::error_record(bigip_preview_blocker_at(preview_.get(), i)));
        }
        return blockers;
    }
    /**
     * Each step that has no inverse. code_text() is `bigip.preview.irreversible`, message() gives the
     * reason, and record() names the target. Transaction::accept_irreversible() accepts them.
     */
    std::vector<error> irreversible() const {
        std::vector<error> steps;
        const auto count = bigip_preview_irreversible_count(preview_.get());
        for (std::size_t i = 0; i < count; ++i) {
            steps.emplace_back(detail::error_record(bigip_preview_irreversible_at(preview_.get(), i)));
        }
        return steps;
    }
    /**
     * Each owner that traffic uses and that changes in place, before the switch. code_text() is
     * `bigip.activation.in-place`, message() gives the effect, and record() names the owner.
     * Transaction::activation() with `in-place` adds them.
     */
    std::vector<error> in_place() const {
        std::vector<error> owners;
        const auto count = bigip_preview_in_place_count(preview_.get());
        for (std::size_t i = 0; i < count; ++i) {
            owners.emplace_back(detail::error_record(bigip_preview_in_place_at(preview_.get(), i)));
        }
        return owners;
    }
    /**
     * What the plan cannot check and the program should. message() gives the advice, and record()
     * names the target. A warning blocks nothing.
     */
    std::vector<error> warnings() const {
        std::vector<error> warnings;
        const auto count = bigip_preview_warning_count(preview_.get());
        for (std::size_t i = 0; i < count; ++i) {
            warnings.emplace_back(detail::error_record(bigip_preview_warning_at(preview_.get(), i)));
        }
        return warnings;
    }
    /**
     * The ordered groups, in order, when no single driver of the device carries the whole change.
     * Empty when one driver carries it as one switch. Transaction::accept_ordered() accepts them.
     */
    std::vector<Group> groups() const {
        std::vector<Group> groups;
        const auto count = bigip_preview_group_count(preview_.get());
        for (std::size_t i = 0; i < count; ++i) {
            const auto *driver = bigip_preview_group_driver(preview_.get(), i);
            Group group{driver ? std::string_view(driver) : std::string_view(), {}};
            const auto keys = bigip_preview_group_key_count(preview_.get(), i);
            for (std::size_t k = 0; k < keys; ++k) {
                group.keys.push_back(KeyView(bigip_preview_group_key_at(preview_.get(), i, k)));
            }
            groups.push_back(std::move(group));
        }
        return groups;
    }

private:
    friend class Transaction;
    friend class Prepared;
    friend class EstateTransaction;
    explicit Preview(bigip_preview *preview) : preview_(preview, bigip_preview_free) {}
    /** A preview that a report owns. */
    explicit Preview(std::shared_ptr<const bigip_preview> preview) noexcept : preview_(std::move(preview)) {}
    std::shared_ptr<const bigip_preview> preview_;
};

/** The decision of a person to end a run in doubt. */
struct RunClosure {
    std::string actor; /**< Who decided. */
    std::string reason; /**< Why. */
    std::chrono::system_clock::time_point at; /**< When. */
    std::string digest; /**< Digest of the evidence that the person saw. */
};

/** The status of a run, from the journal. */
struct RunStatus {
    std::string id; /**< Run ID. */
    std::string state; /**< Such as `admitted`, `committed`, `satisfied` or `in-doubt`. */
    std::uint32_t attempts; /**< Number of attempts. */
    std::optional<error> cause; /**< Why the run did not commit or is in doubt, or what a revert did not find. */
    std::optional<RunClosure> closed; /**< The decision of a person to end the run. */
};

class Outcome;
// The header as3.hpp has these.
class FastApplication;
struct TenantReview;
struct TemporaryFile;
// The header report.hpp has these.
struct RunEvidence;
struct CommitAudit;

/**
 * An owning handle for an admitted run. Its destructor releases the handle.
 * The admitted run continues. Request a safe stop with stop().
 */
class Run {
public:
    /**
     * A view of the ID owned by this handle. Copy it to std::string before
     * moving or destroying the handle. Adaptor::run() reopens that ID.
     */
    std::string_view id() const noexcept { return bigip_run_id(run_.get()); }
    /**
     * Reads the state, attempt count and cause from the journal. The result
     * owns its data and remains usable after destruction of the Run handle.
     */
    RunStatus status(const Call &call = Call::none()) const {
        bigip_run_status *status = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_run_status_of(run_.get(), call.native(), &status, error);
        });
        return status_of(status);
    }
    /**
     * Continues the same run or obtains its recorded outcome. A cancellation
     * ends the current wait. To continue, use a fresh Call with this run.
     */
    Outcome outcome(const Call &call = Call::none()) const;
    /** The temporary files that an AS3 deployment made. It reads only the journal, and is empty while the
     *  run has no result. Include as3.hpp. */
    std::vector<TemporaryFile> temporary_files(const Call &call = Call::none()) const;
    /** Asks the core to stop the run at the next safe point. */
    RunStatus stop(const Call &call = Call::none()) const {
        bigip_run_status *status = nullptr;
        detail::control_call([&](bigip_error **error) { return bigip_run_stop(run_.get(), call.native(), &status, error); });
        return status_of(status);
    }
    /**
     * Reads what the device shows for a run in doubt that no later read can settle. It changes nothing
     * on the device. Include `bigip/report.hpp`.
     * @throws conflict_error `bigip.run.not-closable` for another run: call outcome().
     */
    RunEvidence review(const Call &call = Call::none()) const;
    /**
     * Ends a run in doubt with the digest of its review(). The run no longer holds the device and is
     * never sent again. Its state stays `in-doubt`, because its result is still not known.
     * @throws error `bigip.preview.changed` if the device shows something else than the review.
     * @throws conflict_error `bigip.lock.held` before RunEvidence::close_after.
     */
    RunStatus close(std::string_view digest, std::string_view actor, std::string_view reason,
                    const Call &call = Call::none()) const {
        const auto seen = detail::c_text(digest);
        const auto who = detail::c_text(actor);
        const auto why = detail::c_text(reason);
        bigip_run_status *status = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_run_close(run_.get(), seen.c_str(), who.c_str(), why.c_str(), call.native(), &status, error);
        });
        return status_of(status);
    }

private:
    friend class Adaptor;
    friend class Transaction;
    friend class Outcome;
    friend class Prepared;
    explicit Run(bigip_run *run) noexcept : run_(run) {}
    static RunStatus status_of(bigip_run_status *native) {
        const detail::Owned<bigip_run_status, bigip_run_status_free> owned(native);
        return copy_status(native);
    }
    static std::optional<RunClosure> closure_of(const char *json) {
        if (!json) return std::nullopt;
        bigip_run_closure *closure = nullptr;
        detail::control_call([&](bigip_error **error) { return bigip_run_closure_parse(json, &closure, error); });
        const detail::Owned<bigip_run_closure, bigip_run_closure_free> owned(closure);
        return RunClosure{closure->actor, closure->reason,
                          std::chrono::system_clock::time_point(std::chrono::seconds(closure->at)), closure->digest};
    }
    static RunStatus copy_status(const bigip_run_status *status) {
        const auto *cause = bigip_run_status_cause(status);
        return {bigip_run_status_id(status), bigip_run_status_state(status), bigip_run_status_attempts(status),
                cause ? std::optional<error>(detail::error_record(cause)) : std::nullopt,
                closure_of(bigip_run_status_closed(status))};
    }
    detail::Owned<bigip_run, bigip_run_free> run_;
};

/** The outcome of a run. */
class Outcome {
public:
    /** True when the run committed. False when the device already had the values. */
    bool committed() const noexcept { return bigip_outcome_committed(outcome_.get()); }
    /** Attempt that committed. */
    std::optional<std::string_view> attempt() const noexcept {
        const auto *attempt = bigip_outcome_attempt(outcome_.get());
        return attempt ? std::optional<std::string_view>(attempt) : std::nullopt;
    }
    /** The readback of the commit. Empty for a run without an audit. Include `bigip/report.hpp`. */
    std::optional<CommitAudit> audit() const;
    /** The run of the outcome. */
    Run run() const {
        bigip_run *run = nullptr;
        if (!bigip_outcome_run(outcome_.get(), &run) || !run) {
            throw internal_error(detail::argument_record("The outcome has no run"));
        }
        return Run(run);
    }
    /** Accepts the steps of the revert that have no inverse. */
    void accept_irreversible() const noexcept { bigip_outcome_accept_irreversible(outcome_.get()); }
    /** Refuses every step of the revert that has no inverse, also after an accept. */
    void forbid_irreversible() const noexcept { bigip_outcome_forbid_irreversible(outcome_.get()); }
    /** Accepts a revert that runs as ordered groups. */
    void accept_ordered() const noexcept { bigip_outcome_accept_ordered(outcome_.get()); }
    /** A new transaction that restores the values before the run, and its outcome. */
    Outcome revert(const Call &call = Call::none()) const {
        bigip_outcome *reverted = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_outcome_revert(outcome_.get(), call.native(), &reverted, error);
        });
        return Outcome(reverted);
    }

private:
    friend class Run;
    friend class Transaction;
    friend class Prepared;
    explicit Outcome(bigip_outcome *outcome) noexcept : outcome_(outcome) {}
    detail::Owned<bigip_outcome, bigip_outcome_free> outcome_;
};

inline Outcome Run::outcome(const Call &call) const {
    bigip_outcome *outcome = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_run_outcome(run_.get(), call.native(), &outcome, error);
    });
    return Outcome(outcome);
}

/**
 * A transaction that ran each step before its switch and holds its locks. It is move-only. The
 * handle renews the locks until commit(), stop() or the hold limit. Without a commit or a stop, the
 * destructor frees the handle: the locks expire, and the hold limit aborts the run.
 */
class Prepared {
public:
    /** The run. Its status is `prepared` until commit() or stop(). */
    Run run() const {
        bigip_run *run = nullptr;
        if (!bigip_prepared_run(prepared_.get(), &run) || !run) {
            throw internal_error(detail::argument_record("The prepared transaction has no run"));
        }
        return Run(run);
    }
    /** The qualified preview that the run prepared. */
    Preview preview() const {
        bigip_preview *preview = nullptr;
        if (!bigip_prepared_preview(prepared_.get(), &preview) || !preview) {
            throw internal_error(detail::argument_record("The prepared transaction has no preview"));
        }
        return Preview(preview);
    }
    /**
     * Sends the switch, then waits for the outcome. Commit or stop uses the handle up.
     * @throws conflict_error With `bigip.prepare.done` after a commit or a stop.
     */
    Outcome commit(const Call &call = Call::none()) {
        bigip_outcome *outcome = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_prepared_commit(prepared_.get(), call.native(), &outcome, error);
        });
        return Outcome(outcome);
    }
    /**
     * Aborts before the switch and gives up the locks. Commit or stop uses the handle up.
     * @throws conflict_error With `bigip.prepare.done` after a commit or a stop.
     */
    RunStatus stop(const Call &call = Call::none()) {
        bigip_run_status *status = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_prepared_stop(prepared_.get(), call.native(), &status, error);
        });
        return Run::status_of(status);
    }

private:
    friend class Transaction;
    explicit Prepared(bigip_prepared *prepared) noexcept : prepared_(prepared) {}
    detail::Owned<bigip_prepared, bigip_prepared_free> prepared_;
};

// ---------------------------------------------------------------------------------------------
// Claims

/**
 * An ownership claim of one object, in the journal of the adaptor. It shares the claims of its call,
 * so the views that it gives stay valid while a copy lives.
 */
class Claim {
public:
    std::string_view authority() const noexcept { return bigip_claim_authority(claim_); }
    /** The key of the object. */
    KeyView key() const noexcept { return KeyView(bigip_claim_key(claim_)); }
    /** The owner, such as an application. */
    std::string_view owner() const noexcept { return bigip_claim_owner(claim_); }
    /** The managed fields. Empty is the full object. */
    std::vector<std::string_view> managed() const {
        std::vector<std::string_view> managed;
        const auto count = bigip_claim_managed_count(claim_);
        for (std::size_t i = 0; i < count; ++i) managed.emplace_back(bigip_claim_managed_at(claim_, i));
        return managed;
    }
    /** The revision at the adoption, or std::nullopt when the source gave none. */
    std::optional<std::uint64_t> revision() const noexcept {
        std::uint64_t revision = 0;
        if (!bigip_claim_revision(claim_, &revision)) return std::nullopt;
        return revision;
    }
    /** The digest of the object at the adoption. */
    std::string_view digest() const noexcept { return bigip_claim_digest(claim_); }
    /** Who adopted. */
    std::string_view actor() const noexcept { return bigip_claim_actor(claim_); }
    /** The approval, such as a change ticket. */
    std::string_view approval() const noexcept { return bigip_claim_approval(claim_); }
    /** Seconds since 1970 of the adoption. */
    std::uint64_t at() const noexcept { return bigip_claim_at(claim_); }
    friend bool operator==(const Claim &a, const Claim &b) {
        return a.authority() == b.authority() && a.key() == b.key() && a.owner() == b.owner() &&
               a.managed() == b.managed() && a.revision() == b.revision() && a.digest() == b.digest() &&
               a.actor() == b.actor() && a.approval() == b.approval() && a.at() == b.at();
    }
    friend bool operator!=(const Claim &a, const Claim &b) { return !(a == b); }

private:
    friend class Device;
    Claim(std::shared_ptr<const bigip_claims> claims, const bigip_claim *claim) noexcept
        : claims_(std::move(claims)), claim_(claim) {}
    /** The claim of each entry, or std::nullopt for an object without a claim. Takes the claims. */
    static std::vector<std::optional<Claim>> entries(bigip_claims *native) {
        const std::shared_ptr<const bigip_claims> claims(native, bigip_claims_free);
        std::vector<std::optional<Claim>> entries;
        const auto count = bigip_claims_count(native);
        for (std::size_t i = 0; i < count; ++i) {
            const auto *claim = bigip_claims_at(native, i);
            if (claim) {
                entries.emplace_back(Claim(claims, claim));
            } else {
                entries.emplace_back(std::nullopt);
            }
        }
        return entries;
    }
    /** Each claim of a call that gives one for each key. Takes the claims. */
    static std::vector<Claim> each(bigip_claims *native) {
        std::vector<Claim> claims;
        for (auto &entry : entries(native)) {
            if (entry) claims.push_back(std::move(*entry));
        }
        return claims;
    }
    std::shared_ptr<const bigip_claims> claims_;
    const bigip_claim *claim_;
};

// ---------------------------------------------------------------------------------------------
// Transaction

/**
 * A transaction: a draft bound to a device and its journal. The edits do no I/O. The destructor
 * discards a draft without a submit; a submitted run continues. One transaction has one user at a
 * time: a second concurrent call throws conflict_error with `bigip.transaction.busy`.
 *
 * Load the baseline with @ref bigip::Transaction::load "load()", then call
 * @ref bigip::Transaction::preview "preview()" to inspect the proposed change. Both calls
 * return synchronously. The load reads the configured source. The preview admits no run.
 * A ready preview lets you proceed to @ref bigip::Transaction::qualify "qualify()", which can
 * read fresh evidence or refuse a stale proposal before any configuration change.
 *
 * @anchor cpp_transaction_preview_flow
 * <a href="../docs/design/execution-timelines.html#checked-execution-state">
 * <img src="../docs/design/diagrams/error-execution-state.svg" alt="A draft and baseline produce a preview before qualification and run admission">
 * </a>
 *
 * <a href="../python-api/glossary.html#term-Baseline">Baseline</a> ·
 * <a href="../python-api/glossary.html#term-Preview">Preview</a> ·
 * <a href="../docs/design/execution-timelines.html#preview-and-qualification">Preview and qualification</a>
 *
 * @anchor cpp_transaction_preview_example
 * Load the fixture baseline and check that the preview has one ready change. At this point
 * the ratio is still 2 and there is no run. The
 * <a href="../bindings/cpp/docs/check-a-change.html#run-the-checked-change">complete C++ example</a>
 * then commits ratio 5 and verifies the inverse.
 *
 * @snippet adaptor/checked_change.cpp preview-transaction
 */
class Transaction {
public:
    std::string_view request_id() const noexcept { return bigip_transaction_request_id(tx_.get()); }
    /** Changes objects for an owner. A claim of another owner is a blocker. No I/O. */
    void set_owner(std::string_view owner) {
        const auto text = detail::c_text(owner);
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_set_owner(tx_.get(), text.c_str(), error);
        });
    }

    /** Sets a field. A null is not a value: use clear() to give the field back its default. */
    void set(KeyView key, const Path &path, const Value &value) {
        detail::NativeValues values;
        const auto *names = values.texts(path);
        const auto data = values.add(value);
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_set(tx_.get(), key.key_, names, path.size(), &data, error);
        });
    }
    /** Gives a field back its default. */
    void clear(KeyView key, const Path &path) {
        detail::NativeValues values;
        const auto *names = values.texts(path);
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_clear(tx_.get(), key.key_, names, path.size(), error);
        });
    }
    /** A value that another resource gives later. Qualify refuses until a later edit gives it. */
    void pending(KeyView key, const Path &path, std::string_view source) {
        detail::NativeValues values;
        const auto *names = values.texts(path);
        const auto *text = values.text(source);
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_pending(tx_.get(), key.key_, names, path.size(), text, error);
        });
    }
    /** Creates an object with these fields. */
    void add(KeyView key, const std::vector<FieldValue> &fields) {
        detail::NativeValues values;
        const auto native = field_values(values, fields);
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_add(tx_.get(), key.key_, native.data(), native.size(), error);
        });
    }
    /**
     * The edit of an object of the model. Each call of the edit changes the draft. It needs the header of
     * the module, such as bigip/model/ltm.hpp.
     *
     * ```cpp
     * tx.edit(pool).description("checkout").min_active_members(1);
     * tx.edit<ltm::Pool>("/Common/web").members()["web1:80"].ratio(5);
     * ```
     */
    template <typename Kind>
    typename Kind::Edit edit(const Kind &object);
    /** The edit of an object with a name, such as `ltm::Pool::named("/Common/web")`. */
    template <typename Kind>
    typename Kind::Edit edit(const model::Ref<Kind> &name);
    /** The edit of an object of a kind with a name. The only object of its kind needs no name. */
    template <typename Kind>
    typename Kind::Edit edit(std::string_view name = {});
    /** Creates an object, and gives the edit that sets its fields. */
    template <typename Kind>
    typename Kind::Edit add(const model::Ref<Kind> &name);
    /** Creates an object of a kind with a name, and gives the edit that sets its fields. */
    template <typename Kind>
    typename Kind::Edit add(std::string_view name);
    /** Deletes an object. The name is not `delete`, which is a keyword of C++. */
    void remove(KeyView key) {
        detail::control_call([&](bigip_error **error) { return bigip_transaction_delete(tx_.get(), key.key_, error); });
    }
    /**
     * Sets how the change of an owner that traffic uses, a WAF policy or an access profile, goes into
     * effect: `copy` or `in-place`. With `in-place` the store and the apply run before the switch,
     * and Preview::in_place() lists the owner. An activation for another kind is the blocker
     * `bigip.activation.kind`.
     * @throws invalid_error For another mode.
     */
    void activation(KeyView key, std::string_view mode) {
        const auto text = detail::c_text(mode);
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_activation(tx_.get(), key.key_, text.c_str(), error);
        });
    }
    /**
     * Lets an edit of an original change the copy that a switch put in its place. Off by default: such
     * a change is then the blocker `bigip.copy.superseded`. load() gives the edits the names of the
     * copy, and the preview has the warning `bigip.copy.followed`. No I/O.
     */
    void follow_copies() {
        detail::control_call([&](bigip_error **error) { return bigip_transaction_follow_copies(tx_.get(), error); });
    }
    /**
     * Makes each managed field have its desired value. A managed field with no desired value is
     * cleared, and a field that is not managed does not change. Without `managed`, the fields given
     * are the managed fields.
     */
    void converge(KeyView key, const std::vector<FieldValue> &desired,
                  const std::optional<std::vector<std::string_view>> &managed = std::nullopt) {
        detail::NativeValues values;
        const auto native = field_values(values, desired);
        const char *const *names = managed ? values.texts(*managed) : nullptr;
        const auto count = managed ? managed->size() : 0;
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_converge(tx_.get(), key.key_, native.data(), native.size(), names, count, error);
        });
    }
    /**
     * Sets a field for a secret to a token. Only the driver gets the value, from the resolver of the
     * providers, just before the send, and only through a driver that verifies the device.
     */
    void secret(KeyView key, const Path &path, const SecretToken &token) {
        detail::NativeValues values;
        const auto *names = values.texts(path);
        const auto *secret = values.text(token.secret);
        const auto *source = token.source ? values.text(*token.source) : nullptr;
        const auto *version = token.version ? values.text(*token.version) : nullptr;
        const bigip_secret_token native{secret, source, version};
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_secret(tx_.get(), key.key_, names, path.size(), &native, error);
        });
    }
    /** The stored form of the preview, as JSON with no secret. Device::restore() takes it. */
    std::string stored() const {
        char *stored = nullptr;
        detail::control_call([&](bigip_error **error) { return bigip_transaction_stored(tx_.get(), &stored, error); });
        const std::unique_ptr<char, decltype(&bigip_text_free)> owned(stored, bigip_text_free);
        return owned ? std::string(owned.get()) : std::string();
    }
    /** Reads the baseline of each object that the edits name. */
    void load(const Call &call = Call::none()) {
        detail::control_call([&](bigip_error **error) { return bigip_transaction_load(tx_.get(), call.native(), error); });
    }
    /** Runs AS3 comparison and loads the baseline. AS3 can record state on the device. Requires write permission. */
    void compare(const Call &call = Call::none()) {
        detail::control_call([&](bigip_error **error) { return bigip_transaction_compare(tx_.get(), call.native(), error); });
    }
    /** What the last compare() found for each AS3 tenant. No I/O. Include as3.hpp. */
    std::vector<TenantReview> tenant_reviews() const;
    /**
     * Returns an owning @ref bigip::Preview of the current draft and baseline. No I/O.
     * An unread baseline can give `ready() == false` with an empty blocker list. Read the
     * requirements with @ref bigip::Preview::json "Preview::json()", load and preview again.
     * Review @ref bigip::Preview::blockers "Preview::blockers()" for reasons that prevent the change.
     * A call failure throws @ref bigip::error. Keep the preview alive while you use its borrowed text.
     */
    Preview preview() const {
        bigip_preview *preview = nullptr;
        detail::control_call([&](bigip_error **error) { return bigip_transaction_preview(tx_.get(), &preview, error); });
        return Preview(preview);
    }
    /** Every reason why the end result of the edits is not valid. Pure. error::raise() throws one. */
    std::vector<error> check() const {
        bigip_errors *errors = nullptr;
        detail::control_call([&](bigip_error **error) { return bigip_transaction_check(tx_.get(), &errors, error); });
        const detail::Owned<bigip_errors, bigip_errors_free> owned(errors);
        std::vector<error> problems;
        const auto count = bigip_errors_count(errors);
        for (std::size_t i = 0; i < count; ++i) problems.emplace_back(detail::error_record(bigip_errors_at(errors, i)));
        return problems;
    }
    /**
     * Accepts the steps that have no inverse, which Preview::irreversible() lists. Without this,
     * submit() and commit() throw invalid_error with `bigip.qualify.irreversible`.
     */
    void accept_irreversible() {
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_accept_irreversible(tx_.get(), error);
        });
    }
    /** Refuses every step that has no inverse, also after an accept, with `bigip.call.irreversible`. */
    void forbid_irreversible() {
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_forbid_irreversible(tx_.get(), error);
        });
    }
    /**
     * Accepts an ordered plan: when no single driver carries the change, it runs as the ordered
     * groups of Preview::groups(), each in its own native transaction, not as one switch. Without
     * this, submit(), commit() and prepare() throw invalid_error with `bigip.plan.ordered`.
     */
    void accept_ordered() {
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_accept_ordered(tx_.get(), error);
        });
    }
    /**
     * Checks the current evidence and can read the objects that the proposed change affects.
     * Returns an owning preview or throws @ref bigip::error. Does not apply changes or admit a run.
     */
    Preview qualify(const Call &call = Call::none()) {
        bigip_preview *preview = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_qualify(tx_.get(), call.native(), &preview, error);
        });
        return Preview(preview);
    }
    /**
     * Qualifies and admits the change with its request ID. Returns the owning
     * Run handle before waiting for its outcome. Call Run::outcome() to do that.
     */
    Run submit(const Call &call = Call::none()) {
        bigip_run *run = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_submit(tx_.get(), call.native(), &run, error);
        });
        return Run(run);
    }
    /**
     * Submits and waits for an outcome. A cancelled wait can carry the
     * admitted run ID in error::run_id(). Use a fresh Call with the same run
     * to continue it.
     */
    Outcome commit(const Call &call = Call::none()) {
        bigip_outcome *outcome = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_commit(tx_.get(), call.native(), &outcome, error);
        });
        return Outcome(outcome);
    }
    /**
     * Locks, runs each step before the switch, and stops before it. The handle renews the locks
     * until Prepared::commit(), Prepared::stop() or the hold limit.
     */
    Prepared prepare(const Call &call = Call::none()) {
        bigip_prepared *prepared = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_prepare(tx_.get(), call.native(), &prepared, error);
        });
        return Prepared(prepared);
    }
    /**
     * Sets when the run audits its commit: `on-recovery`, the default, or `always`, which also audits a
     * commit without a failure. No I/O.
     */
    void set_audit(std::string_view policy) {
        const auto text = detail::c_text(policy);
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_set_audit(tx_.get(), text.c_str(), error);
        });
    }
    /**
     * Finds the run that the request ID already has for the same change, such as one of an earlier
     * process. It reads only the journal, so call it before load(). A found run is then also the run of
     * this transaction.
     * @throws conflict_error `bigip.request.reused` if the run has another device, owner or edits.
     */
    std::optional<Run> find_run(const Call &call = Call::none()) {
        bigip_run *run = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_find_run(tx_.get(), call.native(), &run, error);
        });
        if (!run) return std::nullopt;
        return Run(run);
    }
    /** Sets how long a prepared transaction waits for the program before it aborts. */
    void set_hold_limit(std::chrono::seconds limit) {
        if (limit.count() < 0) detail::throw_argument("The hold limit is negative");
        detail::control_call([&](bigip_error **error) {
            return bigip_transaction_set_hold_limit(tx_.get(), static_cast<std::uint64_t>(limit.count()), error);
        });
    }
    /**
     * Returns an owning Run handle after admission. An empty optional means
     * there is no handle available. A returned handle can outlive this draft.
     */
    std::optional<Run> run() const {
        bigip_run *run = nullptr;
        if (!bigip_transaction_run(tx_.get(), &run) || !run) return std::nullopt;
        return Run(run);
    }

private:
    friend class Device;
    friend class EstateTransaction;
    explicit Transaction(bigip_transaction *tx) noexcept : tx_(tx) {}

    static std::vector<bigip_field_value> field_values(detail::NativeValues &values,
                                                       const std::vector<FieldValue> &fields) {
        std::vector<bigip_field_value> native;
        for (const auto &field : fields) {
            bigip_field_value item{values.text(field.name), {}, nullptr};
            if (const auto *pending = std::get_if<Pending>(&field.value)) {
                item.pending = values.text(pending->source);
            } else {
                item.value = values.add(std::get<Value>(field.value));
            }
            native.push_back(item);
        }
        return native;
    }

    detail::Owned<bigip_transaction, bigip_transaction_free> tx_;
};

// ---------------------------------------------------------------------------------------------
// Device, profiles, providers and adaptor

/** What a load reads. Give kinds, or keys, or both. */
struct LoadOptions {
    std::vector<std::string_view> kinds = {}; /**< Every object of each of these catalogue kinds. */
    std::vector<Key> keys = {}; /**< Objects by key. */
    std::vector<std::string_view> follow = {}; /**< Link paths to follow, such as `profiles.cert-key-chain.cert`. */
    bool whole = false; /**< The account sees every partition, so a missing object is absent. */
    bool partial = false; /**< Keep the load if the device refuses a kind. See View::refused(). */
    const Call *call = nullptr; /**< The call of the wait, or nullptr for none. */
};

namespace detail {
/** The options of a load for C. They borrow from the options of the caller. */
class NativeLoad {
public:
    explicit NativeLoad(const LoadOptions &options) {
        for (const auto &key : options.keys) keys_.push_back(Handles::of(key));
        native.kinds = values_.texts(options.kinds);
        native.kind_count = options.kinds.size();
        native.keys = keys_.data();
        native.key_count = keys_.size();
        native.follow = values_.texts(options.follow);
        native.follow_count = options.follow.size();
        native.whole = options.whole;
        native.partial = options.partial;
        native.call = options.call ? options.call->native() : nullptr;
    }
    NativeLoad(const NativeLoad &) = delete;
    NativeLoad &operator=(const NativeLoad &) = delete;
    bigip_load_options native{};

private:
    NativeValues values_;
    std::vector<const bigip_key *> keys_;
};
}

/** What a cache of a device holds now. */
struct CacheStatus {
    std::size_t entries; /**< Answers that it keeps. */
    std::size_t bytes; /**< Their approximate size. */
    std::uint64_t hits; /**< Answers that it gave. */
    std::uint64_t misses; /**< Questions that it asked the device. */
    std::size_t writes; /**< Writes that run or are in doubt. While there is one, the device answers. */
};

/** What an account can see. */
struct AccountAccess {
    std::string account; /**< Name of the account. */
    std::string shell; /**< Shell, such as `tmsh`. */
    std::map<std::string, std::string> roles; /**< The role in each partition, or in `all-partitions`. */
    bool sees_all_partitions; /**< The account sees every partition. */
};

// The reports of `bigip/report.hpp`.
struct BaselineReadiness;
struct ConfigSyncGroup;
struct DnsSettings;
struct FirstContact;
struct LicenseStatus;
struct NtpSettings;
struct ObjectStatus;
struct OnboardingChanges;
struct OnboardingPreview;
struct SoftwareInventory;
struct StagePreview;
struct Statistics;

/** Installed Declarative Onboarding (DO) extension and its schema range. */
struct OnboardingExtension {
    std::string version; /**< Installed extension version. */
    std::string schema_current; /**< Newest supported declaration schema. */
    std::string schema_minimum; /**< Oldest supported declaration schema. */
};

/** States of one named Declarative Onboarding task. */
enum class OnboardingTaskState : std::uint32_t {
    unknown = BIGIP_ONBOARDING_TASK_UNKNOWN,
    running = BIGIP_ONBOARDING_TASK_RUNNING,
    succeeded = BIGIP_ONBOARDING_TASK_SUCCEEDED,
    failed = BIGIP_ONBOARDING_TASK_FAILED,
};

/** An owned observation of one Declarative Onboarding task. */
struct OnboardingTask {
    std::string id; /**< Verified UUID of the task. */
    OnboardingTaskState state; /**< Current reported state. */
    std::optional<std::uint16_t> result_code; /**< Result code from the task body, if reported. */
    bool rolled_back; /**< DO reported a rollback. A restore can be incomplete. */
    std::optional<std::string> message_id; /**< Native message identifier, if reported. */
};

/** Matches persistence records associated with one client address. */
struct PersistenceClient { Address address; };

/** Matches persistence records associated with one node address. */
struct PersistenceNode { Address address; };

/** Matches persistence records associated with an exact pool member. */
struct PersistencePoolMember {
    std::string pool; /**< Fully qualified pool path. */
    Address address;
    std::uint16_t port; /**< Nonzero member port. */
};

using PersistenceQuery = std::variant<PersistenceClient, PersistenceNode, PersistencePoolMember>;

/** A complete scoped persistence count attributed to one physical member. */
struct PersistenceCount {
    DeviceIdentity device;
    PersistenceQuery query;
    std::chrono::time_point<std::chrono::system_clock, std::chrono::nanoseconds> read_started_at;
    std::uint64_t records;
};

/** What an adoption records. */
struct Adoption {
    std::string_view owner = {}; /**< The owner, such as an application. */
    std::vector<std::string_view> managed = {}; /**< The managed fields. Empty is the full object. */
    std::string_view actor = {}; /**< Who adopts. */
    std::string_view approval = {}; /**< The approval, such as a change ticket. */
    const View *expected = nullptr; /**< The view of the review, or nullptr. Each object must be as it read it. */
    const Call *call = nullptr; /**< The call of the wait, or nullptr for none. */
};

/** The reviewed member and the encrypted UCS to stream from it. */
struct EncryptedUcsRequest {
    DeviceIdentity device;
    std::string name;
    std::string sha256;
    std::uint64_t size;
};

/** The verified member, streamed byte count and SHA-256 digest. */
struct EncryptedUcsReceipt {
    DeviceIdentity device;
    std::uint64_t size;
    std::string sha256;
};

/**
 * Owns the native handle for one authority. @ref bigip::Adaptor::device "Adaptor::device()"
 * selects it without I/O. Move the Device to transfer ownership. It stays usable after its
 * adaptor is destroyed.
 *
 * @anchor cpp_device_observation_flow
 * <a href="../docs/design/object-model.html#observation-flow-diagram">
 * <img src="../docs/guides/observation-flow.svg" alt="A device load returns evidence in a view">
 * </a>
 *
 * <a href="../python-api/glossary.html#term-Observation">Observation</a> ·
 * <a href="../python-api/glossary.html#term-View">View</a>
 *
 * @anchor cpp_device_archive_example
 * The <a href="../bindings/cpp/docs/read-a-snapshot.html#run-the-archive-example">complete C++ example</a>
 * opens a saved SCF. The adaptor can leave scope before the device loads the listener.
 * Inspect the default pool and monitor in the resulting view. The fixture shows
 * `/Tenant/App/backend`.
 *
 * @snippet adaptor/archive.cpp cpp-archive-load
 */
class Device {
public:
    /** Reads one original, verified RRD image through a qualified synchronous provider. */
    RrdArchive rrd_archive(const RrdArchiveOrigin &expected, const RrdArchiveRequest &request,
                           RrdArchiveProvider &provider, const Call &call = Call::none()) const;

    /**
     * Streams an acknowledged encrypted UCS into a private staged stream.
     * Publish it only after this call returns a receipt. The stream can hold
     * unverified or partial bytes if an exception is thrown.
     */
    EncryptedUcsReceipt download_encrypted_ucs(const EncryptedUcsRequest &request,
                                                std::uint64_t max_bytes, std::ostream &staged,
                                                const Call &call = Call::none()) const {
        const auto span = [](std::string_view text) -> bigip_bytes {
            return {reinterpret_cast<const std::uint8_t *>(text.data()), text.size()};
        };
        const auto name = detail::c_text(request.name);
        const auto sha256 = detail::c_text(request.sha256);
        const bigip_encrypted_ucs_request native{
            {span(request.device.member), span(request.device.version), span(request.device.build)},
            name.c_str(), sha256.c_str(), request.size,
        };
        const bigip_ucs_writer writer{
            &staged,
            [](void *context, bigip_bytes part) noexcept {
                try {
                    // The native download gives at most one REST part at once.
                    auto &stream = *static_cast<std::ostream *>(context);
                    stream.write(reinterpret_cast<const char *>(part.data), static_cast<std::streamsize>(part.length));
                    return static_cast<bool>(stream);
                } catch (...) {
                    detail::callback_exception() = std::current_exception();
                    return false;
                }
            },
            [](void *context) noexcept {
                try {
                    auto &stream = *static_cast<std::ostream *>(context);
                    return static_cast<bool>(stream.flush());
                } catch (...) {
                    detail::callback_exception() = std::current_exception();
                    return false;
                }
            },
        };
        bigip_ucs_receipt *handle = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_download_encrypted_ucs(device_.get(), &native, max_bytes, &writer,
                                                       call.native(), &handle, error);
        });
        const detail::Owned<bigip_ucs_receipt, bigip_ucs_receipt_free> owned(handle);
        bigip_ucs_receipt_info receipt{};
        if (!bigip_ucs_receipt_get_info(owned.get(), &receipt))
            throw internal_error(detail::argument_record("The C library did not supply a UCS receipt"));
        return {{detail::read_text(receipt.device.member), detail::read_text(receipt.device.version),
                 detail::read_text(receipt.device.build)}, receipt.size, detail::read_text(receipt.sha256)};
    }

    std::string_view authority() const noexcept { return bigip_device_authority(device_.get()); }
    /** The key of an object of a catalogue kind, such as `ltm/pool`. No I/O. */
    Key key(std::string_view kind, std::string_view path) const {
        const auto kind_text = detail::c_text(kind);
        const auto path_text = detail::c_text(path);
        bigip_key *key = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_key(device_.get(), kind_text.c_str(), path_text.c_str(), &key, error);
        });
        return Key(key);
    }
    /**
     * @anchor device_load_cpp
     * Reads objects synchronously. @ref bigip::error reports a load failure.
     *
     * The returned @ref bigip::View shares ownership of its native evidence with its copies and
     * the typed objects they return. Lookups use that evidence without I/O.
     * Raw @ref bigip::Observation values from the view borrow from it. Keep an owning
     * View or typed object alive while using them.
     */
    View load(const LoadOptions &options) const {
        return load_kept(options, std::chrono::milliseconds::zero());
    }

    /**
     * Accepts observations from the configured cache if they are younger
     * than both age limits. Use load() when the decision needs a fresh read.
     */
    View load_kept(const LoadOptions &options, std::chrono::milliseconds max_age) const {
        const auto age = detail::age_ms(max_age);
        const detail::NativeLoad load(options);
        bigip_view *view = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_load_kept(device_.get(), &load.native, age, &view, error);
        });
        return View(view);
    }
    /**
     * Loads every object of some kinds of the model. A path to follow has the catalogue names of the
     * fields, and the view then also has the objects at its end.
     *
     * ```cpp
     * const auto view = device.load<ltm::Virtual>({"default-pool", "profiles.cert-key-chain.cert"});
     * ```
     */
    template <typename Kind, typename... More>
    View load(std::vector<std::string_view> follow = {}, LoadOptions options = {}) const {
        options.kinds.insert(options.kinds.end(), {Kind::kind, More::kind...});
        options.follow.insert(options.follow.end(), follow.begin(), follow.end());
        return load(options);
    }
    /** Loads one object into a view. */
    View load(KeyView key, const Call &call = Call::none()) const {
        LoadOptions options;
        options.keys = {key};
        options.call = &call;
        return load(options);
    }
    /** Reads the key of each object of a kind, such as `ltm/pool`, without its settings. The device answers. */
    std::vector<Key> names(std::string_view kind, const Call &call = Call::none()) const {
        return names_kept(kind, std::chrono::milliseconds::zero(), call);
    }
    /** As names(), and accepts an answer of the cache by the rule of load_kept(). */
    std::vector<Key> names_kept(std::string_view kind, std::chrono::milliseconds max_age,
                                const Call &call = Call::none()) const {
        const auto text = detail::c_text(kind);
        const auto age = detail::age_ms(max_age);
        bigip_keys *found = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_names_kept(device_.get(), text.c_str(), age, call.native(), &found, error);
        });
        const detail::Owned<bigip_keys, bigip_keys_free> owned(found);
        std::vector<Key> keys;
        for (std::size_t i = 0; i < bigip_keys_count(found); ++i) keys.emplace_back(KeyView(bigip_keys_at(found, i)));
        return keys;
    }
    /** The name of each object of a kind of the model, such as `device.names<ltm::Pool>()`. */
    template <typename Kind>
    std::vector<model::Ref<Kind>> names(const Call &call = Call::none()) const {
        return names_kept<Kind>(std::chrono::milliseconds::zero(), call);
    }
    /** As names(), and accepts an answer of the cache by the rule of load_kept(). */
    template <typename Kind>
    std::vector<model::Ref<Kind>> names_kept(std::chrono::milliseconds max_age, const Call &call = Call::none()) const {
        std::vector<model::Ref<Kind>> refs;
        for (const auto &key : names_kept(Kind::kind, max_age, call)) refs.emplace_back(key.name());
        return refs;
    }
    /** What each cache in the driver of this device holds, with an inner cache before the outer one. */
    std::vector<CacheStatus> caches() const {
        bigip_caches *found = nullptr;
        detail::control_call([&](bigip_error **error) { return bigip_device_caches(device_.get(), &found, error); });
        const detail::Owned<bigip_caches, bigip_caches_free> owned(found);
        std::vector<CacheStatus> caches;
        for (std::size_t i = 0; i < bigip_caches_count(found); ++i) {
            const auto &cache = *bigip_caches_at(found, i);
            caches.push_back({cache.entries, cache.bytes, cache.hits, cache.misses, cache.writes});
        }
        return caches;
    }
    /** Empties each cache of this device, for example after a change in the Configuration utility. */
    void clear_caches() const {
        detail::control_call([&](bigip_error **error) { return bigip_device_clear_caches(device_.get(), error); });
    }
    /**
     * Reads the version and the build. It is one small read, so it also shows if the device answers.
     * @throws unsupported_error For an archive.
     */
    DeviceIdentity identity(const Call &call = Call::none()) const {
        const bigip_software *software = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_software_read(device_.get(), call.native(), &software, error);
        });
        const detail::Owned<const bigip_software, bigip_software_free> owned(software);
        return {std::string(authority()), software->version, software->build};
    }
    /** What the account of the first connection can see, or std::nullopt for a device without an account, such as an archive. */
    std::optional<AccountAccess> access(const Call &call = Call::none()) const {
        const bigip_access *access = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_access_read(device_.get(), call.native(), &access, error);
        });
        const detail::Owned<const bigip_access, bigip_access_free> owned(access);
        if (!access->account) return std::nullopt;
        AccountAccess found{access->account, access->shell, {}, access->sees_all_partitions};
        for (std::size_t i = 0; i < access->role_count; ++i) {
            found.roles.emplace(access->roles[i].partition, access->roles[i].role);
        }
        return found;
    }
    /**
     * Tries the first password of a new device on the account of its REST driver. It changes nothing.
     * Include `bigip/report.hpp`.
     */
    FirstContact first_contact(const SecretToken &current, const Call &call = Call::none()) const;

    /** Reads if the device can take changes. Include `bigip/report.hpp`. */
    BaselineReadiness baseline_readiness(const Call &call = Call::none()) const;

    /** Reads the licence. Include `bigip/report.hpp`. */
    LicenseStatus license_status(const Call &call = Call::none()) const;

    /** Reads the management DNS lists with tmsh. Include `bigip/report.hpp`. */
    DnsSettings dns_settings(const Call &call = Call::none()) const;

    /** Reads the management NTP list with tmsh. Include `bigip/report.hpp`. */
    NtpSettings ntp_settings(const Call &call = Call::none()) const;

    /** Reads the software images and the boot volumes with tmsh. Include `bigip/report.hpp`. */
    SoftwareInventory software_inventory(const Call &call = Call::none()) const;

    /** Drafts a change of the DNS lists that the settings give. No I/O. Include `bigip/report.hpp`. */
    Transaction network_baseline(const DnsSettings &settings,
                                 std::optional<std::string_view> request_id = std::nullopt) const;

    /** Drafts a change of the NTP list. No I/O. Include `bigip/report.hpp`. */
    Transaction network_baseline(const NtpSettings &settings,
                                 std::optional<std::string_view> request_id = std::nullopt) const;

    /** Drafts the installation of an ISO file, which is on the device, on a volume that is not active. No I/O. */
    Transaction software_install(std::string_view image, std::string_view sha256, std::string_view volume,
                                 std::optional<std::string_view> request_id = std::nullopt) const {
        const auto file = detail::c_text(image);
        const auto digest = detail::c_text(sha256);
        const auto target = detail::c_text(volume);
        return draft(request_id, [&](const char *id, bigip_transaction **tx, bigip_error **error) {
            return bigip_device_software_install(device_.get(), file.c_str(), digest.c_str(), target.c_str(), id, tx,
                                                 error);
        });
    }

    /** Drafts a new password for an account whose password expired. Each token has a version. No I/O. */
    Transaction first_contact_password(const SecretToken &current, const SecretToken &replacement,
                                       std::optional<std::string_view> request_id = std::nullopt) const {
        const detail::NativeSecretToken before(current);
        const detail::NativeSecretToken after(replacement);
        return draft(request_id, [&](const char *id, bigip_transaction **tx, bigip_error **error) {
            return bigip_device_first_contact_password(device_.get(), before.get(), after.get(), id, tx, error);
        });
    }

    /** Drafts the level of a module: `none`, `minimum`, `nominal` or `dedicated`. No I/O. */
    Transaction provisioning(std::string_view module, std::string_view level,
                             std::optional<std::string_view> request_id = std::nullopt) const {
        const auto name = detail::c_text(module);
        const auto wanted = detail::c_text(level);
        return draft(request_id, [&](const char *id, bigip_transaction **tx, bigip_error **error) {
            return bigip_device_provisioning(device_.get(), name.c_str(), wanted.c_str(), id, tx, error);
        });
    }

    /**
     * Drafts the installation of an extension package, which is on the device. With `sha256`, the
     * installation starts only if the file has this digest. No I/O.
     */
    Transaction extension_install(std::string_view package, std::optional<std::string_view> sha256 = std::nullopt,
                                  std::optional<std::string_view> request_id = std::nullopt) const {
        const auto name = detail::c_text(package);
        const auto digest = detail::c_text(sha256.value_or(""));
        return draft(request_id, [&](const char *id, bigip_transaction **tx, bigip_error **error) {
            return sha256 ? bigip_device_extension_with_digest(device_.get(), name.c_str(), nullptr, digest.c_str(), id,
                                                               tx, error)
                          : bigip_device_extension_package(device_.get(), "install", name.c_str(), id, tx, error);
        });
    }

    /** Drafts the change of an extension package to another version. `sha256` is as in extension_install(). No I/O. */
    Transaction extension_upgrade(std::string_view previous, std::string_view replacement,
                                  std::optional<std::string_view> sha256 = std::nullopt,
                                  std::optional<std::string_view> request_id = std::nullopt) const {
        const auto before = detail::c_text(previous);
        const auto after = detail::c_text(replacement);
        const auto digest = detail::c_text(sha256.value_or(""));
        return draft(request_id, [&](const char *id, bigip_transaction **tx, bigip_error **error) {
            return sha256 ? bigip_device_extension_with_digest(device_.get(), after.c_str(), before.c_str(),
                                                               digest.c_str(), id, tx, error)
                          : bigip_device_extension_upgrade(device_.get(), before.c_str(), after.c_str(), id, tx, error);
        });
    }

    /** Drafts the removal of an extension package. No I/O. */
    Transaction extension_uninstall(std::string_view package,
                                    std::optional<std::string_view> request_id = std::nullopt) const {
        const auto name = detail::c_text(package);
        return draft(request_id, [&](const char *id, bigip_transaction **tx, bigip_error **error) {
            return bigip_device_extension_package(device_.get(), "uninstall", name.c_str(), id, tx, error);
        });
    }

    /** Reads one ConfigSync group by its full path. Include `bigip/report.hpp`. */
    ConfigSyncGroup config_sync_group(std::string_view group, const Call &call = Call::none()) const;

    /** Reads the same group as JSON. */
    std::string config_sync_group_json(std::string_view group, const Call &call = Call::none()) const {
        const auto name = detail::c_text(group);
        return read_json([&](char **out, bigip_error **error) {
            return bigip_device_config_sync_group(device_.get(), name.c_str(), call.native(), out, error);
        });
    }

    /** Reads statistics joined to a loaded view of this device. Include `bigip/report.hpp`. */
    Statistics statistics(const View &view, std::string_view kind, const Call &call = Call::none()) const;

    /** Reads the same statistics as JSON. */
    std::string statistics_json(const View &view, std::string_view kind, const Call &call = Call::none()) const {
        const auto kind_text = detail::c_text(kind);
        return read_json([&](char **out, bigip_error **error) {
            return bigip_device_statistics(device_.get(), view.view_.get(), kind_text.c_str(),
                                           call.native(), out, error);
        });
    }

    /** Counts scoped records through a protected tmsh driver. Returns no persistence keys or rows. */
    PersistenceCount persistence_count(const PersistenceQuery &query, const Call &call = Call::none()) const {
        bigip_persistence_query request{};
        std::string pool;
        std::visit([&](const auto &scope) {
            using Scope = std::decay_t<decltype(scope)>;
            if constexpr (std::is_same_v<Scope, PersistencePoolMember>) {
                pool = detail::c_text(scope.pool);
                request.pool = pool.c_str();
                request.port = scope.port;
                request.by = BIGIP_PERSISTENCE_POOL_MEMBER;
            } else {
                request.by = std::is_same_v<Scope, PersistenceClient>
                    ? BIGIP_PERSISTENCE_CLIENT : BIGIP_PERSISTENCE_NODE;
            }
            request.has_route_domain = scope.address.route_domain.has_value();
            request.route_domain = scope.address.route_domain.value_or(0);
            std::visit([&](const auto &ip) {
                request.family = ip.size() == 4 ? 4 : 6;
                std::copy(ip.begin(), ip.end(), request.ip_bytes);
            }, scope.address.ip);
        }, query);

        bigip_persistence_count *result = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_read_persistence_count(device_.get(), &request, call.native(), &result, error);
        });
        const detail::Owned<bigip_persistence_count, bigip_persistence_count_free> owned(result);
        bigip_persistence_info info{};
        if (!bigip_persistence_count_info(owned.get(), &info))
            throw std::logic_error("Missing BIG-IP persistence count");

        using namespace std::chrono;
        const auto fraction = nanoseconds{info.read_started_nanoseconds};
        const auto maximum = duration_cast<seconds>(nanoseconds::max() - fraction).count();
        if (info.read_started_seconds > static_cast<std::uint64_t>(maximum))
            throw std::overflow_error("The BIG-IP persistence read time is not representable");
        const auto time = time_point<system_clock, nanoseconds>{
            seconds{static_cast<seconds::rep>(info.read_started_seconds)} + fraction
        };
        return {{detail::read_text(info.device.member), detail::read_text(info.device.version),
                 detail::read_text(info.device.build)}, query, time, info.records};
    }

    /**
     * Reads the installed Declarative Onboarding extension and supported schema range.
     * @throws not_found_error If the device has no DO extension.
     */
    OnboardingExtension onboarding_extension(const Call &call = Call::none()) const {
        bigip_onboarding_extension *extension = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_onboarding_extension_read(device_.get(), call.native(), &extension, error);
        });
        const detail::Owned<bigip_onboarding_extension, bigip_onboarding_extension_free> owned(extension);
        return {bigip_onboarding_extension_version(extension), bigip_onboarding_extension_schema_current(extension),
                bigip_onboarding_extension_schema_minimum(extension)};
    }

    /** Reads the installed extension and schema range as JSON. */
    std::string onboarding_extension_json(const Call &call = Call::none()) const {
        return read_json([&](char **out, bigip_error **error) {
            return bigip_device_onboarding_extension(device_.get(), call.native(), out, error);
        });
    }

    /** Reads what a deployment of a DO document would change. It changes nothing. Include `bigip/report.hpp`. */
    OnboardingPreview onboarding_preview(std::string_view document, const Call &call = Call::none()) const;

    /** Reads the same preview as JSON. */
    std::string onboarding_preview_json(std::string_view document, const Call &call = Call::none()) const {
        const auto text = detail::c_text(document);
        return read_json([&](char **out, bigip_error **error) {
            return bigip_device_onboarding_preview(device_.get(), text.c_str(), call.native(), out, error);
        });
    }

    /** Reads the values of now and after for each native field that a DO document sets. Include `bigip/report.hpp`. */
    OnboardingChanges onboarding_changes(std::string_view document, const Call &call = Call::none()) const;

    /** Reads the same comparison as JSON. */
    std::string onboarding_changes_json(std::string_view document, const Call &call = Call::none()) const {
        const auto text = detail::c_text(document);
        return read_json([&](char **out, bigip_error **error) {
            return bigip_device_onboarding_changes(device_.get(), text.c_str(), call.native(), out, error);
        });
    }

    /**
     * The copy that traffic uses in the place of a WAF policy or an access profile, after a change
     * through a copy. It is empty if traffic uses the object itself, or neither.
     * @throws invalid_error With the code `bigip.copy.superseded`, if the records of the SDK do not
     * name the one copy that traffic uses.
     */
    std::optional<PresentCopy> present_copy(KeyView original, const Call &call = Call::none()) const {
        bigip_key *copy = nullptr;
        char *version = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_present_copy(device_.get(), original.key_, call.native(), &copy, &version, error);
        });
        if (!copy) return std::nullopt;
        const detail::Owned<char, bigip_text_free> text(version);
        return PresentCopy{Key(copy), version};
    }

    /**
     * Reads a DO task observation by UUID. Does not start or continue a task.
     * The result owns its fields and remains usable after the device is closed.
     */
    OnboardingTask onboarding_task(std::string_view id, const Call &call = Call::none()) const {
        const auto text = detail::c_text(id);
        bigip_onboarding_task *task = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_onboarding_task_read(device_.get(), text.c_str(), call.native(), &task, error);
        });
        const detail::Owned<bigip_onboarding_task, bigip_onboarding_task_free> owned(task);
        std::optional<std::uint16_t> result_code;
        std::uint16_t code = 0;
        if (bigip_onboarding_task_result_code(task, &code)) result_code = code;
        const char *message = bigip_onboarding_task_message_id(task);
        return {bigip_onboarding_task_id(task),
                static_cast<OnboardingTaskState>(bigip_onboarding_task_get_state(task)),
                result_code, bigip_onboarding_task_rolled_back(task),
                message ? std::optional<std::string>(message) : std::nullopt};
    }

    /** Reads a DO task by UUID and returns its status as JSON. */
    std::string onboarding_task_json(std::string_view id, const Call &call = Call::none()) const {
        const auto text = detail::c_text(id);
        return read_json([&](char **out, bigip_error **error) {
            return bigip_device_onboarding_task(device_.get(), text.c_str(), call.native(), out, error);
        });
    }

    /** Drafts reviewed DO JSON with a versioned document token. No I/O. */
    Transaction onboarding(std::string_view reviewed, const SecretToken &document,
                           std::optional<std::string_view> request_id = std::nullopt) const {
        const auto text = detail::c_text(reviewed);
        const auto id = detail::c_text(request_id.value_or(""));
        const detail::NativeSecretToken token(document);
        bigip_transaction *tx = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_onboarding(device_.get(), text.c_str(), token.get(),
                                            request_id ? id.c_str() : nullptr, &tx, error);
        });
        return Transaction(tx);
    }

    /** Drafts a native workload for this device from a document and a JSON role map. No I/O. */
    Transaction workload(std::string_view document, std::string_view placement,
                         std::optional<std::string_view> request_id = std::nullopt) const {
        const auto text = detail::c_text(document);
        const auto roles = detail::c_text(placement);
        const auto id = detail::c_text(request_id.value_or(""));
        bigip_transaction *tx = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_workload(device_.get(), text.c_str(), roles.c_str(),
                                         request_id ? id.c_str() : nullptr, &tx, error);
        });
        return Transaction(tx);
    }

    /** Reads the state that the device reports for each object of a native workload. Include `bigip/report.hpp`. */
    std::vector<ObjectStatus> workload_status(std::string_view document, std::string_view placement,
                                              const Call &call = Call::none()) const;

    /** Reads the same states as JSON. */
    std::string workload_status_json(std::string_view document, std::string_view placement,
                                const Call &call = Call::none()) const {
        const auto text = detail::c_text(document);
        const auto roles = detail::c_text(placement);
        return read_json([&](char **out, bigip_error **error) {
            return bigip_device_workload_status(device_.get(), text.c_str(), roles.c_str(),
                                                 call.native(), out, error);
        });
    }

    /**
     * A transaction on the device. No I/O. With an owner, it changes objects for that owner; without
     * one, it changes only objects that have no claim.
     */
    Transaction transaction(std::optional<std::string_view> request_id = std::nullopt,
                            std::optional<std::string_view> owner = std::nullopt) const {
        const auto id = detail::c_text(request_id.value_or(""));
        bigip_transaction *tx = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_transaction(device_.get(), request_id ? id.c_str() : nullptr, &tx, error);
        });
        Transaction transaction(tx);
        if (owner) transaction.set_owner(*owner);
        return transaction;
    }
    /** Drafts a Declarative API workload from JSON. No I/O. */
    Transaction declared_workload(std::string_view document, std::string_view owner,
                                  std::optional<std::string_view> request_id = std::nullopt) const {
        const auto text = detail::c_text(document);
        const auto name = detail::c_text(owner);
        const auto id = detail::c_text(request_id.value_or(""));
        bigip_transaction *tx = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_declared_workload(device_.get(), text.c_str(), name.c_str(),
                                                  request_id ? id.c_str() : nullptr, &tx, error);
        });
        return Transaction(tx);
    }
    /** Drafts deployment for one AS3 tenant from JSON. The declaration owns the entire tenant partition. No I/O. */
    Transaction as3_workload(std::string_view document, std::string_view tenant, std::string_view owner,
                             std::optional<std::string_view> request_id = std::nullopt) const {
        const auto text = detail::c_text(document);
        const auto scope = detail::c_text(tenant);
        const auto name = detail::c_text(owner);
        const auto id = detail::c_text(request_id.value_or(""));
        bigip_transaction *tx = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_as3_workload(device_.get(), text.c_str(), scope.c_str(), name.c_str(),
                                            request_id ? id.c_str() : nullptr, &tx, error);
        });
        return Transaction(tx);
    }
    /** Plans the removal of an AS3 tenant with each object in its partition. No I/O. */
    Transaction as3_retirement(std::string_view tenant, std::string_view owner,
                               std::optional<std::string_view> request_id = std::nullopt) const;
    /** Renders a template of FAST on the device. FAST makes no application, and gets a marker in place of
     *  each secret. The request is JSON with `name` and `parameters`. */
    FastApplication fast_render(std::string_view request, const Call &call = Call::none()) const;
    /** Plans the deployment of an application that FAST rendered. AS3 deploys it with the other
     *  applications of the tenant. No I/O. */
    Transaction fast_workload(const FastApplication &application, std::string_view owner,
                              std::optional<std::string_view> request_id = std::nullopt) const;
    /** Plans the removal of one application of FAST. The others of the tenant stay. No I/O. */
    Transaction fast_retirement(std::string_view tenant, std::string_view application, std::string_view owner,
                                std::optional<std::string_view> request_id = std::nullopt) const;
    /** Drafts the retirement of a Declarative API application. No I/O. */
    Transaction declared_retirement(std::string_view path, std::string_view owner,
                                    std::optional<std::string_view> request_id = std::nullopt) const {
        return named_workload(bigip_device_declared_retirement, path, owner, request_id);
    }

    /** Drafts creation of a classic iApp from a reviewed template. No I/O. */
    Transaction iapp_creation(std::string_view name, std::string_view template_name, std::uint64_t generation,
                              const SecretToken &parameters, std::string_view owner,
                              std::optional<std::string_view> request_id = std::nullopt) const {
        return from_template(bigip_device_iapp_creation, name, template_name, generation,
                             parameters, owner, request_id);
    }

    /** Drafts reconfiguration of a classic iApp from a reviewed template. No I/O. */
    Transaction iapp_reconfiguration(std::string_view name, std::string_view template_name,
                                     std::uint64_t generation, const SecretToken &parameters,
                                     std::string_view owner,
                                     std::optional<std::string_view> request_id = std::nullopt) const {
        return from_template(bigip_device_iapp_reconfiguration, name, template_name, generation,
                             parameters, owner, request_id);
    }

    /** Drafts irreversible retirement of a classic iApp service. No I/O. */
    Transaction iapp_retirement(std::string_view name, std::string_view owner,
                                std::optional<std::string_view> request_id = std::nullopt) const {
        return named_workload(bigip_device_iapp_retirement, name, owner, request_id);
    }

    /** Drafts creation of an unbound iApps LX block from a reviewed template. No I/O. */
    Transaction iapps_lx_creation(std::string_view name, std::string_view template_id, std::uint64_t generation,
                                  const SecretToken &inputs, std::string_view owner,
                                  std::optional<std::string_view> request_id = std::nullopt) const {
        return from_template(bigip_device_iapps_lx_creation, name, template_id, generation, inputs, owner, request_id);
    }

    /** Drafts an input replacement on an iApps LX block. No I/O. */
    Transaction iapps_lx_input_update(std::string_view block_id, const SecretToken &inputs, std::string_view owner,
                                      std::optional<std::string_view> request_id = std::nullopt) const {
        const auto block = detail::c_text(block_id);
        const auto name = detail::c_text(owner);
        const auto id = detail::c_text(request_id.value_or(""));
        const detail::NativeSecretToken token(inputs);
        bigip_transaction *tx = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_iapps_lx_input_update(device_.get(), block.c_str(), token.get(), name.c_str(),
                                                       request_id ? id.c_str() : nullptr, &tx, error);
        });
        return Transaction(tx);
    }

    /** Drafts activation, deactivation or deletion of an iApps LX block. No I/O. */
    Transaction iapps_lx_lifecycle(std::string_view block_id, std::string_view action, std::string_view owner,
                                   std::optional<std::string_view> request_id = std::nullopt) const {
        const auto block = detail::c_text(block_id);
        const auto next = detail::c_text(action);
        const auto name = detail::c_text(owner);
        const auto id = detail::c_text(request_id.value_or(""));
        bigip_transaction *tx = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_iapps_lx_lifecycle(device_.get(), block.c_str(), next.c_str(), name.c_str(),
                                                    request_id ? id.c_str() : nullptr, &tx, error);
        });
        return Transaction(tx);
    }

    /** A transaction from the stored form of a preview. Qualify reads again. */
    Transaction restore(std::string_view stored) const {
        const auto text = detail::c_text(stored);
        bigip_transaction *tx = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_restore(device_.get(), text.c_str(), &tx, error);
        });
        return Transaction(tx);
    }
    /**
     * Records an ownership claim of each object in the journal, with no change to its fields. All
     * claims are written, or none.
     * @throws not_found_error `bigip.adopt.absent` for an object that does not exist.
     * @throws stale_error `bigip.adopt.changed` for an object that is not as `expected` read it.
     * @throws conflict_error `bigip.ownership.other` for an object that another owner claims.
     */
    std::vector<Claim> adopt(const std::vector<KeyView> &keys, const Adoption &adoption) const {
        bigip_claims *claims = nullptr;
        with_adoption(adoption, [&](const bigip_adoption &native) {
            const auto handles = key_handles(keys);
            detail::control_call([&](bigip_error **error) {
                return bigip_device_adopt(device_.get(), handles.data(), handles.size(), &native, &claims, error);
            });
        });
        return Claim::each(claims);
    }
    /** The ownership claim of each key, or std::nullopt. Reads the journal only. */
    std::vector<std::optional<Claim>> claims(const std::vector<KeyView> &keys) const {
        const auto handles = key_handles(keys);
        bigip_claims *claims = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_device_claims(device_.get(), handles.data(), handles.size(), &claims, error);
        });
        return Claim::entries(claims);
    }
    /**
     * Ends the claims of an owner, and leaves the objects in place. Gives the claims that ended.
     * @throws not_found_error `bigip.ownership.none` for an object that the owner does not claim.
     */
    std::vector<Claim> relinquish(const std::vector<KeyView> &keys, std::string_view owner, std::string_view actor,
                                  std::string_view approval, const Call &call = Call::none()) const {
        Adoption adoption;
        adoption.owner = owner;
        adoption.actor = actor;
        adoption.approval = approval;
        adoption.call = &call;
        bigip_claims *claims = nullptr;
        with_adoption(adoption, [&](const bigip_adoption &native) {
            const auto handles = key_handles(keys);
            detail::control_call([&](bigip_error **error) {
                return bigip_device_relinquish(device_.get(), handles.data(), handles.size(), &native, &claims, error);
            });
        });
        return Claim::each(claims);
    }

private:
    friend class Adaptor;
    explicit Device(bigip_device *device) noexcept : device_(device) {}
    template <class Function>
    static Transaction draft(std::optional<std::string_view> request_id, Function operation) {
        const auto id = detail::c_text(request_id.value_or(""));
        bigip_transaction *tx = nullptr;
        detail::control_call([&](bigip_error **error) {
            return operation(request_id ? id.c_str() : nullptr, &tx, error);
        });
        return Transaction(tx);
    }

    template<class Read>
    static std::string read_json(Read read) {
        char *result = nullptr;
        detail::control_call([&](bigip_error **error) { return read(&result, error); });
        const detail::Owned<char, bigip_text_free> owned(result);
        return std::string(owned.get());
    }

    template<class Draft>
    Transaction named_workload(Draft make, std::string_view object, std::string_view owner,
                               std::optional<std::string_view> request_id) const {
        const auto target = detail::c_text(object);
        const auto name = detail::c_text(owner);
        const auto id = detail::c_text(request_id.value_or(""));
        bigip_transaction *tx = nullptr;
        detail::control_call([&](bigip_error **error) {
            return make(device_.get(), target.c_str(), name.c_str(), request_id ? id.c_str() : nullptr, &tx, error);
        });
        return Transaction(tx);
    }

    template<class Draft>
    Transaction from_template(Draft make, std::string_view object, std::string_view template_id,
                              std::uint64_t generation, const SecretToken &input, std::string_view owner,
                              std::optional<std::string_view> request_id) const {
        const auto target = detail::c_text(object);
        const auto model = detail::c_text(template_id);
        const auto name = detail::c_text(owner);
        const auto id = detail::c_text(request_id.value_or(""));
        const detail::NativeSecretToken token(input);
        bigip_transaction *tx = nullptr;
        detail::control_call([&](bigip_error **error) {
            return make(device_.get(), target.c_str(), model.c_str(), generation, token.get(), name.c_str(),
                        request_id ? id.c_str() : nullptr, &tx, error);
        });
        return Transaction(tx);
    }

    static std::vector<const bigip_key *> key_handles(const std::vector<KeyView> &keys) {
        std::vector<const bigip_key *> handles;
        for (const auto &key : keys) handles.push_back(key.key_);
        return handles;
    }
    template <typename Use>
    static void with_adoption(const Adoption &adoption, Use use) {
        detail::NativeValues values;
        const bigip_adoption native{values.text(adoption.owner),
                                    values.texts(adoption.managed),
                                    adoption.managed.size(),
                                    values.text(adoption.actor),
                                    values.text(adoption.approval),
                                    adoption.expected ? adoption.expected->view_.get() : nullptr,
                                    adoption.call ? adoption.call->native() : nullptr};
        use(native);
    }
    detail::Owned<bigip_device, bigip_device_free> device_;
};

class Driver;
namespace stats { class TcpSampler; }
namespace transport {
class Connection;
}

/** A member of a pool of the fixture device. */
struct FixtureMember {
    std::string name; /**< Full name, such as `/Common/web1:80`. */
    std::int64_t ratio; /**< Ratio. */
};

/**
 * A device in memory with one pool, for tests. A driver of your program can give each request to
 * it with answer(), on any thread.
 */
class FixtureDevice {
public:
    /** A device with one pool and its members. */
    static FixtureDevice pool(std::string_view pool, const std::vector<FixtureMember> &members) {
        const auto name = detail::c_text(pool);
        std::vector<std::string> names;
        for (const auto &member : members) names.push_back(detail::c_text(member.name));
        std::vector<bigip_fixture_member> native;
        for (std::size_t i = 0; i < members.size(); ++i) native.push_back({names[i].c_str(), members[i].ratio});
        bigip_fixture_device *device = nullptr;
        detail::check_abi();
        detail::control_call([&](bigip_error **error) {
            return bigip_fixture_device_pool(name.c_str(), native.data(), native.size(), &device, error);
        });
        return FixtureDevice(device);
    }
    /** A copy that verifies its transport, so it carries secrets. */
    FixtureDevice verified() const { return FixtureDevice(bigip_fixture_device_verified(device_.get())); }
    /** Adds an HTTP monitor. @throws invalid_error If the device refuses it. */
    void add_monitor(std::string_view name, std::int64_t interval) const {
        const auto text = detail::c_text(name);
        if (!bigip_fixture_device_add_monitor(device_.get(), text.c_str(), interval)) {
            detail::throw_argument("The fixture device did not add the monitor");
        }
    }
    /** Ratio of a member of a pool, or std::nullopt. */
    std::optional<std::int64_t> ratio(std::string_view pool, std::string_view member) const {
        const auto pool_text = detail::c_text(pool);
        const auto member_text = detail::c_text(member);
        std::int64_t ratio = 0;
        if (!bigip_fixture_device_ratio(device_.get(), pool_text.c_str(), member_text.c_str(), &ratio)) {
            return std::nullopt;
        }
        return ratio;
    }
    /**
     * Adds an access profile, applied, with a policy of two items: `<profile>_ent` with the caption
     * `Start`, and `<profile>_end` with `Allow`. A change of an item is an apply cycle.
     * @throws invalid_error If the device refuses it.
     */
    void add_portal(std::string_view profile) const {
        const auto text = detail::c_text(profile);
        if (!bigip_fixture_device_add_portal(device_.get(), text.c_str())) {
            detail::throw_argument("The fixture device did not add the portal");
        }
    }
    /**
     * Adds a virtual server that uses the profile, so traffic uses it.
     * @throws invalid_error If the device refuses it.
     */
    void serve(std::string_view virtual_server, std::string_view profile) const {
        const auto name = detail::c_text(virtual_server);
        const auto used = detail::c_text(profile);
        if (!bigip_fixture_device_serve(device_.get(), name.c_str(), used.c_str())) {
            detail::throw_argument("The fixture device did not add the virtual server");
        }
    }
    /** Number of profiles of a virtual server. */
    std::size_t virtual_profiles(std::string_view virtual_server) const {
        const auto name = detail::c_text(virtual_server);
        return bigip_fixture_device_virtual_profiles(device_.get(), name.c_str());
    }
    /** Number of lock and token data groups on the device. */
    std::size_t locks() const noexcept { return bigip_fixture_device_locks(device_.get()); }
    /** True once a monitor has a password. The fixture never gives it back. */
    bool has_password(std::string_view monitor) const {
        const auto text = detail::c_text(monitor);
        return bigip_fixture_device_has_password(device_.get(), text.c_str());
    }
    std::uint32_t commits() const noexcept { return bigip_fixture_device_commits(device_.get()); }
    /** Number of requests that were not a GET. */
    std::size_t writes() const noexcept { return bigip_fixture_device_writes(device_.get()); }
    /**
     * Sends one request to the fixture and gives its answer, so a Exchange of a test can return it
     * from send().
     * @throws bigip::error If the fixture gives no answer.
     */
    RestAnswer answer(const RestMessage &request) const {
        detail::NativeValues values;
        std::vector<bigip_rest_header> headers;
        for (const auto &[name, value] : request.headers) headers.push_back({bytes(name), bytes(value)});
        const bigip_rest_message native{values.text(request.method), values.text(request.target), headers.data(),
                                        headers.size(), bytes(request.body)};
        const bigip_rest_response *reply = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_fixture_device_exchange(device_.get(), &native, &reply, error);
        });
        const std::unique_ptr<const bigip_rest_response, decltype(&bigip_rest_response_free)> owned(
            reply, bigip_rest_response_free);
        RestAnswer answer{bigip_rest_response_status(reply), {}, detail::read_text(bigip_rest_response_body(reply))};
        const auto count = bigip_rest_response_header_count(reply);
        for (std::size_t i = 0; i < count; ++i) {
            bigip_rest_header header{};
            if (bigip_rest_response_header(reply, i, &header)) {
                answer.headers.emplace_back(detail::read_text(header.name), detail::read_text(header.value));
            }
        }
        return answer;
    }

private:
    friend class transport::Connection;
    explicit FixtureDevice(bigip_fixture_device *device) noexcept : device_(device) {}
    static bigip_bytes bytes(std::string_view text) noexcept {
        return {text.empty() ? nullptr : reinterpret_cast<const std::uint8_t *>(text.data()), text.size()};
    }
    detail::Owned<bigip_fixture_device, bigip_fixture_device_free> device_;
};

namespace detail {
/** A driver from a function. */
class FunctionExchange final : public Exchange {
public:
    FunctionExchange(std::function<RestAnswer(const RestMessage &)> send, bool verifies)
        : send_(std::move(send)), verifies_(verifies) {}
    RestAnswer send(const RestMessage &request) override { return send_(request); }
    bool verifies_tls() const override { return verifies_; }

private:
    std::function<RestAnswer(const RestMessage &)> send_;
    bool verifies_;
};
}

namespace transport {
/**
 * Your own certificate authorities, such as that of your company: PEM with one or more certificates.
 * Connection::https() reads them, and throws an error with the code `bigip.connection.ca` if there is
 * no certificate.
 *
 * The device must have a certificate with the name or the address that you connect to in its subject
 * alternative name. The certificate that a new BIG-IP makes for itself normally does not have it, so
 * it fails also as its own authority.
 */
class CaCertificates {
public:
    static CaCertificates file(std::string_view path) { return {detail::c_text(path), true}; }
    static CaCertificates pem(std::string_view text) { return {detail::c_text(text), false}; }

private:
    friend class Connection;
    CaCertificates(std::string text, bool is_file) : text_(std::move(text)), is_file_(is_file) {}
    std::string text_;
    bool is_file_;
};

/**
 * The transport to one authority, as a value: HTTPS, SSH, a file, bytes, the fixture device, or
 * your Exchange. It holds no password: at each login it asks Providers::credentials(). A copy
 * shares it.
 *
 * ```cpp
 * const auto https = bigip::transport::Connection::https("bigip.example:443", "admin");
 * drivers.add("east-a", bigip::Driver::rest(https));
 * ```
 */
class Connection {
public:
    /**
     * HTTPS to a management authority, such as `bigip.example:443`, for one account. The certificate
     * of the device must come from a public certificate authority. Turn verify_tls off only for a lab.
     */
    static Connection https(std::string_view authority, std::string_view account, bool verify_tls = true) {
        bigip_tls_options tls{};
        tls.insecure_skip_verify = !verify_tls;
        return https(authority, account, tls);
    }
    /**
     * HTTPS that trusts only your own certificate authorities. The first call fails with the code
     * `bigip.transport.certificate` if the certificate of the device is not from them, or has another
     * name.
     */
    static Connection https(std::string_view authority, std::string_view account, const CaCertificates &ca) {
        bigip_tls_options tls{};
        (ca.is_file_ ? tls.ca_file : tls.ca_pem) = ca.text_.c_str();
        return https(authority, account, tls);
    }
    /**
     * SSH to an authority, such as `bigip.example` or `bigip.example:2222`, for one account, with an
     * OpenSSH known-hosts file.
     */
    static Connection ssh(std::string_view authority, std::string_view account, std::string_view known_hosts) {
        const auto authority_text = detail::c_text(authority);
        const auto account_text = detail::c_text(account);
        const auto hosts = detail::c_text(known_hosts);
        return make([&](bigip_connection **connection, bigip_error **error) {
            return bigip_connection_ssh(authority_text.c_str(), account_text.c_str(), hosts.c_str(), connection, error);
        });
    }
    /** The device shell and tmsh through the iControl REST driver of an HTTPS connection. */
    static Connection shell_over_rest(const Connection &https) {
        return make([&](bigip_connection **connection, bigip_error **error) {
            return bigip_connection_shell_over_rest(https.connection_.get(), connection, error);
        });
    }
    /** The `/mgmt/tm/asm` routes through the device shell of a connection. See Driver::with_asm(). */
    static Connection asm_shell(const Connection &shell) {
        return make([&](bigip_connection **connection, bigip_error **error) {
            return bigip_connection_asm_shell(shell.connection_.get(), connection, error);
        });
    }
    /** A local file, such as a UCS or an SCF. It is read when a driver asks. */
    static Connection file(std::string_view path) {
        const auto text = detail::c_text(path);
        return make([&](bigip_connection **connection, bigip_error **error) {
            return bigip_connection_file(text.c_str(), connection, error);
        });
    }
    /** Bytes in memory, such as an archive, with a name for provenance. The connection keeps a copy. */
    static Connection bytes(std::string_view name, std::string_view content) {
        const auto text = detail::c_text(name);
        const bigip_bytes native{content.empty() ? nullptr : reinterpret_cast<const std::uint8_t *>(content.data()),
                                 content.size()};
        return make([&](bigip_connection **connection, bigip_error **error) {
            return bigip_connection_bytes(text.c_str(), native, connection, error);
        });
    }
    /** The fixture device, for tests: iControl REST and tmsh. */
    static Connection fixture(const FixtureDevice &device) {
        return make([&](bigip_connection **connection, bigip_error **error) {
            return bigip_connection_fixture(device.device_.get(), connection, error);
        });
    }
    /**
     * iControl REST through your exchange, a subclass of Exchange, which adds the credentials
     * itself. If send() throws, the library gets no answer.
     */
    static Connection exchange(const std::shared_ptr<Exchange> &mine) {
        const auto native = detail::make_exchange(mine);
        return make([&](bigip_connection **connection, bigip_error **error) {
            return bigip_connection_exchange(native.get(), connection, error);
        });
    }
    /** iControl REST through a copy of your exchange. */
    template <typename Mine, typename = std::enable_if_t<std::is_base_of_v<Exchange, std::decay_t<Mine>>>>
    static Connection exchange(Mine &&mine) {
        return Connection::exchange(
            std::shared_ptr<Exchange>(std::make_shared<std::decay_t<Mine>>(std::forward<Mine>(mine))));
    }
    /**
     * iControl REST through a function, such as a lambda, that sends one request. Set `verifies_tls`
     * only if it verifies the certificate of the appliance.
     */
    static Connection exchange(std::function<RestAnswer(const RestMessage &)> send, bool verifies_tls = false) {
        if (!send) detail::throw_argument("The exchange function is empty");
        return Connection::exchange(
            std::shared_ptr<Exchange>(std::make_shared<detail::FunctionExchange>(std::move(send), verifies_tls)));
    }
    /**
     * A copy for another account. A driver reads the roles of the account at the first qualify.
     * HTTPS and SSH log in as it.
     */
    Connection with_account(std::string_view account) const {
        const auto text = detail::c_text(account);
        return make([&](bigip_connection **connection, bigip_error **error) {
            return bigip_connection_with_account(connection_.get(), text.c_str(), connection, error);
        });
    }

private:
    friend class ::bigip::Driver;
    friend class ::bigip::stats::TcpSampler;
    static Connection https(std::string_view authority, std::string_view account, const bigip_tls_options &tls) {
        const auto authority_text = detail::c_text(authority);
        const auto account_text = detail::c_text(account);
        return make([&](bigip_connection **connection, bigip_error **error) {
            return bigip_connection_https(authority_text.c_str(), account_text.c_str(), &tls, connection, error);
        });
    }
    template <typename Make>
    static Connection make(Make make) {
        bigip_connection *connection = nullptr;
        detail::check_abi();
        detail::control_call([&](bigip_error **error) { return make(&connection, error); });
        return Connection(connection);
    }
    explicit Connection(bigip_connection *connection) : connection_(connection, bigip_connection_free) {}
    std::shared_ptr<bigip_connection> connection_;
};
}

/** Options of the archive driver. */
struct ArchiveOptions {
    /** `scf`, `ucs` or `qkview`. Without one, the driver infers the format. */
    std::optional<std::string> format = std::nullopt;
    /** The passphrase of an encrypted UCS. The resolver of the providers gives it when the first read opens the file. */
    std::optional<SecretToken> passphrase = std::nullopt;
};

class Providers;
class DeclaredPlan;
class RestResponse;
struct InventoryRequest;
class RestInventory;
class InventorySet;
class TmshQuery;
class TmshWriter;
struct ConnectionSample;
struct ConnectionLookup;
struct ConnectionLookupSample;
struct RrdQuery;
struct RrdSample;
struct DeclaredApplicationRead;
struct DeclaredApplications;
struct DeclaredCheck;
struct EstatePreview;
struct TimingSample;
struct TmshOutput;
enum class RestMethod : std::uint32_t;

/**
 * What one raw request of a Driver uses. The request refers to both, so they must live until it
 * returns.
 */
struct RequestOptions {
    /** Gives the password of the account and the secrets. A connection that needs none can omit it. */
    const Providers *providers = nullptr;
    /** Limit and cancellation of the wait. A change that was sent can still occur after its end. */
    const Call *call = nullptr;
};

namespace detail {
struct Raw;
}

/**
 * A driver over a connection. Drivers::add() adds it for an authority. A copy shares it, and the
 * options change each copy.
 *
 * ```cpp
 * auto rest = bigip::Driver::rest(https);
 * rest.with_tmui(bigip::Driver::tmui(https));
 * ```
 *
 * The other methods are the raw layer: they read, and writer() changes the device, with no preview,
 * journal or outcome. A failure throws a bigip::error.
 */
class Driver {
public:
    /** The iControl REST driver, for reads and writes. */
    static Driver rest(const transport::Connection &connection) { return make(bigip_driver_rest, connection); }
    /** The tmsh driver, for reads and writes. */
    static Driver tmsh(const transport::Connection &connection) { return make(bigip_driver_tmsh, connection); }
    /** The tmctl statistics driver. Use with a REST or tmsh configuration driver. */
    static Driver tmctl(const transport::Connection &connection) { return make(bigip_driver_tmctl, connection); }
    /** The archive driver (UCS, SCF or QKView): read-only. */
    static Driver archive(const transport::Connection &connection) { return make(bigip_driver_archive, connection); }
    /**
     * @anchor archive_driver_cpp
     * The archive driver with an expected format and a protected passphrase.
     */
    static Driver archive(const transport::Connection &connection, const ArchiveOptions &options) {
        detail::NativeValues values;
        const auto *format = options.format ? values.text(*options.format) : nullptr;
        bigip_secret_token token{};
        if (options.passphrase) {
            token.secret = values.text(options.passphrase->secret);
            token.source = options.passphrase->source ? values.text(*options.passphrase->source) : nullptr;
            token.version = options.passphrase->version ? values.text(*options.passphrase->version) : nullptr;
        }
        bigip_driver *driver = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_driver_archive_with_options(connection.connection_.get(), format,
                                                     options.passphrase ? &token : nullptr, &driver, error);
        });
        return Driver(driver);
    }
    /** The tmui driver over an HTTPS connection. Give it to with_tmui(). */
    static Driver tmui(const transport::Connection &connection) { return make(bigip_driver_tmui, connection); }

    /**
     * Composes drivers of one device with the ordered selection rule.
     *
     * The result owns a copy of each child. Set leaf options before
     * composing. Use the result as one driver in Drivers::add().
     * A primary read tries the next driver after a failure that proves the
     * request was not sent. A later driver can supplement a successful read.
     * A write prefers a driver that can carry the whole change. Ordered
     * write groups require Transaction::accept_ordered().
     */
    static Driver ordered(const std::vector<Driver> &children) {
        detail::check_abi();
        std::vector<const bigip_driver *> handles;
        handles.reserve(children.size());
        for (const auto &child : children) handles.push_back(child.driver_.get());
        bigip_driver *driver = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_driver_list(handles.data(), handles.size(), BIGIP_LIST_ORDERED, &driver, error);
        });
        return Driver(driver);
    }

    /** Wraps a copy of this driver in a configuration cache. No I/O. */
    Driver cached(std::chrono::milliseconds max_age, std::size_t max_bytes) const {
        detail::check_abi();
        const bigip_cache_options options{detail::age_ms(max_age), max_bytes};
        bigip_driver *driver = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_driver_cached(driver_.get(), &options, &driver, error);
        });
        return Driver(driver);
    }

    /**
     * Gives a REST, tmsh, tmctl or archive driver another name before you compose it. Views give the
     * name as the source, and errors and the journal have it. The default is `rest`, `tmsh`, `tmctl` or
     * `archive`. Two drivers of a device need two names. A recovery needs the name that the run had.
     */
    Driver &with_name(std::string_view name) {
        const auto text = detail::c_text(name);
        detail::control_call([&](bigip_error **error) {
            return bigip_driver_set_name(driver_.get(), text.c_str(), error);
        });
        return *this;
    }

    /** Gives a REST or tmsh driver the tmui driver of the same device. */
    Driver &with_tmui(const Driver &tmui) {
        detail::control_call([&](bigip_error **error) {
            return bigip_driver_set_tmui(driver_.get(), tmui.driver_.get(), error);
        });
        return *this;
    }
    /** Gives a tmsh driver a carrier of the `/mgmt/tm/asm` routes, such as Connection::asm_shell(). */
    Driver &with_asm(const transport::Connection &carrier) {
        detail::control_call([&](bigip_error **error) {
            return bigip_driver_set_asm(driver_.get(), carrier.connection_.get(), error);
        });
        return *this;
    }
    /** Gives a tmsh driver a shell of the same device, for ZoneRunner. */
    Driver &with_shell(const transport::Connection &shell) {
        detail::control_call([&](bigip_error **error) {
            return bigip_driver_set_shell(driver_.get(), shell.connection_.get(), error);
        });
        return *this;
    }

    /**
     * Sends a read-only request to a v21 route. The parameters replace the template segments, in
     * order. Parameters and query values have no URL encoding. An error status is also a response.
     * See @ref cpp_rest_example.
     */
    RestResponse inspect(RestMethod method, std::string_view route,
                         std::initializer_list<std::string_view> parameters = {},
                         std::initializer_list<std::pair<std::string_view, std::string_view>> query = {},
                         const RequestOptions &options = {}) const;
    /**
     * @anchor inspect_rest_cpp
     * Sends a read-only request to a v21 route, with parameters from a vector.
     */
    template <typename Parameter,
              typename Query = std::initializer_list<std::pair<std::string_view, std::string_view>>>
    RestResponse inspect(RestMethod method, std::string_view route, const std::vector<Parameter> &parameters,
                         const Query &query = {}, const RequestOptions &options = {}) const;
    /** Reads selected running fields from one REST collection within a row budget. */
    RestInventory inventory(const InventoryRequest &request, const RequestOptions &options = {}) const;
    /** Captures a fixed plan on this REST connection for scoped refresh. */
    InventorySet inventory_set(const std::vector<InventoryRequest> &requests,
                               const RequestOptions &options = {}) const;
    /**
     * Reads the timing counters of an iRule through iControl REST. If the device changes during the
     * read, it throws integrity_error. See @ref cpp_sample_timing_example.
     */
    TimingSample sample_rule_timing(std::string_view rule, const RequestOptions &options = {}) const;
    /**
     * Reads the connections to a listener port through iControl REST. If the device changes during
     * the read, it throws integrity_error. See @ref cpp_sample_connections_example.
     */
    ConnectionSample sample_connections(std::uint16_t listener_port, const RequestOptions &options = {}) const;
    /** Reads a bounded table matching endpoint selectors on either connection leg. */
    ConnectionLookupSample lookup_connections(const ConnectionLookup &query, const RequestOptions &options = {}) const;
    /** Reads one bounded RRD window from this REST connection's verified member. */
    RrdSample rrd_history(const RrdQuery &query, const RequestOptions &options = {}) const;
    /**
     * Reads the path of each application of the Declarative API through iControl REST. See
     * @ref cpp_declared_example.
     */
    DeclaredApplications declared_applications(const RequestOptions &options = {}) const;
    /** Reads an application as it is now. See @ref cpp_declared_example. */
    DeclaredApplicationRead declared_application(std::string_view application,
                                                 const RequestOptions &options = {}) const;
    /** Finds what prevents a plan on this device. It changes nothing. See @ref cpp_declared_example. */
    DeclaredCheck check_declared(const DeclaredPlan &plan, const RequestOptions &options = {}) const;
    /**
     * @anchor tmsh_read_cpp
     * Reads any tmsh component through a tmsh driver: its configuration, its state or its manual
     * page. See @ref cpp_tmsh_change_example.
     */
    TmshOutput read(const TmshQuery &query, const RequestOptions &options = {}) const;
    /** Changes the device through a tmsh driver. The writer uses the options for each change. */
    TmshWriter writer(const RequestOptions &options = {}) const;

private:
    friend class Drivers;
    friend class TmshWriter;
    static Driver make(bigip_result (*make)(const bigip_connection *, bigip_driver **, bigip_error **),
                       const transport::Connection &connection) {
        bigip_driver *driver = nullptr;
        detail::control_call([&](bigip_error **error) { return make(connection.connection_.get(), &driver, error); });
        return Driver(driver);
    }
    explicit Driver(bigip_driver *driver) : driver_(driver, bigip_driver_free) {}
    std::shared_ptr<bigip_driver> driver_;
};

/**
 * The drivers of an adaptor. Give each named authority one driver.
 * Use Driver::ordered() to combine REST, tmsh and statistics for one
 * authority. Optional caching belongs to the driver, including when it
 * wraps the full composition.
 *
 * The adaptor takes copies. Repeated add() calls for one authority use
 * the same ordered rule as Driver::ordered().
 */
class Drivers {
public:
    Drivers() : drivers_(bigip_drivers_new()) {
        if (!drivers_) throw std::bad_alloc();
    }

    /** Adds a driver at the end of the drivers of an authority. The driver stays yours. */
    Drivers &add(std::string_view authority, const Driver &driver) {
        const auto name = detail::c_text(authority);
        detail::control_call([&](bigip_error **error) {
            return bigip_drivers_add(drivers_.get(), name.c_str(), driver.driver_.get(), error);
        });
        return *this;
    }
    /** Adds drivers for an authority, in this order. */
    Drivers &add(std::string_view authority, const std::vector<Driver> &drivers) {
        for (const auto &driver : drivers) add(authority, driver);
        return *this;
    }

    /**
     * @anchor drivers_preview_cpp
     * Compares an estate manifest in JSON with the devices and archives of its authorities. It only
     * reads. Each authority has one REST, tmsh or archive driver. See @ref cpp_estate_readers_example.
     */
    EstatePreview preview(std::string_view manifest, const RequestOptions &options = {}) const;

private:
    friend class Adaptor;
    detail::Owned<bigip_drivers, bigip_drivers_free> drivers_;
};

/**
 * Gives the password of an account on an authority at each login, or nothing if you do not have
 * it. If it throws, the login fails.
 */
using CredentialFunction =
    std::function<std::optional<SecretValue>(std::string_view authority, std::string_view account)>;

namespace detail {
inline bool call_credentials(void *context, const char *authority, const char *account,
                             bigip_secret_answer *answer) noexcept {
    try {
        const auto value = (*static_cast<const CredentialFunction *>(context))(authority, account);
        return value && bigip_secret_answer_set(answer, value->reveal().data(), value->reveal().size());
    } catch (...) {
        callback_exception() = std::current_exception();
        return false;
    }
}

inline void free_credentials(void *context) noexcept { delete static_cast<CredentialFunction *>(context); }
}

/** The providers of an adaptor: the journal, the resolver of secrets and the credentials. */
class Providers {
public:
    /** A journal in memory, which ends with the process. */
    static Providers in_memory() {
        auto *providers = bigip_providers_in_memory();
        if (!providers) throw std::bad_alloc();
        return Providers(providers);
    }
    /** A durable journal in a directory. */
    static Providers journal(std::string_view directory) {
        const auto path = detail::c_text(directory);
        bigip_providers *providers = nullptr;
        detail::control_call([&](bigip_error **error) { return bigip_providers_journal(path.c_str(), &providers, error); });
        return Providers(providers);
    }
    /**
     * Gives the providers a resolver: a subclass of SecretResolver or a function. The driver calls it
     * just before the send. If it throws, the library reports that it cannot answer.
     */
    Providers &secrets(const SecretSource &resolver) {
        if (!bigip_providers_set_secrets(providers_.get(), resolver.resolver_.get())) {
            detail::throw_argument("The providers did not take the resolver");
        }
        return *this;
    }
    /**
     * Gives the providers the function that gives the password of an account at each login. When
     * the adaptor opens, each connection without one gets it. The library calls it in the thread
     * that logs in, and clears the bytes of the answer after the login.
     */
    Providers &credentials(CredentialFunction function) {
        if (!function) detail::throw_argument("The credentials function is empty");
        auto context = std::make_unique<CredentialFunction>(std::move(function));
        if (!bigip_providers_set_credentials(providers_.get(), detail::call_credentials, context.get(),
                                             detail::free_credentials)) {
            detail::throw_argument("The providers did not take the credentials function");
        }
        static_cast<void>(context.release()); // the library frees it
        return *this;
    }

private:
    friend class Adaptor;
    friend struct detail::Raw;
    explicit Providers(bigip_providers *providers) noexcept : providers_(providers) {}
    detail::Owned<bigip_providers, bigip_providers_free> providers_;
};

namespace detail {
/** Runs one raw function of the C library, and owns what it gives. */
struct Raw {
    template <typename Result, void (*Free)(const Result *), typename Request>
    static auto get(const RequestOptions &options, Request request) {
        Result *result = nullptr;
        run(options, [&](const bigip_providers *providers, const bigip_call *call, bigip_error **error) {
            return request(providers, call, &result, error);
        });
        return std::unique_ptr<const Result, void (*)(const Result *)>(result, Free);
    }
    template <typename Request>
    static void run(const RequestOptions &options, Request request) {
        const auto *providers = options.providers ? options.providers->providers_.get() : nullptr;
        const auto *call = options.call ? options.call->native() : nullptr;
        control_call([&](bigip_error **error) { return request(providers, call, error); });
    }
};
}

/**
 * Opens one entry point for the drivers of each authority and the journal of their changes.
 *
 * Add one or more drivers to @ref bigip::Drivers for each named authority. Open the adaptor,
 * then call @ref bigip::Adaptor::device "device()" to select the authority for reads and changes.
 * The lookup does no I/O. It throws @ref bigip::error with code `bigip.adaptor.authority` if
 * the authority is unknown. Use @ref bigip::Device::load "Device::load()" to read objects.
 *
 * The adaptor owns its native handle. You can move it. A @ref bigip::Device,
 * @ref bigip::Transaction or @ref bigip::Run stays usable after the adaptor is destroyed.
 * Opening the adaptor waits synchronously. An optional @ref bigip::Call can limit the wait.
 * The default journal is in memory. Use @ref bigip::Providers::journal with the same authority
 * setup when another process must reopen a run.
 *
 * @anchor cpp_adaptor_flow
 * <a href="../docs/design/api/adaptor.html#adaptor-flow-diagram">
 * <img src="../docs/guides/projection-flow.svg" alt="The adaptor reads through a driver and projects the result into a typed view">
 * </a>
 *
 * <a href="../python-api/glossary.html#term-Authority">Authority</a> ·
 * <a href="../python-api/glossary.html#term-Journal">Journal</a> ·
 * <a href="../docs/design/api/adaptor.html">Adaptor design</a>
 *
 * @anchor cpp_adaptor_fixture_open
 * The fixture registers a REST driver for `east-a` and selects that device. The device lookup
 * sends no request. The <a href="../bindings/cpp/docs/check-a-change.html#run-the-checked-change">
 * complete C++ example</a> then loads and checks a pool change.
 *
 * @snippet adaptor/checked_change.cpp open-adaptor
 */
class Adaptor {
public:
    /** Opens an adaptor for the drivers. The journal is in memory. */
    static Adaptor open(const Drivers &drivers, const Call &call = Call::none()) {
        return open(drivers, nullptr, call);
    }
    /** Opens an adaptor for the drivers and the providers. */
    static Adaptor open(const Drivers &drivers, const Providers &providers, const Call &call = Call::none()) {
        return open(drivers, providers.providers_.get(), call);
    }
    /** The device of an authority. No I/O. */
    Device device(std::string_view authority) const {
        const auto name = detail::c_text(authority);
        bigip_device *device = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_adaptor_device(adaptor_.get(), name.c_str(), &device, error);
        });
        return Device(device);
    }
    /**
     * Opens a run by its ID. To reopen it in another process, use the same
     * durable journal and configured authorities.
     */
    Run run(std::string_view id, const Call &call = Call::none()) const {
        const auto text = detail::c_text(id);
        bigip_run *run = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_adaptor_run(adaptor_.get(), text.c_str(), call.native(), &run, error);
        });
        return Run(run);
    }
    /** Opens the admitted run of a request ID in the journal of this adaptor. */
    Run run_for_request(std::string_view request_id, const Call &call = Call::none()) const {
        const auto text = detail::c_text(request_id);
        bigip_run *run = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_adaptor_run_for_request(adaptor_.get(), text.c_str(), call.native(), &run, error);
        });
        return Run(run);
    }
    /** Continues each run of the journal that has no final outcome, and gives their statuses. */
    std::vector<RunStatus> recover(const Call &call = Call::none()) const {
        bigip_run_statuses *statuses = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_adaptor_recover(adaptor_.get(), call.native(), &statuses, error);
        });
        const detail::Owned<bigip_run_statuses, bigip_run_statuses_free> owned(statuses);
        std::vector<RunStatus> result;
        const auto count = bigip_run_statuses_count(statuses);
        for (std::size_t i = 0; i < count; ++i) result.push_back(Run::copy_status(bigip_run_statuses_at(statuses, i)));
        return result;
    }

private:
    friend class Estate;
    static Adaptor open(const Drivers &drivers, const bigip_providers *providers, const Call &call) {
        bigip_adaptor *adaptor = nullptr;
        detail::check_abi();
        detail::control_call([&](bigip_error **error) {
            return bigip_adaptor_open(drivers.drivers_.get(), providers, call.native(), &adaptor, error);
        });
        return Adaptor(adaptor);
    }
    explicit Adaptor(bigip_adaptor *adaptor) noexcept : adaptor_(adaptor) {}
    detail::Owned<bigip_adaptor, bigip_adaptor_free> adaptor_;
};

/** The handles owned by the adaptor layer. The root names denote the same types. */
namespace adaptor {
using ::bigip::EncryptedUcsReceipt;
using ::bigip::EncryptedUcsRequest;
using Adaptor = ::bigip::Adaptor;
using Device = ::bigip::Device;
using PersistenceClient = ::bigip::PersistenceClient;
using PersistenceNode = ::bigip::PersistenceNode;
using PersistencePoolMember = ::bigip::PersistencePoolMember;
using PersistenceQuery = ::bigip::PersistenceQuery;
using PersistenceCount = ::bigip::PersistenceCount;
using Transaction = ::bigip::Transaction;
using View = ::bigip::View;
using Run = ::bigip::Run;
}

}
#endif

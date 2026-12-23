// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Reads the shared error fixtures from bindings/tests/test_errors.py, one case a line: the name, a
// tab and the record. Each case goes through the conversion of the binding: error::from_record(),
// then error::raise(), and a catch by type. Prints what the C++ binding gives for each case, as one
// JSON line, for the checker to compare with the table.

#include "cpp/bigip.hpp"

#include <exception>
#include <iostream>
#include <optional>
#include <sstream>
#include <stdexcept>
#include <string>
#include <system_error>
#include <vector>

namespace {

std::string quoted(const std::optional<std::string> &value) {
    if (!value) return "null";
    std::string out = "\"";
    for (const char c : *value) {
        if (c == '"' || c == '\\') out += '\\';
        out += c;
    }
    return out + '"';
}

std::string names(const std::vector<std::string> &values) {
    std::string out = "[";
    for (const auto &value : values) out += (out.size() > 1 ? "," : "") + quoted(value);
    return out + ']';
}

// The type of the taxonomy, from a catch. A subtype comes before its base.
std::string type_of(const std::exception_ptr &thrown) {
    try {
        std::rethrow_exception(thrown);
    } catch (const bigip::in_doubt_error &) {
        return "InDoubtError";
    } catch (const bigip::partial_error &) {
        return "PartialError";
    } catch (const bigip::lost_race_error &) {
        return "LostRaceError";
    } catch (const bigip::conflict_error &) {
        return "ConflictError";
    } catch (const bigip::not_loaded_error &) {
        return "NotLoadedError";
    } catch (const bigip::not_found_error &) {
        return "NotFoundError";
    } catch (const bigip::invalid_error &) {
        return "InvalidError";
    } catch (const bigip::unsupported_error &) {
        return "UnsupportedError";
    } catch (const bigip::missing_input_error &) {
        return "MissingInputError";
    } catch (const bigip::unauthenticated_error &) {
        return "UnauthenticatedError";
    } catch (const bigip::denied_error &) {
        return "DeniedError";
    } catch (const bigip::stale_error &) {
        return "StaleError";
    } catch (const bigip::refused_error &) {
        return "RefusedError";
    } catch (const bigip::unavailable_error &) {
        return "UnavailableError";
    } catch (const bigip::exhausted_error &) {
        return "ExhaustedError";
    } catch (const bigip::deadline_error &) {
        return "DeadlineError";
    } catch (const bigip::cancelled_error &) {
        return "CancelledError";
    } catch (const bigip::integrity_error &) {
        return "IntegrityError";
    } catch (const bigip::internal_error &) {
        return "InternalError";
    } catch (const bigip::error &) {
        return "Error";
    } catch (...) {
        return "foreign";
    }
}

// True if a catch of Type gets the exception.
template <typename Type>
bool caught_as(const std::exception_ptr &thrown) {
    try {
        std::rethrow_exception(thrown);
    } catch (const Type &) {
        return true;
    } catch (...) {
        return false;
    }
}

// Each standard type of errors.md "Built-in base types" that a catch gets.
std::vector<std::string> builtin(const std::exception_ptr &thrown) {
    std::vector<std::string> out;
    if (caught_as<std::invalid_argument>(thrown)) out.emplace_back("std::invalid_argument");
    if (caught_as<std::out_of_range>(thrown)) out.emplace_back("std::out_of_range");
    if (caught_as<std::logic_error>(thrown)) out.emplace_back("std::logic_error");
    if (caught_as<std::system_error>(thrown)) out.emplace_back("std::system_error");
    if (caught_as<std::runtime_error>(thrown)) out.emplace_back("std::runtime_error");
    return out;
}

std::optional<std::string> errno_name(std::optional<std::errc> value) {
    if (!value) return std::nullopt;
    switch (*value) {
    case std::errc::invalid_argument: return "EINVAL";
    case std::errc::not_supported: return "ENOTSUP";
    case std::errc::permission_denied: return "EACCES";
    case std::errc::no_such_file_or_directory: return "ENOENT";
    case std::errc::file_exists: return "EEXIST";
    case std::errc::resource_unavailable_try_again: return "EAGAIN";
    case std::errc::operation_canceled: return "ECANCELED";
    case std::errc::connection_refused: return "ECONNREFUSED";
    case std::errc::connection_reset: return "ECONNRESET";
    case std::errc::timed_out: return "ETIMEDOUT";
    default: return "other";
    }
}

// The code of the cause in the native chain: std::rethrow_if_nested gives it.
std::optional<std::string> nested_cause(const bigip::error &error) {
    try {
        std::rethrow_if_nested(error);
    } catch (const bigip::error &cause) {
        return cause.code_text();
    } catch (...) {
        return "foreign";
    }
    return std::nullopt;
}

int failures = 0;

void check(bool condition, const std::string &name, const std::string &what) {
    if (condition) return;
    std::cerr << "cpp: " << name << ": " << what << '\n';
    ++failures;
}

}

int main() {
    std::string line;
    while (std::getline(std::cin, line)) {
        const auto tab = line.find('\t');
        if (tab == std::string::npos) return 2;
        const auto name = line.substr(0, tab);
        const auto made = bigip::error::from_record(line.substr(tab + 1));

        std::exception_ptr thrown;
        try {
            made.raise();
        } catch (...) {
            thrown = std::current_exception();
        }
        check(caught_as<std::exception>(thrown), name, "a catch of std::exception does not get it");
        try {
            std::rethrow_exception(thrown);
        } catch (const bigip::error &error) {
            const auto cause = error.cause();
            const auto nested = nested_cause(error);
            check(nested == (cause ? std::optional<std::string>(cause->code_text()) : std::nullopt), name,
                  "the nested cause is not cause()");
            check(error.error_code().category() == bigip::category(), name, "error_code() is not in bigip::category()");
            if (error.in_doubt()) {
                check(error.error_code() == bigip::error_class::in_doubt, name, "an error in doubt has another code");
            }
            if (const auto *system = dynamic_cast<const std::system_error *>(&error)) {
                check(error.errc() && system->code() == *error.errc(), name, "code() is not the errc");
            }
            if (error.class_name() == "refused") check(error.step().has_value(), name, "a refused error has no step");

            std::vector<std::string> never;
            if (error.in_doubt() || error.kind() == "partial") {
                // Never a network failure or a timeout, so a retry helper never sends it again.
                if (caught_as<std::system_error>(thrown)) never.emplace_back("std::system_error");
                if (error.retryable()) never.emplace_back("retryable");
            }

            std::ostringstream out;
            out << "{\"name\":" << quoted(name) << ",\"type\":" << quoted(type_of(thrown))
                << ",\"code\":" << quoted(error.code_text()) << ",\"class\":" << quoted(error.class_name())
                << ",\"retry\":" << quoted(error.retry()) << ",\"retry_after\":";
            if (error.retry_after()) {
                out << error.retry_after()->count();
            } else {
                out << "null";
            }
            out << ",\"delivery\":" << quoted(error.delivery())
                << ",\"retryable\":" << (error.retryable() ? "true" : "false")
                << ",\"in_doubt\":" << (error.in_doubt() ? "true" : "false")
                << ",\"device\":" << quoted(error.device()) << ",\"source\":" << quoted(error.source())
                << ",\"operation\":" << quoted(error.operation()) << ",\"attempts\":" << error.attempts()
                << ",\"cause\":" << quoted(nested) << ",\"builtin\":" << names(builtin(thrown))
                << ",\"never\":" << names(never);
            out << ",\"outcomes\":[";
            const char *separator = "";
            for (const auto &[item, failure] : error.outcomes()) {
                out << separator << '[' << quoted(item) << ','
                    << quoted(failure ? std::optional<std::string>(failure->code_text()) : std::nullopt) << ','
                    << (failure && failure->retryable() ? "true" : "false") << ']';
                separator = ",";
            }
            out << ']';
            // An error in doubt and a partial error have no errc: they are never a network failure.
            if (error.errc()) out << ",\"errno\":" << quoted(errno_name(error.errc()));
            out << '}';
            std::cout << out.str() << '\n';
        } catch (...) {
            check(false, name, "a catch of bigip::error does not get it");
        }
    }
    return failures == 0 ? 0 : 1;
}

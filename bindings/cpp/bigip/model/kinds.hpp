// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_MODEL_KINDS_HPP
#define TCL_LSP_BIGIP_BINDING_MODEL_KINDS_HPP

#include "../control.hpp"

#include <cstdint>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

/**
 * @file
 * The base of the generated headers of the model. `bigip-control-generate cpp` writes one header
 * for each module of the catalogue, such as bigip/model/ltm.hpp with the namespace
 * bigip::model::ltm, and catalogue.hpp includes them all.
 *
 * Each kind, such as `ltm/pool`, has a class that reads an Observation, such as
 * bigip::model::ltm::Pool. Its constructor throws bigip::invalid_error for an observation of
 * another kind. Each field is a function:
 *
 * - It gives std::nullopt when the field is not set or is null.
 * - It throws bigip::not_loaded_error, with the code `bigip.view.not-loaded`, when the load did
 *   not read the field. An absent value never looks empty.
 * - A field of parts, such as the members of a pool, gives a std::map from each name to the class
 *   of the part.
 *
 * A kind that the library can manage also has an edit class, such as PoolEdit, that changes one
 * object through a Transaction. A call of a field sets it, and its `clear_` function gives it
 * back its default. A field that the device sets has neither. A field of parts gives the edit of
 * each part by name, with the path `members`, its name and then the field.
 *
 * ```cpp
 * namespace ltm = bigip::model::ltm;
 * const auto key = device.key(ltm::Pool::kind, "/Common/web");
 * const auto view = device.load(key);
 * const ltm::Pool pool(view.at(key));
 * pool.load_balancing_mode();                 // std::optional<std::string>
 * pool.members().at("/Common/web1:80").ratio();
 *
 * ltm::PoolEdit edit(tx, key);
 * edit.description("checkout");
 * edit.members()["/Common/web1:80"].ratio(5);
 * edit.clear_description();
 * ```
 *
 * An object is a view into its View, and an edit borrows its Transaction and its key: they must
 * live longer. The classes have no dynamic members.
 */

namespace bigip::model {

/** What a program can do with the objects of a kind. */
enum class Access {
    manage, /**< A reviewed kind: read, then change through a transaction. */
    read, /**< A kind with captured fields: read only. */
    refer /**< A kind with no fields: a link can name it. */
};

namespace detail {
/** The error of a field that the load did not read. */
inline std::shared_ptr<const ::bigip::detail::ErrorRecord> not_loaded(std::string_view kind, std::string_view field,
                                                                     std::string_view why) {
    auto record = std::make_shared<::bigip::detail::ErrorRecord>();
    record->kind = "error";
    record->code = "bigip.view.not-loaded";
    record->class_name = "invalid";
    record->message = std::string(kind) + " " + std::string(field) + ": " + std::string(why) +
                      "; load it with Device::load";
    record->retry = "refresh";
    record->delivery = "not-sent";
    record->record = "{}";
    return record;
}

/** True if a text is one of the words of a true flag, in any case. */
inline bool true_word(std::string_view text) {
    for (const std::string_view word : {"true", "yes", "enabled", "enable"}) {
        if (text.size() != word.size()) continue;
        bool same = true;
        for (std::size_t i = 0; i < text.size() && same; ++i) {
            const char c = text[i] >= 'A' && text[i] <= 'Z' ? static_cast<char>(text[i] - 'A' + 'a') : text[i];
            same = c == word[i];
        }
        if (same) return true;
    }
    return false;
}

/** A list of names, as a Value. */
inline Value names_value(const std::vector<std::string_view> &names) {
    List list;
    for (const auto name : names) list.items.emplace_back(name);
    return Value(std::move(list));
}
}

/** An object of one kind, read from an Observation of a View. */
class Object {
public:
    /** The key of the object. */
    KeyView key() const noexcept { return observation_.key(); }
    /** The full path, such as `/Common/web`. */
    std::string_view name() const noexcept { return key().name(); }
    /** The observation. */
    Observation observation() const noexcept { return observation_; }
    /** The state of a field by its catalogue name, such as `default-pool`. */
    FieldState field_state(std::string_view field) const {
        const auto found = observation_.field(field);
        return found ? found->state : FieldState::unread;
    }
    friend bool operator==(const Object &a, const Object &b) noexcept {
        return a.kind_ == b.kind_ && a.key() == b.key();
    }
    friend bool operator!=(const Object &a, const Object &b) noexcept { return !(a == b); }

protected:
    Object(Observation observation, std::string_view kind, std::string_view class_name)
        : observation_(observation), kind_(kind) {
        if (observation.key().kind() != kind) {
            ::bigip::detail::throw_argument(std::string(class_name) + " reads " + std::string(kind) + ", not " +
                                            std::string(observation.key().kind()));
        }
    }

    // The helpers of the generated functions. Their names end in `_`, which no name of a field
    // does, except a keyword of C++.

    /** The value of a known field, or std::nullopt when it is not set or is null. */
    std::optional<Value> value_(const char *field) const {
        const auto found = observation_.field(field);
        if (!found || found->state == FieldState::unread) {
            throw not_loaded_error(detail::not_loaded(kind_, field, "the load did not read it"));
        }
        if (found->state == FieldState::opaque) {
            throw not_loaded_error(detail::not_loaded(kind_, field, "its value is opaque"));
        }
        if (found->state != FieldState::known || found->value.is_null()) return std::nullopt;
        return found->value;
    }

    std::optional<std::string> text_(const char *field) const {
        const auto value = value_(field);
        if (!value) return std::nullopt;
        return text_of(*value);
    }

    std::optional<std::int64_t> integer_(const char *field) const {
        const auto value = value_(field);
        if (!value) return std::nullopt;
        if (const auto *number = value->get_if<std::int64_t>()) return *number;
        if (const auto *flag = value->get_if<bool>()) return *flag ? 1 : 0;
        const auto text = text_of(*value);
        std::size_t used = 0;
        std::int64_t number = 0;
        try {
            number = std::stoll(text, &used, 10);
        } catch (const std::exception &) {
            used = 0;
        }
        if (text.empty() || used != text.size()) {
            ::bigip::detail::throw_argument(std::string(kind_) + " " + field + " is not an integer: " + text);
        }
        return number;
    }

    std::optional<bool> flag_(const char *field) const {
        const auto value = value_(field);
        if (!value) return std::nullopt;
        if (const auto *flag = value->get_if<bool>()) return *flag;
        return detail::true_word(text_of(*value));
    }

    std::optional<AddressText> address_(const char *field) const {
        auto text = text_(field);
        if (!text) return std::nullopt;
        return AddressText{std::move(*text)};
    }

    std::optional<EndpointText> endpoint_(const char *field) const {
        auto text = text_(field);
        if (!text) return std::nullopt;
        return EndpointText{std::move(*text)};
    }

    std::optional<std::vector<std::string>> links_(const char *field) const {
        const auto value = value_(field);
        if (!value) return std::nullopt;
        std::vector<std::string> names;
        if (const auto *list = value->get_if<List>()) {
            for (const auto &item : list->items) names.push_back(text_of(item));
            return names;
        }
        auto text = text_of(*value);
        if (!text.empty() && text != "none") names.push_back(std::move(text));
        return names;
    }

    /** Each part of the kind of a class, by name. */
    template <typename Part>
    std::map<std::string, Part> parts_() const {
        std::map<std::string, Part> parts;
        for (std::size_t i = 0; i < observation_.part_count(); ++i) {
            const auto part = observation_.part(i);
            if (part.key().kind() == Part::kind) parts.emplace(std::string(observation_.part_name(i)), Part(part));
        }
        return parts;
    }

private:
    /** The text of a value, as the other bindings give it. */
    static std::string text_of(const Value &value) {
        if (const auto *text = value.get_if<std::string>()) return *text;
        if (const auto *address = value.get_if<AddressText>()) return address->text;
        if (const auto *endpoint = value.get_if<EndpointText>()) return endpoint->text;
        if (const auto *number = value.get_if<std::int64_t>()) return std::to_string(*number);
        if (const auto *flag = value.get_if<bool>()) return *flag ? "true" : "false";
        if (const auto *list = value.get_if<List>()) return list->text;
        return {};
    }

    Observation observation_;
    std::string_view kind_;
};

template <typename Part>
class PartsEdit;

/** The changes to one object, or to one part of it, held in a Transaction. */
class Edit {
public:
    /** The key of the object. */
    KeyView key() const noexcept { return key_; }

protected:
    Edit(Transaction &transaction, KeyView key, std::string_view kind, std::string_view class_name,
         std::vector<std::string> path)
        : transaction_(&transaction), key_(key), path_(std::move(path)) {
        if (path_.empty() && key.kind() != kind) {
            ::bigip::detail::throw_argument(std::string(class_name) + " edits " + std::string(kind) + ", not " +
                                            std::string(key.kind()));
        }
    }

    // The helpers of the generated functions.

    void assign_(const char *field, const Value &value) { transaction_->set(key_, path(field), value); }
    void unset_(const char *field) { transaction_->clear(key_, path(field)); }

    template <typename Part>
    PartsEdit<Part> parts_(const char *field) const {
        return PartsEdit<Part>(*transaction_, key_, path_, field);
    }

private:
    Path path(const char *field) const {
        Path path(path_.begin(), path_.end());
        path.emplace_back(field);
        return path;
    }

    Transaction *transaction_;
    KeyView key_;
    std::vector<std::string> path_;
};

/** The edits of the parts of an object, by name. */
template <typename Part>
class PartsEdit {
public:
    /** The edit of the part of a name. */
    Part operator[](std::string_view name) const {
        auto path = path_;
        path.emplace_back(field_);
        path.emplace_back(name);
        return Part(*transaction_, key_, std::move(path));
    }

private:
    friend class Edit;
    PartsEdit(Transaction &transaction, KeyView key, std::vector<std::string> path, std::string field)
        : transaction_(&transaction), key_(key), path_(std::move(path)), field_(std::move(field)) {}
    Transaction *transaction_;
    KeyView key_;
    std::vector<std::string> path_;
    std::string field_;
};

}

#endif

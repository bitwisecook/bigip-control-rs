// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_DOCUMENT_HPP
#define TCL_LSP_BIGIP_BINDING_DOCUMENT_HPP

#include "model/kinds.hpp"
#include "../../c/bigip/document.h"

#include <chrono>
#include <cstdint>
#include <cstdlib>
#include <map>
#include <memory>
#include <optional>
#include <ostream>
#include <string>
#include <string_view>
#include <type_traits>
#include <utility>
#include <vector>

/**
 * @file
 * The documents of the engines that extend BIG-IP: AS3 and Declarative Onboarding (DO) declarations,
 * FAST and iApps requests, and the documents of the Declarative API. No function does I/O.
 *
 * `bigip-control-generate cpp-documents` writes one header for each engine, such as
 * bigip/document/as3.hpp with the namespace bigip::document::as3. It has a class for each class of the
 * engine, such as bigip::document::as3::Pool, and as3::parse(), which gives a Document.
 *
 * Each property of a class is a function:
 *
 * - It gives the value in its type. A property that is not there gives its default, or std::nullopt.
 * - A link gives a Link, which works like a pointer to the block that it leads to. If it leads to an
 *   object of the device, Link::device() names it, and DeviceLink::find() gives it in a view.
 * - A property with values of some types gives a Value.
 * - It throws bigip::invalid_error for a value of a wrong type and for a necessary property that is not
 *   there, and bigip::not_found_error for a link that leads to nothing.
 *
 * ```cpp
 * namespace as3 = bigip::document::as3;
 * const auto document = as3::parse(text);
 * for (const auto &service : document.all<as3::ServiceHttps>()) {
 *     if (const auto pool = service.pool()) std::cout << pool->node().name() << '\n';
 * }
 * ```
 *
 * An object keeps its document, so it stays valid without the Document.
 */

namespace bigip::document {

class Object;
class Value;
class DeviceLink;

/** The type of a value. */
enum class Type : std::uint32_t {
    nothing = BIGIP_DOCUMENT_NOTHING, /**< JSON `null`. */
    flag = BIGIP_DOCUMENT_FLAG, /**< true or false. */
    integer = BIGIP_DOCUMENT_INTEGER, /**< A whole number. */
    number = BIGIP_DOCUMENT_NUMBER, /**< Another number. */
    text = BIGIP_DOCUMENT_TEXT, /**< A text. */
    address = BIGIP_DOCUMENT_ADDRESS, /**< An address, or a network. */
    time = BIGIP_DOCUMENT_TIME, /**< A time. */
    list = BIGIP_DOCUMENT_LIST, /**< A list. */
    map = BIGIP_DOCUMENT_MAP, /**< Names that the user gives, with their values. */
    object = BIGIP_DOCUMENT_BLOCK, /**< A block of the document, or a link to one. */
    device = BIGIP_DOCUMENT_DEVICE, /**< An object of the device. */
    json = BIGIP_DOCUMENT_JSON /**< A value for which the engine publishes no type. */
};

/** What does not follow the types of the engine. It never has a value of the document. */
struct Finding {
    std::string path; /**< The JSON pointer. It has `*` in the place of a name that is a secret. */
    std::string rule; /**< Such as `type`, `unknown_property`, `missing` or `limit`. */
    std::string text; /**< The finding as a sentence. */
    std::optional<std::string> property; /**< The property, for the rules `missing` and `unknown_class`. */
    std::vector<std::string> expected; /**< The types that the value can have, for the rule `type`. */
    bool is_error; /**< True for a wrong type. False if it can be correct for another version. */
};

namespace detail {
using ::bigip::detail::control_call;
using Shared = std::shared_ptr<const bigip_document>;

template <typename>
struct Reader;

inline std::string json_of(const Shared &document, const char *path) {
    char *json = nullptr;
    control_call([&](bigip_error **error) { return bigip_document_json(document.get(), path, &json, error); });
    const std::unique_ptr<char, decltype(&bigip_text_free)> owned(json, bigip_text_free);
    return json;
}

[[noreturn]] inline void misfit(const bigip_block *block, const char *name) {
    control_call([&](bigip_error **error) { return bigip_document_misfit(block, name, error); });
    std::abort();
}
}

/**
 * A value of a property that can have values of some types. A function for a type gives std::nullopt for
 * a value of another type:
 *
 * ```cpp
 * if (const auto tls = service.server_tls()) {
 *     if (const auto server = tls->object<as3::TlsServer>()) use(server->certificates());
 * }
 * ```
 */
class Value {
public:
    /** The type of the value. */
    Type type() const noexcept { return static_cast<Type>(value_->type); }
    /** True for a secret. Do not show it in a preview, a log or an error. */
    bool is_secret() const noexcept { return value_->secret; }
    /** The value as text: also for a number, an address and a time, and the path of an object. */
    std::string text() const { return value_->text ? value_->text : ""; }
    std::optional<bool> flag() const {
        return type() == Type::flag ? std::optional(value_->flag) : std::nullopt;
    }
    std::optional<std::int64_t> integer() const {
        return type() == Type::integer ? std::optional(value_->integer) : std::nullopt;
    }
    /** The number, also for a whole number. */
    std::optional<double> number() const {
        return type() == Type::integer || type() == Type::number ? std::optional(value_->number) : std::nullopt;
    }
    std::optional<Network> network() const {
        return type() == Type::address ? std::optional(parse_network(value_->text)) : std::nullopt;
    }
    std::optional<model::Time> time() const {
        if (type() != Type::time) return std::nullopt;
        const auto rest = std::chrono::duration_cast<model::Time::duration>(std::chrono::nanoseconds(value_->nanoseconds));
        return model::Time(std::chrono::seconds(value_->integer)) + rest;
    }
    /** The items of a list. It is empty for another value. It throws at an item that is not correct. */
    std::vector<Value> items() const {
        std::vector<Value> items;
        for (std::size_t i = 0; type() == Type::list && i < value_->count; ++i) items.push_back(at(i));
        return items;
    }
    /** The values of a map, by their names. */
    std::map<std::string, Value> entries() const {
        std::map<std::string, Value> entries;
        for (std::size_t i = 0; type() == Type::map && i < value_->count; ++i) entries.emplace(value_->names[i], at(i));
        return entries;
    }
    /** The block. */
    std::optional<Object> object() const;
    /** The block, if it has the class. */
    template <typename Class>
    std::optional<Class> object() const;
    /** The object of the device that the value names. */
    std::optional<DeviceLink> device() const;

    /** Reads a value of the library. A program gets its values from an object. */
    Value(detail::Shared document, const bigip_document_value *value) : document_(std::move(document)), value_(value) {
        if (value_->type == BIGIP_DOCUMENT_ERROR) {
            detail::control_call([this](bigip_error **error) {
                *error = bigip_error_copy(value_->error);
                return BIGIP_FAILED;
            });
        }
    }

private:
    template <typename>
    friend struct detail::Reader;
    Value at(std::size_t index) const { return Value(document_, &value_->items[index]); }
    detail::Shared document_;
    const bigip_document_value *value_;
};

/** An object of the device that a document names with its path. */
class DeviceLink {
public:
    /** The full path, such as `/Common/http`, or the ID of an object that has no path. */
    const std::string &path() const noexcept { return path_; }
    /** The kinds that the object can have. `ltm/monitor/` with a star is each monitor. Empty if the types do not say. */
    const std::vector<std::string> &kinds() const noexcept { return kinds_; }
    /** The address in the REST service, if the document names the object with one. */
    const std::optional<std::string> &address() const noexcept { return address_; }
    /**
     * The object in a view of the device.
     * @throws not_loaded_error If the load did not read a kind that the object can have.
     * @throws not_found_error If the device does not have the object.
     */
    model::Object find(const View &view) const {
        using ::bigip::detail::Handles;
        std::vector<const char *> kinds;
        for (const auto &kind : kinds_) kinds.push_back(kind.c_str());
        const bigip_key *key = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_view_named(Handles::of(view), kinds.data(), kinds.size(), path_.c_str(), &key, error);
        });
        return model::Object(view, Handles::at(view, key));
    }
    /** The object, if it has the kind, such as `link.find<ltm::ProfileHttp>(view)`. */
    template <typename Kind>
    std::optional<Kind> find(const View &view) const { return find(view).template as<Kind>(); }

private:
    friend class Value;
    explicit DeviceLink(const bigip_document_value &value) : path_(value.text) {
        kinds_.assign(value.names, value.names + value.count);
        if (value.address) address_ = value.address;
    }
    std::string path_;
    std::vector<std::string> kinds_;
    std::optional<std::string> address_;
};

inline std::optional<DeviceLink> Value::device() const {
    return type() == Type::device ? std::optional(DeviceLink(*value_)) : std::nullopt;
}

/** A link of a document that leads to a block. */
struct User;

/**
 * The place of a block in its document. A block has it as node(), so that the block can have a property
 * of any name.
 */
class Node {
public:
    /** The JSON pointer of the block, such as `/web/app/pool`. */
    std::string_view path() const noexcept { return block_->path; }
    /** The path for a person. It has `*` in the place of a name that is a secret. */
    std::string_view shown() const noexcept { return block_->shown; }
    /** The name that the document gives to the block, such as `pool`. */
    std::string_view name() const noexcept { return block_->name; }
    /** The class of the engine, such as `Monitor:http`. Empty if the types do not have it. */
    std::string_view class_id() const noexcept { return block_->class_id ? block_->class_id : ""; }
    /** The block that has this one, or std::nullopt for the whole document. */
    std::optional<Object> parent() const;
    /** Each link of the document that leads to the block. */
    std::vector<User> used_by() const;
    /** The JSON text of the block, with its secrets. */
    std::string json() const { return detail::json_of(document_, block_->path); }
    /** Whether the document gives a property, by its name in the document. If not, a read gives its default. */
    bool has(std::string_view property) const noexcept {
        for (std::size_t i = 0; i < block_->given_count; ++i) {
            if (property == block_->given[i]) return true;
        }
        return false;
    }
    /** The names in the document that the class does not have. */
    std::vector<std::string> unknown() const { return {block_->unknown, block_->unknown + block_->unknown_count}; }

private:
    friend class Object;
    Node(detail::Shared document, const bigip_block *block) : document_(std::move(document)), block_(block) {}
    detail::Shared document_;
    const bigip_block *block_;
};

/** A block of a document, of any class. as() gives its type. */
class Object {
public:
    /** Reads a block of the library. A program gets its objects from a Document. */
    Object(detail::Shared document, const bigip_block *block) : document_(std::move(document)), block_(block) {}
    /** The place of the block, its JSON and its users. */
    Node node() const { return Node(document_, block_); }
    /** True for a block of a class, such as `object.is<as3::Pool>()`. */
    template <typename Class>
    bool is() const noexcept {
        if constexpr (std::is_same_v<Class, Object>) {
            return true;
        } else {
            return bigip_document_model_is(block_, Class::class_id);
        }
    }
    /** The block with the type of its class, or std::nullopt if it has another class. */
    template <typename Class>
    std::optional<Class> as() const {
        if (!is<Class>()) return std::nullopt;
        return Class(document_, block_);
    }
    /** Two objects are equal if they are the same block of the same document. */
    friend bool operator==(const Object &a, const Object &b) noexcept { return a.block_ == b.block_; }
    friend bool operator!=(const Object &a, const Object &b) noexcept { return !(a == b); }

protected:
    /** A property that is not always there. */
    template <typename Result>
    std::optional<Result> optional_(const char *name) const {
        const auto *found = bigip_block_value(block_, name);
        if (!found || found->type == BIGIP_DOCUMENT_NOTHING) return std::nullopt;
        return read_<Result>(Value(document_, found), name);
    }
    /** A property that is necessary or has a default. */
    template <typename Result>
    Result value_(const char *name) const {
        auto found = optional_<Result>(name);
        if (!found) detail::misfit(block_, name);
        return *std::move(found);
    }
    template <typename Result>
    Result link_(const char *name) const {
        const auto *found = bigip_block_value(block_, name);
        if (!found || found->type == BIGIP_DOCUMENT_NOTHING) return Result();
        return Result(document_, found);
    }
    /** The values with a name that the user gives. */
    Value others_() const { return Value(document_, &block_->others); }
    template <typename Result>
    Result read_(const Value &value, const char *name) const {
        auto found = detail::Reader<Result>::read(value);
        if (!found) detail::misfit(block_, name);
        return *std::move(found);
    }
    /** The first native object that the block sets. */
    template <typename Kind>
    Kind native_() const;
    std::vector<model::Object> natives_() const;
    View native_view_() const;
    std::optional<model::Object> native_at_(const View &view, std::size_t index) const;

    detail::Shared document_;
    const bigip_block *block_;
};

struct User {
    Object object; /**< The nearest block that has the link. */
    std::string path; /**< The JSON pointer of the link. */
};

inline std::optional<Object> Value::object() const {
    if (type() != Type::object) return std::nullopt;
    return Object(document_, bigip_document_block(document_.get(), value_->text));
}

template <typename Class>
std::optional<Class> Value::object() const {
    const auto found = object();
    return found ? found->template as<Class>() : std::nullopt;
}

inline std::optional<Object> Node::parent() const {
    if (!block_->parent) return std::nullopt;
    return Object(document_, bigip_document_block(document_.get(), block_->parent));
}

inline std::vector<User> Node::used_by() const {
    std::vector<User> users;
    for (std::size_t i = 0; i < block_->user_count; ++i) {
        const auto &user = block_->users[i];
        users.push_back({Object(document_, bigip_document_block(document_.get(), user.block)), user.path});
    }
    return users;
}

/** A block with the name that the document gives to it. */
inline std::ostream &operator<<(std::ostream &out, const Object &object) {
    const auto shown = object.node().shown();
    return out << (shown.empty() ? "the document" : shown);
}

/**
 * A link, which works like a pointer to the block that it leads to. It is false if the property is not
 * set. `*` and `->` throw if the link leads to no block of the class.
 */
template <typename Class>
class Link {
public:
    /** The link of a property that is not set. */
    Link() = default;
    /** Reads a link of the library. */
    Link(detail::Shared document, const bigip_document_value *value) : document_(std::move(document)), value_(value) {
        if (!value_->link) static_cast<void>(read());
    }
    /** False if the property is not set. */
    explicit operator bool() const noexcept { return value_ != nullptr; }
    /** The name that the document gives. */
    std::string name() const {
        const char *name = !value_ ? nullptr : value_->link ? value_->link : value_->text;
        return name ? name : "";
    }
    /** The block, or std::nullopt for a link to something else. @throws not_found_error If it leads to nothing. */
    std::optional<Class> object() const {
        if (!value_) return std::nullopt;
        return read().template object<Class>();
    }
    /** The object of the device, for a link that leads to one. */
    std::optional<DeviceLink> device() const { return value_ ? read().device() : std::nullopt; }
    /** The word in the place of a link, such as `none`. */
    std::optional<std::string> word() const {
        if (!value_ || value_->type != BIGIP_DOCUMENT_TEXT) return std::nullopt;
        return value_->text;
    }
    /** What the link leads to, of any type. */
    Value value() const {
        if (!value_) throw std::bad_optional_access();
        return read();
    }
    /** The block. @throws std::bad_optional_access If the link leads to no block of the class. */
    Class operator*() const { return object().value(); }
    model::detail::Arrow<Class> operator->() const { return model::detail::Arrow<Class>(**this); }

private:
    Value read() const { return Value(document_, value_); }
    detail::Shared document_;
    const bigip_document_value *value_ = nullptr;
};

namespace detail {
template <>
struct Reader<Value> {
    static std::optional<Value> read(const Value &value) { return value; }
};
template <>
struct Reader<std::string> {
    static std::optional<std::string> read(const Value &value) {
        return value.type() == Type::text ? std::optional(value.text()) : std::nullopt;
    }
};
template <>
struct Reader<bool> {
    static std::optional<bool> read(const Value &value) { return value.flag(); }
};
template <>
struct Reader<std::int64_t> {
    static std::optional<std::int64_t> read(const Value &value) { return value.integer(); }
};
template <>
struct Reader<double> {
    static std::optional<double> read(const Value &value) { return value.number(); }
};
template <>
struct Reader<Network> {
    static std::optional<Network> read(const Value &value) { return value.network(); }
};
template <>
struct Reader<model::Time> {
    static std::optional<model::Time> read(const Value &value) { return value.time(); }
};
template <typename Enum>
struct Reader<model::Word<Enum>> {
    static std::optional<model::Word<Enum>> read(const Value &value) {
        if (value.type() != Type::text) return std::nullopt;
        return model::Word<Enum>(std::string_view(value.text()));
    }
};
template <typename Class>
struct Reader<Link<Class>> {
    static std::optional<Link<Class>> read(const Value &value) { return Link<Class>(value.document_, value.value_); }
};
template <typename Item>
struct Reader<std::vector<Item>> {
    static std::optional<std::vector<Item>> read(const Value &value) {
        if (value.type() != Type::list) return std::nullopt;
        std::vector<Item> items;
        for (std::size_t i = 0; i < value.value_->count; ++i) {
            // A link that leads to nothing gives its error when the program follows it.
            if constexpr (std::is_constructible_v<Item, Shared, const bigip_document_value *>) {
                items.push_back(Item(value.document_, &value.value_->items[i]));
            } else {
                auto item = Reader<Item>::read(value.at(i));
                if (!item) return std::nullopt;
                items.push_back(*std::move(item));
            }
        }
        return items;
    }
};
template <typename Item>
struct Reader<std::map<std::string, Item>> {
    static std::optional<std::map<std::string, Item>> read(const Value &value) {
        if (value.type() != Type::map) return std::nullopt;
        std::map<std::string, Item> entries;
        for (std::size_t i = 0; i < value.value_->count; ++i) {
            auto item = Reader<Item>::read(value.at(i));
            if (!item) return std::nullopt;
            entries.emplace(value.value_->names[i], *std::move(item));
        }
        return entries;
    }
};
/** A block of one class. */
template <typename Class>
struct Reader {
    static std::optional<Class> read(const Value &value) { return value.template object<Class>(); }
};
}

/** The objects of a block by the names that the document gives. */
class Objects {
public:
    /** Reads the objects of a block. */
    explicit Objects(const Value &value) : objects_(*detail::Reader<std::map<std::string, Object>>::read(value)) {}
    std::size_t size() const noexcept { return objects_.size(); }
    bool empty() const noexcept { return objects_.empty(); }
    auto begin() const noexcept { return objects_.begin(); }
    auto end() const noexcept { return objects_.end(); }
    /** The objects of one class, such as `tenant.objects().of<as3::Application>()`. */
    template <typename Class>
    std::map<std::string, Class> of() const {
        std::map<std::string, Class> found;
        for (const auto &[name, object] : objects_) {
            if (auto one = object.template as<Class>()) found.emplace(name, *std::move(one));
        }
        return found;
    }
    /** The object of a name. @throws std::out_of_range If there is none. */
    const Object &at(const std::string &name) const { return objects_.at(name); }

private:
    std::map<std::string, Object> objects_;
};

/** A document of an engine, with its objects, its links and its check. It cannot change. A copy is cheap. */
class Document {
public:
    /**
     * Reads the JSON text of a document. The namespace of each engine has parse() for it.
     * @param engine Engine, such as `as3`.
     * @param class_id Class of a document that is only one object, such as `Pool`, or nullptr.
     * @throws invalid_error If the text is not JSON. The error has no value of the document.
     */
    Document(const char *engine, const char *class_id, std::string_view json) {
        const std::string text = ::bigip::detail::c_text(json);
        bigip_document *document = nullptr;
        detail::control_call([&](bigip_error **error) {
            return bigip_document_parse(engine, class_id, text.c_str(), &document, error);
        });
        document_ = {document, bigip_document_free};
    }
    /** The engine, such as `as3`. */
    std::string_view engine() const noexcept { return bigip_document_engine(document_.get()); }
    /** The version of the engine that the types are from. */
    std::string_view version() const noexcept { return bigip_document_version(document_.get()); }
    /** What does not follow the types. */
    std::vector<Finding> findings() const {
        std::vector<Finding> findings;
        for (std::size_t i = 0; i < bigip_document_finding_count(document_.get()); ++i) {
            const auto &one = *bigip_document_finding_at(document_.get(), i);
            findings.push_back({one.path, one.rule, one.text, std::nullopt,
                                {one.expected, one.expected + one.expected_count}, one.is_error});
            if (one.property) findings.back().property = one.property;
        }
        return findings;
    }
    /** The whole document: an object, or a list of them. */
    Value value() const { return Value(document_, bigip_document_root(document_.get())); }
    /** The object of the whole document. @throws std::bad_optional_access If it has another class. */
    template <typename Class>
    Class root() const { return value().template object<Class>().value(); }
    /** Each block of one class, at any depth. */
    template <typename Class = Object>
    std::vector<Class> all() const {
        std::vector<Class> found;
        for (std::size_t i = 0; i < bigip_document_block_count(document_.get()); ++i) {
            auto one = Object(document_, bigip_document_block_at(document_.get(), i)).template as<Class>();
            if (one) found.push_back(*std::move(one));
        }
        return found;
    }
    /** The block at a JSON pointer, such as `/web/app/pool`, or std::nullopt. */
    std::optional<Object> find(std::string_view pointer) const {
        const auto *block = bigip_document_block(document_.get(), std::string(pointer).c_str());
        return block ? std::optional(Object(document_, block)) : std::nullopt;
    }
    /** The block at a JSON pointer, if it has the class. */
    template <typename Class>
    std::optional<Class> find(std::string_view pointer) const {
        const auto found = find(pointer);
        return found ? found->template as<Class>() : std::nullopt;
    }
    /** The document as JSON text, with its secrets. */
    std::string json() const { return detail::json_of(document_, ""); }

private:
    detail::Shared document_;
};

inline View Object::native_view_() const {
    const bigip_view *view = nullptr;
    detail::control_call([&](bigip_error **error) {
        view = bigip_document_native_view(document_.get(), error);
        return *error ? BIGIP_FAILED : BIGIP_SUCCEEDED;
    });
    // The document has the view, so the view keeps the document.
    return ::bigip::detail::Handles::view({document_, view});
}

inline std::optional<model::Object> Object::native_at_(const View &view, std::size_t index) const {
    using ::bigip::detail::Handles;
    const bigip_key *key = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_view_document_object(Handles::of(view), block_->native, index, &key, error);
    });
    return key ? std::optional(model::Object(view, Handles::at(view, key))) : std::nullopt;
}

inline std::vector<model::Object> Object::natives_() const {
    const auto view = native_view_();
    std::vector<model::Object> found;
    while (const auto one = native_at_(view, found.size())) found.push_back(*one);
    return found;
}

template <typename Kind>
Kind Object::native_() const {
    const auto found = native_at_(native_view_(), 0).value();
    if constexpr (std::is_same_v<Kind, model::Object>) {
        return found;
    } else {
        return found.template as<Kind>().value();
    }
}

}

#endif

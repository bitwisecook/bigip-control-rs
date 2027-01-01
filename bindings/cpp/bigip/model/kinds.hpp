// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_MODEL_KINDS_HPP
#define TCL_LSP_BIGIP_BINDING_MODEL_KINDS_HPP

#include "../control.hpp"

#include <array>
#include <charconv>
#include <chrono>
#include <cstdint>
#include <initializer_list>
#include <iterator>
#include <memory>
#include <optional>
#include <ostream>
#include <string>
#include <string_view>
#include <type_traits>
#include <utility>
#include <variant>
#include <vector>

/**
 * @file
 * The base of the generated headers of the model. `bigip-control-generate cpp` writes one header
 * for each module of the catalogue, such as bigip/model/ltm.hpp with the namespace
 * bigip::model::ltm, and catalogue.hpp includes them all. Include the header of each module that
 * you follow a link to.
 *
 * Each kind, such as `ltm/pool`, has a class, such as bigip::model::ltm::Pool. View::at(),
 * View::find() and View::all() give its objects. Each field is a function:
 *
 * - It gives std::nullopt when the field is not set.
 * - It throws when the view does not have the value: bigip::not_loaded_error for a field that the
 *   load did not read. An absent value never looks empty.
 * - A field with a link gives a Link, which works like a pointer to the other object.
 * - A field of parts, such as the members of a pool, gives Parts: a range of the objects.
 *
 * A kind that the library can manage also has an edit class, such as PoolEdit, from
 * Transaction::edit(). A call of a field sets it, and its `clear_` function gives it back its
 * default. A field that the device sets has neither.
 *
 * ```cpp
 * namespace ltm = bigip::model::ltm;
 * const auto view = device.load<ltm::Virtual>({"default-pool"});
 * const auto server = view.at<ltm::Virtual>("/Shop/checkout");
 * for (const auto &member : server.default_pool()->members()) {
 *     std::cout << member.name() << ' ' << member.ratio().value_or(1) << '\n';
 * }
 *
 * auto edit = tx.edit(*server.default_pool());
 * edit.description("checkout").clear_min_active_members();
 * edit.members()["web1:80"].ratio(5);
 * ```
 *
 * An object keeps its view, so it stays valid without the View. An edit borrows its Transaction.
 */

namespace bigip::model {

class Object;
class Users;
template <typename Part>
class Parts;
template <typename Type>
class Block;
template <typename Type>
class Blocks;
template <typename Part>
class PartsEdit;
template <typename Target>
class Links;

/** What a program can do with the objects of a kind. */
enum class Access {
    manage, /**< A reviewed kind: read, then change through a transaction. */
    read, /**< A kind with captured fields: read only. */
    refer /**< A kind with no fields: a link can name it. */
};

/** An integer, or a word in its place, such as `indefinite`. */
using NumberOrWord = std::variant<std::int64_t, std::string>;

/** An item of a list, or a text that is not such a value, such as `ALL` between networks. */
template <typename Type>
using ValueOrText = std::variant<Type, std::string>;

/** A point in time. The device gives seconds. */
using Time = std::chrono::system_clock::time_point;

namespace detail {
using ::bigip::detail::control_call;
using ::bigip::detail::Handles;

[[noreturn]] inline void throw_not_recognised(KeyView key, std::string_view field, const std::string &why) {
    auto record = std::make_shared<::bigip::detail::ErrorRecord>();
    record->kind = "error";
    record->code = "bigip.view.not-recognised";
    record->class_name = "invalid";
    record->message = std::string(key.kind()) + " " + std::string(key.name()) + " " + std::string(field) + ": " + why;
    record->retry = "never";
    record->delivery = "not-sent";
    record->record = "{}";
    throw invalid_error(record);
}

[[noreturn]] inline void throw_not_found(std::string_view authority, std::string_view kind, std::string_view name) {
    auto record = std::make_shared<::bigip::detail::ErrorRecord>();
    record->kind = "error";
    record->code = "bigip.view.not-found";
    record->class_name = "not-found";
    record->message = std::string(authority) + " has no " + std::string(kind) + " " + std::string(name);
    record->retry = "never";
    record->delivery = "not-sent";
    record->record = "{}";
    throw not_found_error(record);
}

/** The text of a value, as the other bindings give it. */
inline std::string text_of(const Value &value) {
    if (const auto *text = value.get_if<std::string>()) return *text;
    if (const auto *address = value.get_if<AddressText>()) return address->text;
    if (const auto *endpoint = value.get_if<EndpointText>()) return endpoint->text;
    if (const auto *number = value.get_if<std::int64_t>()) return std::to_string(*number);
    if (const auto *flag = value.get_if<bool>()) return *flag ? "true" : "false";
    if (const auto *list = value.get_if<List>()) {
        if (!list->text.empty()) return list->text;
        std::string text;
        for (const auto &item : list->items) text += (text.empty() ? "" : " ") + text_of(item);
        return text;
    }
    return {};
}

inline std::optional<std::int64_t> integer_of(std::string_view text) {
    std::int64_t number = 0;
    const auto *end = text.data() + text.size();
    const auto result = std::from_chars(text.data(), end, number);
    if (result.ec != std::errc() || result.ptr != end) return std::nullopt;
    return number;
}

/** The pointer of an `->` on a value that an expression makes. */
template <typename Value>
class Arrow {
public:
    explicit Arrow(Value value) : value_(std::move(value)) {}
    const Value *operator->() const noexcept { return &value_; }

private:
    Value value_;
};

/** Iterator over the entries of a container with `size()` and `operator[]`, which gives a value. */
template <typename Container>
class IndexIterator {
public:
    using iterator_category = std::input_iterator_tag;
    using value_type = std::decay_t<decltype(std::declval<const Container &>()[std::size_t{}])>;
    using difference_type = std::ptrdiff_t;
    using pointer = Arrow<value_type>;
    using reference = decltype(std::declval<const Container &>()[std::size_t{}]);
    IndexIterator(const Container *container, std::size_t index) noexcept : container_(container), index_(index) {}
    reference operator*() const { return (*container_)[index_]; }
    pointer operator->() const { return pointer(**this); }
    IndexIterator &operator++() noexcept { ++index_; return *this; }
    IndexIterator operator++(int) noexcept { auto copy = *this; ++index_; return copy; }
    friend bool operator==(const IndexIterator &a, const IndexIterator &b) noexcept { return a.index_ == b.index_; }
    friend bool operator!=(const IndexIterator &a, const IndexIterator &b) noexcept { return a.index_ != b.index_; }

private:
    const Container *container_;
    std::size_t index_;
};
}

/**
 * A word of a field. It converts to its enum, so a `switch` takes it. A device of a later version can
 * give a word that this version does not know: the enum is then `unrecognised`, and text() has the word.
 */
template <typename Enum>
class Word {
public:
    /** A word of the catalogue. */
    Word(Enum value) : value_(value) {
        constexpr auto names = catalogue_words(Enum{});
        const auto index = static_cast<std::size_t>(value);
        if (index < names.size()) text_ = names[index];
    }
    /** The word of a text. */
    explicit Word(std::string_view text) : text_(text), value_(Enum::unrecognised) {
        constexpr auto names = catalogue_words(Enum{});
        for (std::size_t i = 0; i < names.size(); ++i) {
            if (names[i] == text) value_ = static_cast<Enum>(i);
        }
    }
    operator Enum() const noexcept { return value_; }
    /** The word of the BIG-IP. */
    const std::string &text() const noexcept { return text_; }
    /** False for a word that this version does not know. The edit of a closed set refuses it. */
    bool known() const noexcept { return value_ != Enum::unrecognised; }
    friend std::ostream &operator<<(std::ostream &out, const Word &word) { return out << word.text_; }
    friend bool operator==(const Word &a, const Word &b) { return a.text_ == b.text_; }
    friend bool operator!=(const Word &a, const Word &b) { return !(a == b); }
    friend bool operator==(const Word &a, Enum b) noexcept { return a.value_ == b; }
    friend bool operator!=(const Word &a, Enum b) noexcept { return a.value_ != b; }
    friend bool operator==(Enum a, const Word &b) noexcept { return a == b.value_; }
    friend bool operator!=(Enum a, const Word &b) noexcept { return a != b.value_; }

private:
    std::string text_;
    Enum value_;
};

namespace detail {
// How a list reads and writes an item.
template <typename Type>
struct Item;
template <>
struct Item<std::string> {
    static std::string read(std::string text) { return text; }
    static Value value(const std::string &item) { return item; }
};
template <>
struct Item<NumberOrWord> {
    static NumberOrWord read(std::string text) {
        if (const auto number = integer_of(text)) return *number;
        return text;
    }
    static Value value(const NumberOrWord &item) {
        return std::visit([](const auto &found) { return Value(found); }, item);
    }
};
template <typename Enum>
struct Item<Word<Enum>> {
    static Word<Enum> read(const std::string &text) { return Word<Enum>(std::string_view(text)); }
    static Value value(const Word<Enum> &item) { return item.text(); }
};
template <typename Type>
struct Item<ValueOrText<Type>> {
    static ValueOrText<Type> read(std::string text) {
        try {
            if constexpr (std::is_same_v<Type, Address>) return parse_address(text);
            else return parse_network(text);
        } catch (const std::invalid_argument &) {
            return text;
        }
    }
    static Value value(const ValueOrText<Type> &item) {
        if (const auto *text = std::get_if<std::string>(&item)) return *text;
        return to_string(std::get<Type>(item));
    }
};
}

/**
 * The name of an object of one kind, such as `ltm::Pool::named("/Common/web")`. It needs no view, and
 * the object does not have to exist. It converts to a KeyView.
 */
template <typename Kind>
class Ref {
public:
    /** The name of an object. The only object of its kind has an empty name. */
    explicit Ref(std::string_view name) : key_(Kind::kind, name) {}
    /** The full name. */
    std::string_view name() const noexcept { return key_.name(); }
    /** The key. It is valid while this name lives. */
    KeyView ref() const noexcept { return key_; }
    operator KeyView() const noexcept { return key_; }

private:
    Key key_;
};

/** An object of a view, of any kind. as() gives its type. */
class Object {
public:
    /** Reads an observation. A program gets its objects from a View. */
    Object(View view, Observation observation) : view_(std::move(view)), observation_(observation) {}

    /** The key of the object, with its kind. It is valid while the view of the object lives. */
    KeyView ref() const noexcept { return observation_.key(); }
    operator KeyView() const noexcept { return ref(); }
    /** The full name, such as `/Common/web`. */
    std::string_view name() const noexcept { return ref().name(); }
    /** The view that the object came from. */
    const View &view() const noexcept { return view_; }
    /** The facts of the object, with the driver and the state of each field. */
    Observation observation() const noexcept { return observation_; }
    /** The state of a field by its catalogue name, such as `default-pool`. */
    FieldState field_state(std::string_view field) const {
        const auto found = observation_.field(field);
        return found ? found->state : FieldState::unread;
    }
    /** The object that this part belongs to, or std::nullopt if it is not a part. */
    std::optional<Object> parent() const {
        const auto key = ref().parent();
        if (!key) return std::nullopt;
        return Object(view_, detail::Handles::at(view_, detail::Handles::of(*key)));
    }
    /** The objects of the view with a link to this one. */
    Users used_by() const;
    /** True for an object of a kind, such as `object.is<ltm::Pool>()`. */
    template <typename Kind>
    bool is() const noexcept { return ref().kind() == Kind::kind; }
    /** The object with the type of its kind, or std::nullopt if it has another kind. */
    template <typename Kind>
    std::optional<Kind> as() const {
        if (!is<Kind>()) return std::nullopt;
        return Kind(view_, observation_);
    }
    /** Two objects are equal if they are the same object of the same device. */
    friend bool operator==(const Object &a, const Object &b) noexcept {
        return a.ref() == b.ref() && a.view_.authority() == b.view_.authority();
    }
    friend bool operator!=(const Object &a, const Object &b) noexcept { return !(a == b); }

private:
    View view_;
    Observation observation_;
};

/**
 * The link of a field, which works like a pointer to the other object:
 *
 * ```cpp
 * if (const auto pool = server.default_pool()) std::cout << pool->members().size();
 * ```
 *
 * It is false if the field is not set. If the view does not have the other object, `*` and `->` throw
 * error(): the link shows why, and never looks empty.
 */
template <typename Target>
class Link {
public:
    /** The link of a field that is not set. */
    Link() = default;
    /** False if the field is not set. */
    explicit operator bool() const noexcept { return links_ != nullptr; }
    /** The full name of the other object. Empty if the field is not set. */
    std::string_view name() const noexcept {
        const char *name = links_ ? bigip_links_name_at(links_.get(), index_) : nullptr;
        return name ? name : "";
    }
    /** True if the view has the other object. */
    bool loaded() const noexcept { return key() != nullptr; }
    /** Why the view does not have the other object. */
    std::optional<::bigip::error> error() const {
        const auto *found = links_ ? bigip_links_error_at(links_.get(), index_) : nullptr;
        if (!found) return std::nullopt;
        return ::bigip::error(::bigip::detail::error_record(found));
    }
    /**
     * The other object.
     * @throws std::bad_optional_access If the field is not set.
     * @throws not_loaded_error If the load did not read the object.
     * @throws not_found_error If the device does not have the object.
     */
    Target value() const {
        if (!links_) throw std::bad_optional_access();
        if (const auto *found = key()) return Target(*view_, detail::Handles::at(*view_, found));
        error()->raise();
    }
    Target operator*() const { return value(); }
    detail::Arrow<Target> operator->() const { return detail::Arrow<Target>(value()); }

private:
    friend class Fields;
    template <typename Any>
    friend class Links;
    Link(View view, std::shared_ptr<const bigip_links> links, std::size_t index)
        : view_(std::move(view)), links_(std::move(links)), index_(index) {}
    const bigip_key *key() const noexcept { return links_ ? bigip_links_key_at(links_.get(), index_) : nullptr; }
    std::optional<View> view_;
    std::shared_ptr<const bigip_links> links_;
    std::size_t index_ = 0;
};

/** A link, or a word that the device takes in its place, such as `automap`. */
template <typename Target>
class LinkOrWord : public Link<Target> {
public:
    LinkOrWord() = default;
    LinkOrWord(Link<Target> link) : Link<Target>(std::move(link)) {}
    explicit LinkOrWord(std::string word) : word_(std::move(word)) {}
    /** The word, or std::nullopt for a link. */
    const std::optional<std::string> &word() const noexcept { return word_; }

private:
    std::optional<std::string> word_;
};

namespace detail {
inline std::shared_ptr<const bigip_links> field_links(const View &view, KeyView from, const char *field,
                                                      const char *through, const char *kind) {
    bigip_links *links = nullptr;
    control_call([&](bigip_error **error) {
        return bigip_view_links(Handles::of(view), Handles::of(from), field, through, kind, &links, error);
    });
    return {links, bigip_links_free};
}
}

/** The links of a field, in the order of the device: a range of Link. objects() follows them. */
template <typename Target>
class Links {
public:
    using value_type = Link<Target>;
    using const_iterator = detail::IndexIterator<Links>;

    std::size_t size() const noexcept { return bigip_links_count(links_.get()); }
    bool empty() const noexcept { return size() == 0; }
    Link<Target> operator[](std::size_t index) const { return Link<Target>(view_, links_, index); }
    const_iterator begin() const noexcept { return const_iterator(this, 0); }
    const_iterator end() const noexcept { return const_iterator(this, size()); }
    /** The name of each other object. */
    std::vector<std::string_view> names() const {
        std::vector<std::string_view> names;
        for (std::size_t i = 0; i < size(); ++i) names.push_back((*this)[i].name());
        return names;
    }
    /** The other objects. It throws at the first one that the view does not have. */
    std::vector<Target> objects() const {
        std::vector<Target> objects;
        for (std::size_t i = 0; i < size(); ++i) objects.push_back((*this)[i].value());
        return objects;
    }
    /**
     * The other objects of one kind, such as `profiles().objects<ltm::ProfileClientSsl>()`. It throws at the
     * first link that can lead to the kind and has no object in the view.
     */
    template <typename Kind>
    std::vector<Kind> objects() const {
        const std::string kind(Kind::kind);
        return Links<Kind>(view_, from_, field_, through_, detail::field_links(view_, from_, field_, through_, kind.c_str()))
            .objects();
    }

private:
    friend class Fields;
    template <typename Any>
    friend class Links;
    Links(View view, KeyView from, const char *field, const char *through, std::shared_ptr<const bigip_links> links)
        : view_(std::move(view)), from_(from), field_(field), through_(through), links_(std::move(links)) {}
    View view_;
    KeyView from_;
    const char *field_;
    const char *through_;
    std::shared_ptr<const bigip_links> links_;
};

/** The parts of an object, such as the members of a pool, in the order of the device: a range of the objects. */
template <typename Part>
class Parts {
public:
    using value_type = Part;
    using const_iterator = detail::IndexIterator<Parts>;

    std::size_t size() const noexcept { return parts_.size(); }
    bool empty() const noexcept { return parts_.empty(); }
    Part operator[](std::size_t index) const { return Part(view_, parts_[index]); }
    const_iterator begin() const noexcept { return const_iterator(this, 0); }
    const_iterator end() const noexcept { return const_iterator(this, size()); }
    /** The part of a full name, such as `/Common/web1:80`, or std::nullopt if the object does not have it. */
    std::optional<Part> find(std::string_view name) const {
        for (const auto &part : parts_) {
            if (part.key().name() == name) return Part(view_, part);
        }
        return std::nullopt;
    }
    /** The part of a full name. @throws not_found_error If the object does not have it. */
    Part at(std::string_view name) const {
        auto found = find(name);
        if (!found) detail::throw_not_found(view_.authority(), Part::kind, name);
        return *std::move(found);
    }

private:
    friend class Fields;
    Parts(View view, std::vector<Observation> parts) : view_(std::move(view)), parts_(std::move(parts)) {}
    View view_;
    std::vector<Observation> parts_;
};

/**
 * One nested block of an object, such as the `explicit-proxy` of an HTTP profile. It is false if the field is not set.
 * Test it before `*` or `->`.
 */
template <typename Type>
class Block {
public:
    explicit operator bool() const noexcept { return block_.has_value(); }
    /** The block. @throws std::bad_optional_access If the field is not set. */
    Type value() const { return Type(view_, block_.value()); }
    Type operator*() const { return value(); }
    detail::Arrow<Type> operator->() const { return detail::Arrow<Type>(value()); }

private:
    friend class Fields;
    Block(View view, std::optional<Observation> block) : view_(std::move(view)), block_(std::move(block)) {}
    View view_;
    std::optional<Observation> block_;
};

/** The nested blocks of a field whose blocks have no name, in the order of the device: a range of the blocks. */
template <typename Type>
class Blocks {
public:
    using value_type = Type;
    using const_iterator = detail::IndexIterator<Blocks>;

    std::size_t size() const noexcept { return blocks_.size(); }
    bool empty() const noexcept { return blocks_.empty(); }
    Type operator[](std::size_t index) const { return Type(view_, blocks_[index]); }
    const_iterator begin() const noexcept { return const_iterator(this, 0); }
    const_iterator end() const noexcept { return const_iterator(this, size()); }

private:
    friend class Fields;
    Blocks(View view, std::vector<Observation> blocks) : view_(std::move(view)), blocks_(std::move(blocks)) {}
    View view_;
    std::vector<Observation> blocks_;
};

/** An object with a link to another one. */
struct User {
    Object object; /**< The object, or the part of an object, that has the link. */
    std::string_view field; /**< Catalogue name of the field with the link. */
    /** The object, or the object that owns it if it is a part. */
    Object owner() const {
        Object owner = object;
        while (auto parent = owner.parent()) owner = *std::move(parent);
        return owner;
    }
};

/** The objects of a view with a link to one object: a range of User. */
class Users {
public:
    using value_type = User;
    using const_iterator = std::vector<User>::const_iterator;
    std::size_t size() const noexcept { return users_.size(); }
    bool empty() const noexcept { return users_.empty(); }
    const User &operator[](std::size_t index) const noexcept { return users_[index]; }
    const_iterator begin() const noexcept { return users_.begin(); }
    const_iterator end() const noexcept { return users_.end(); }
    /** False if the load did not read every kind that can have such a link: an empty range is then no proof. */
    bool complete() const noexcept { return bigip_links_complete(links_.get()); }

private:
    friend class Object;
    std::shared_ptr<const bigip_links> links_;
    std::vector<User> users_;
};

inline Users Object::used_by() const {
    bigip_links *links = nullptr;
    detail::control_call([&](bigip_error **error) {
        return bigip_view_users(detail::Handles::of(view_), detail::Handles::of(ref()), &links, error);
    });
    Users users;
    users.links_ = {links, bigip_links_free};
    for (std::size_t i = 0; i < bigip_links_count(links); ++i) {
        const auto *key = bigip_links_key_at(links, i);
        if (key) users.users_.push_back({Object(view_, detail::Handles::at(view_, key)), bigip_links_field_at(links, i)});
    }
    return users;
}

/** The rule for the monitors of a pool, a member or a node. */
class MonitorRule {
public:
    /** The rule of the owner: the pool for a member, and the default for a node. */
    static MonitorRule inherited() { return MonitorRule("default"); }
    /** Each monitor must succeed. */
    static MonitorRule all_of(const std::vector<Key> &monitors) { return MonitorRule(joined(monitors, " and ")); }
    /** At least this number of the monitors must succeed. */
    static MonitorRule at_least(std::size_t minimum, const std::vector<Key> &monitors) {
        return MonitorRule("min " + std::to_string(minimum) + " of { " + joined(monitors, " ") + " }");
    }
    /** The number of monitors that must succeed, or std::nullopt if each must. */
    std::optional<std::size_t> minimum() const { return parse_monitor_policy(text_).minimum; }
    /** True for the rule of the owner. */
    bool is_inherited() const noexcept { return text_ == "default"; }
    /** The monitors, for a rule from a view. std::nullopt for a rule that the program made. */
    const std::optional<Links<Object>> &monitors() const noexcept { return monitors_; }
    /** The rule in the syntax of the BIG-IP. */
    const std::string &text() const noexcept { return text_; }
    friend bool operator==(const MonitorRule &a, const MonitorRule &b) noexcept { return a.text_ == b.text_; }
    friend bool operator!=(const MonitorRule &a, const MonitorRule &b) noexcept { return !(a == b); }

private:
    friend class Fields;
    explicit MonitorRule(std::string text, std::optional<Links<Object>> monitors = std::nullopt)
        : text_(std::move(text)), monitors_(std::move(monitors)) {}
    static std::string joined(const std::vector<Key> &monitors, const char *separator) {
        std::string text;
        for (const auto &monitor : monitors) text += (text.empty() ? "" : separator) + std::string(monitor.name());
        return text;
    }
    std::string text_;
    std::optional<Links<Object>> monitors_;
};

/** A value that a database variable has and that its range does not permit. */
struct OutsideRange {
    std::string text; /**< The text of the device. */
    friend bool operator==(const OutsideRange &one, const OutsideRange &other) { return one.text == other.text; }
    friend bool operator!=(const OutsideRange &one, const OutsideRange &other) { return !(one == other); }
};

/**
 * The value of a database variable in its own type. It has std::monostate for no value, std::uint64_t only for a number
 * above the largest std::int64_t, and std::string for a word, for ports and for other text.
 */
using VariableValue =
    std::variant<std::monostate, bool, std::int64_t, std::uint64_t, Address, std::string, OutsideRange>;

/** The values that the device permits for a database variable. */
struct VariableRange {
    /** The types of a range. */
    enum class Type : bigip_variable_range_type {
        other = BIGIP_RANGE_OTHER, /**< A range that the library does not know. */
        words = BIGIP_RANGE_WORDS, /**< One of `words`. */
        integer = BIGIP_RANGE_INTEGER, /**< A whole number. */
        text = BIGIP_RANGE_TEXT, /**< Text. */
        address = BIGIP_RANGE_ADDRESS, /**< An address. */
        ports = BIGIP_RANGE_PORTS /**< Ports. */
    };
    /** A limit. It has std::uint64_t only for a number above the largest std::int64_t. */
    using Limit = std::variant<std::int64_t, std::uint64_t>;

    Type type; /**< Type. */
    std::vector<std::string> words; /**< The words, in the order of the device. */
    std::optional<Limit> min; /**< The smallest number, or number of characters of a text. */
    std::optional<Limit> max; /**< The largest number, or number of characters of a text. */
    std::string text; /**< The range as text, for a person. */
};

/** The readers of the generated functions. Their names end in `_`, which no name of a field does, except a keyword of C++. */
class Fields : public Object {
protected:
    using Object::Object;

    std::optional<std::string> text_(const char *field) const {
        const auto found = observation().field(field);
        if (found && found->state == FieldState::known && !found->value.is_null()) return detail::text_of(found->value);
        detail::control_call([&](bigip_error **error) {
            return bigip_view_check_field(detail::Handles::of(view()), detail::Handles::of(ref()), field, error);
        });
        return std::nullopt;
    }
    std::optional<std::int64_t> integer_(const char *field) const {
        return read_(field, [](const std::string &text) { return detail::integer_of(text); });
    }
    std::optional<NumberOrWord> number_(const char *field) const {
        return read_(field, [](const std::string &text) -> std::optional<NumberOrWord> {
            if (const auto number = detail::integer_of(text)) return *number;
            return text;
        });
    }
    std::optional<bool> flag_(const char *field) const {
        return read_(field, [](const std::string &text) -> std::optional<bool> {
            for (const char *word : {"true", "yes", "enabled", "enable", "1"}) {
                if (text == word) return true;
            }
            return false;
        });
    }
    template <typename Enum>
    std::optional<Word<Enum>> word_(const char *field) const {
        return read_(field, [](const std::string &text) { return std::optional(Word<Enum>(text)); });
    }
    template <typename Item>
    std::optional<std::vector<Item>> list_(const char *field) const {
        const auto text = text_(field);
        if (!text) return std::nullopt;
        std::vector<Item> items;
        const auto found = observation().field(field);
        if (const auto *list = found->value.get_if<List>()) {
            for (const auto &item : list->items) items.push_back(detail::Item<Item>::read(detail::text_of(item)));
        } else if (!text->empty() && *text != "none") {
            items.push_back(detail::Item<Item>::read(*text));
        }
        return items;
    }
    std::optional<Time> time_(const char *field) const {
        return read_(field, [](const std::string &text) -> std::optional<Time> {
            const auto seconds = detail::integer_of(text);
            if (!seconds) return std::nullopt;
            return Time(std::chrono::seconds(*seconds));
        });
    }
    std::optional<Address> address_(const char *field) const { return parse_(field, parse_address); }
    std::optional<Endpoint> endpoint_(const char *field) const { return parse_(field, parse_endpoint); }
    std::optional<Network> network_(const char *field) const { return parse_(field, parse_network); }
    std::optional<ProbeTarget> probe_target_(const char *field) const { return parse_(field, parse_probe_target); }

    template <typename Target>
    Link<Target> link_(const char *field) const {
        auto links = detail::field_links(view(), ref(), field, nullptr, nullptr);
        if (bigip_links_count(links.get()) == 0) return {};
        return Link<Target>(view(), std::move(links), 0);
    }
    template <typename Target>
    LinkOrWord<Target> link_or_word_(const char *field) const {
        if (auto link = link_<Target>(field)) return link;
        auto word = text_(field);
        if (!word || *word == "none") return {};
        return LinkOrWord<Target>(*std::move(word));
    }
    template <typename Target>
    Links<Target> links_(const char *field, const char *through = nullptr, const char *kind = nullptr) const {
        return Links<Target>(view(), ref(), field, through, detail::field_links(view(), ref(), field, through, kind));
    }
    std::optional<MonitorRule> monitors_(const char *field) const {
        auto text = text_(field);
        if (!text) return std::nullopt;
        return MonitorRule(*std::move(text), links_<Object>(field));
    }
    template <typename Part>
    Parts<Part> parts_(const char *field, const char *kind) const {
        detail::control_call([&](bigip_error **error) {
            return bigip_view_check_parts(detail::Handles::of(view()), detail::Handles::of(ref()), field, kind, error);
        });
        std::vector<Observation> parts;
        for (std::size_t i = 0; i < observation().part_count(); ++i) {
            const auto part = observation().part(i);
            if (part.key().kind() == kind) parts.push_back(part);
        }
        return Parts<Part>(view(), std::move(parts));
    }
    /** The nested blocks of a field, in the order of the device. */
    std::vector<Observation> blocks_in_(const char *field, const char *kind) const {
        detail::control_call([&](bigip_error **error) {
            return bigip_view_check_parts(detail::Handles::of(view()), detail::Handles::of(ref()), field, kind, error);
        });
        return observation().blocks(field);
    }
    template <typename Type>
    Block<Type> block_(const char *field, const char *kind) const {
        auto found = blocks_in_(field, kind);
        if (found.empty()) return Block<Type>(view(), std::nullopt);
        return Block<Type>(view(), std::move(found.front()));
    }
    template <typename Type>
    Blocks<Type> blocks_(const char *field, const char *kind) const {
        return Blocks<Type>(view(), blocks_in_(field, kind));
    }
    template <typename Type>
    Parts<Type> block_map_(const char *field, const char *kind) const {
        return Parts<Type>(view(), blocks_in_(field, kind));
    }
    bool is_pair_(const Object &key) const {
        bool pair = false;
        detail::control_call([&](bigip_error **error) {
            return bigip_view_is_pair(detail::Handles::of(view()), detail::Handles::of(ref()),
                                      detail::Handles::of(key.view()), detail::Handles::of(key.ref()), &pair, error);
        });
        return pair;
    }
    VariableValue variable_() const {
        const auto found = variable_of_(bigip_view_variable);
        return typed_(*bigip_variable_get(found.get()));
    }
    VariableValue variable_default_() const {
        const auto found = variable_of_(bigip_view_variable_default);
        return typed_(*bigip_variable_get(found.get()));
    }
    VariableRange variable_range_() const {
        const auto found = variable_of_(bigip_view_variable_range);
        const auto &range = *bigip_variable_permits(found.get());
        return {static_cast<VariableRange::Type>(range.type), {range.words, range.words + range.word_count},
                limit_(range.min), limit_(range.max), range.text};
    }
    std::optional<Endpoint> member_endpoint_() const {
        const auto address = observation().field("address");
        if (!address || address->state != FieldState::known) return pool_member_endpoint(name());
        return pool_member_endpoint(name(), detail::text_of(address->value));
    }

private:
    template <typename Call>
    std::shared_ptr<const bigip_variable> variable_of_(Call call) const {
        bigip_variable *found = nullptr;
        detail::control_call([&](bigip_error **error) {
            return call(detail::Handles::of(view()), detail::Handles::of(ref()), &found, error);
        });
        return {found, bigip_variable_free};
    }
    static VariableValue typed_(const bigip_variable_value &value) {
        switch (value.type) {
        case BIGIP_VARIABLE_UNSET: return std::monostate();
        case BIGIP_VARIABLE_FLAG: return value.flag;
        case BIGIP_VARIABLE_NUMBER: return value.number;
        case BIGIP_VARIABLE_LARGE_NUMBER: return value.large_number;
        case BIGIP_VARIABLE_ADDRESS: return parse_address(value.text);
        case BIGIP_VARIABLE_OUTSIDE: return OutsideRange{value.text};
        default: return std::string(value.text);
        }
    }
    static std::optional<VariableRange::Limit> limit_(const bigip_variable_value &value) {
        if (value.type == BIGIP_VARIABLE_NUMBER) return value.number;
        if (value.type == BIGIP_VARIABLE_LARGE_NUMBER) return value.large_number;
        return std::nullopt;
    }
    template <typename Read>
    auto read_(const char *field, Read read) const -> decltype(read(std::string())) {
        const auto text = text_(field);
        if (!text) return std::nullopt;
        auto found = read(*text);
        if (!found) detail::throw_not_recognised(ref(), field, *text + " does not fit the field");
        return found;
    }
    template <typename Type>
    std::optional<Type> parse_(const char *field, Type (*parse)(std::string_view)) const {
        return read_(field, [parse](const std::string &text) -> std::optional<Type> {
            try {
                return parse(text);
            } catch (const std::invalid_argument &) {
                return std::nullopt;
            }
        });
    }
};

/** The base of the class of one kind. */
template <typename Self>
class Typed : public Fields {
public:
    /** The name of an object of the kind. It needs no view, and the object does not have to exist. */
    static Ref<Self> named(std::string_view name) { return Ref<Self>(name); }

protected:
    Typed(View view, Observation observation) : Fields(std::move(view), observation) {
        if (ref().kind() != Self::kind) {
            ::bigip::detail::throw_argument("Expected " + std::string(Self::kind) + ", not " + std::string(ref().kind()));
        }
    }
};

/** What a field with a link to one kind takes: an object of the kind, its name, or a link to it. */
template <typename Kind>
class Named {
public:
    Named(const Kind &object) : name_(object.name()) {}
    Named(const Ref<Kind> &name) : name_(name.name()) {}
    Named(const Link<Kind> &link) : name_(link.name()) {}
    /** The full name. */
    const std::string &name() const noexcept { return name_; }

private:
    std::string name_;
};

/** The changes to one object, or to one part of it, in a Transaction. Each call changes the draft. */
class Edit {
public:
    /** The key of the object, or of the object that has the part. */
    KeyView ref() const noexcept { return key_; }

protected:
    Edit(Transaction &transaction, Key key, std::string_view kind, std::vector<std::string> path)
        : transaction_(&transaction), key_(std::move(key)), path_(std::move(path)) {
        if (path_.empty() && key_.kind() != kind) {
            ::bigip::detail::throw_argument("Expected " + std::string(kind) + ", not " + std::string(key_.kind()));
        }
    }

    // The helpers of the generated functions.

    void assign_(const char *field, const Value &value) { transaction_->set(key_, path(field), value); }
    void unset_(const char *field) { transaction_->clear(key_, path(field)); }
    void secret_(const char *field, const SecretToken &token) { transaction_->secret(key_, path(field), token); }
    void number_(const char *field, const NumberOrWord &value) {
        std::visit([&](const auto &item) { assign_(field, Value(item)); }, value);
    }
    void time_(const char *field, Time value) {
        assign_(field, std::chrono::duration_cast<std::chrono::seconds>(value.time_since_epoch()).count());
    }
    template <typename Enum>
    void word_(const char *field, const Word<Enum> &word) {
        if (!word.known()) detail::throw_not_recognised(key_, field, word.text() + " is not a word of the field");
        assign_(field, word.text());
    }
    template <typename Item>
    void list_(const char *field, const std::vector<Item> &values) {
        List list;
        for (const auto &value : values) list.items.push_back(detail::Item<Item>::value(value));
        assign_(field, std::move(list));
    }
    template <typename Enum>
    void words_(const char *field, const std::vector<Word<Enum>> &words) {
        for (const auto &word : words) {
            if (!word.known()) detail::throw_not_recognised(key_, field, word.text() + " is not a word of the field");
        }
        list_(field, words);
    }
    template <typename Kind>
    void links_(const char *field, const std::vector<Named<Kind>> &targets) {
        List list;
        for (const auto &target : targets) list.items.emplace_back(target.name());
        assign_(field, std::move(list));
    }
    void target_(const char *field, const Key &target, std::initializer_list<std::string_view> kinds) {
        permit(field, target, kinds);
        assign_(field, target.name());
    }
    void targets_(const char *field, const std::vector<Key> &targets, std::initializer_list<std::string_view> kinds) {
        List list;
        for (const auto &target : targets) {
            permit(field, target, kinds);
            list.items.emplace_back(target.name());
        }
        assign_(field, std::move(list));
    }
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
    void permit(const char *field, const Key &target, std::initializer_list<std::string_view> kinds) const {
        std::string permitted;
        for (const auto kind : kinds) {
            if (kind == target.kind()) return;
            permitted += (permitted.empty() ? "" : " or ") + std::string(kind);
        }
        if (permitted.empty()) return;
        detail::throw_not_recognised(key_, field, "it takes " + permitted + ", not " + std::string(target.kind()));
    }

    Transaction *transaction_;
    Key key_;
    std::vector<std::string> path_;
};

/** The edits of the parts of an object, by name. A member of a pool without a partition is in the partition of the pool. */
template <typename Part>
class PartsEdit {
public:
    /** The edit of the part of a name. */
    Part operator[](std::string_view name) const {
        auto path = path_;
        path.emplace_back(field_);
        path.push_back(full(name));
        return Part(*transaction_, key_, std::move(path));
    }
    /** Removes a part, and leaves the others. */
    void remove(std::string_view name) const { transaction_->remove(key_.part(Part::kind, full(name))); }

private:
    friend class Edit;
    PartsEdit(Transaction &transaction, Key key, std::vector<std::string> path, std::string field)
        : transaction_(&transaction), key_(std::move(key)), path_(std::move(path)), field_(std::move(field)) {}
    std::string full(std::string_view name) const {
        if (Part::kind != "ltm/pool/members" || ::bigip::detail::starts_with(name, "/")) return std::string(name);
        const auto pool = key_.name();
        const auto end = pool.find('/', 1);
        const auto partition = pool.substr(0, 1) == "/" && end != std::string_view::npos ? pool.substr(0, end) : "/Common";
        return std::string(partition) + "/" + std::string(name);
    }
    Transaction *transaction_;
    Key key_;
    std::vector<std::string> path_;
    std::string field_;
};

}

namespace bigip {

template <typename Kind>
std::optional<Kind> View::find(std::string_view name) const {
    const Key key(Kind::kind, name);
    if (const auto found = find(KeyView(key)); found && found->presence() != Presence::absent) return Kind(*this, *found);
    const auto kind = detail::c_text(Kind::kind);
    const auto text = detail::c_text(name);
    detail::control_call([&](bigip_error **error) {
        return bigip_view_check_object(view_.get(), kind.c_str(), name.empty() ? nullptr : text.c_str(), error);
    });
    return std::nullopt;
}

template <typename Kind>
Kind View::at(std::string_view name) const {
    auto found = find<Kind>(name);
    if (!found) model::detail::throw_not_found(authority(), Kind::kind, name);
    return *std::move(found);
}

template <typename Kind>
Kind View::at(const model::Ref<Kind> &name) const { return at<Kind>(name.name()); }

template <typename Kind>
std::vector<Kind> View::all() const {
    const std::string kind(Kind::kind);
    detail::control_call([&](bigip_error **error) { return bigip_view_check_kind(view_.get(), kind.c_str(), error); });
    std::vector<Kind> objects;
    for (const auto &found : *this) {
        if (found.key().kind() == kind && found.presence() != Presence::absent) objects.push_back(Kind(*this, found));
    }
    return objects;
}

inline std::vector<model::Object> View::objects() const {
    std::vector<model::Object> objects;
    for (const auto &found : *this) {
        if (found.presence() != Presence::absent) objects.emplace_back(*this, found);
    }
    return objects;
}

template <typename Kind>
typename Kind::Edit Transaction::edit(const Kind &object) { return typename Kind::Edit(*this, object); }

template <typename Kind>
typename Kind::Edit Transaction::edit(const model::Ref<Kind> &name) { return typename Kind::Edit(*this, name); }

template <typename Kind>
typename Kind::Edit Transaction::edit(std::string_view name) { return edit(model::Ref<Kind>(name)); }

template <typename Kind>
typename Kind::Edit Transaction::add(const model::Ref<Kind> &name) {
    add(name, std::vector<FieldValue>());
    return edit(name);
}

template <typename Kind>
typename Kind::Edit Transaction::add(std::string_view name) { return add(model::Ref<Kind>(name)); }

}

#endif

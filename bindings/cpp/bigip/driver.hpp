// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_DRIVER_HPP
#define TCL_LSP_BIGIP_BINDING_DRIVER_HPP

#include "control.hpp"
#include "../../c/bigip/driver.h"

#include <chrono>
#include <cstddef>
#include <cstdint>
#include <exception>
#include <functional>
#include <initializer_list>
#include <list>
#include <map>
#include <memory>
#include <optional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <variant>
#include <vector>

/**
 * @file
 * Driver layer: raw iControl REST requests, tmsh, and the applications of the Declarative API. A
 * write through a driver has no preview and no journal.
 */

namespace bigip {

/** HTTP method for a route. Only methods that read are available. */
enum class RestMethod : std::uint32_t {
    get = BIGIP_REST_GET, head = BIGIP_REST_HEAD, options = BIGIP_REST_OPTIONS
};

/** HTTP reply from a device. It does not depend on its driver. */
class RestResponse {
public:
    /** Returns the HTTP status. An error status is also a response. */
    std::uint16_t status() const { return bigip_rest_response_status(response_.get()); }

    /** Returns the original bytes of the body. */
    std::vector<std::uint8_t> body() const {
        const auto bytes = bigip_rest_response_body(response_.get());
        if (!bytes.length) return {};
        return {bytes.data, bytes.data + bytes.length};
    }

    /** Returns the headers. A name can occur more than once. */
    std::vector<std::pair<std::string, std::string>> headers() const {
        std::vector<std::pair<std::string, std::string>> entries;
        const auto count = bigip_rest_response_header_count(response_.get());
        entries.reserve(count);
        for (std::size_t i = 0; i < count; ++i) {
            bigip_rest_header header{};
            if (bigip_rest_response_header(response_.get(), i, &header)) {
                entries.emplace_back(text(header.name), text(header.value));
            }
        }
        return entries;
    }

private:
    friend class Driver;
    std::unique_ptr<const bigip_rest_response, decltype(&bigip_rest_response_free)> response_;

    explicit RestResponse(const bigip_rest_response *response) : response_(response, bigip_rest_response_free) {}

    static std::string text(bigip_bytes bytes) {
        return bytes.length ? std::string(reinterpret_cast<const char *>(bytes.data), bytes.length) : std::string{};
    }
};

/** A bounded projection of one concrete REST collection in one partition. */
struct InventoryRequest {
    std::string_view authority;
    std::string_view kind;
    std::string_view partition;
    std::vector<std::string_view> fields; /**< Empty requests identity and generation only. */
    std::size_t page_size = 100; /**< Positive row limit per REST exchange, up to 500. */
    std::size_t max_rows = 1000; /**< Positive total row budget. */
};

/** A projected read tied to one running member. The observations are for discovery. */
class RestInventory {
public:
    std::string_view authority() const { return bigip_rest_inventory_authority(inventory_.get()); }
    std::string_view member() const { return bigip_rest_inventory_member(inventory_.get()); }
    std::string_view version() const { return bigip_rest_inventory_version(inventory_.get()); }
    std::string_view build() const { return bigip_rest_inventory_build(inventory_.get()); }
    /** Capture time in milliseconds since the Unix epoch. */
    std::uint64_t read_at_ms() const { return bigip_rest_inventory_read_at_ms(inventory_.get()); }
    std::size_t size() const { return bigip_rest_inventory_count(inventory_.get()); }
    /** Lends one observation. @throws std::out_of_range If the index is outside the result. */
    Observation at(std::size_t index) const {
        const auto *row = bigip_rest_inventory_at(inventory_.get(), index);
        if (!row) throw std::out_of_range("Inventory observation index out of range");
        return Observation(row, nullptr);
    }

private:
    friend class Driver;
    friend class InventorySnapshot;
    friend class InventorySet;
    std::unique_ptr<const bigip_rest_inventory, decltype(&bigip_rest_inventory_free)> inventory_;

    explicit RestInventory(decltype(inventory_) inventory) : inventory_(std::move(inventory)) {}
};

/** A local query over a pinned inventory snapshot. */
struct InventoryQuery {
    std::string_view kind;
    std::optional<std::string_view> partition = std::nullopt;
    /** No selection keeps observed fields. An empty selection keeps identity and provenance. */
    std::optional<std::vector<std::string_view>> fields = std::nullopt;
};

/** Predicates over the evidence in a pinned inventory revision. */
struct InventorySearchQuery {
    struct Name {
        std::string_view text;
        std::uint8_t max_edits = 0;
    };

    struct TextContains { std::string_view text; };
    struct OpaqueContains { std::string_view text; };
    struct Null {};
    struct Unset {};

    struct Field {
        std::string_view name;
        std::variant<Value, TextContains, OpaqueContains, Null, Unset> test;
    };

    struct AnyDomain {};
    struct UnqualifiedDomain {};
    struct Address {
        std::string_view ip;
        std::optional<std::string_view> field = std::nullopt;
        /** An integer selects that explicit domain, including zero. */
        std::variant<AnyDomain, UnqualifiedDomain, std::uint32_t> domain = AnyDomain{};
    };

    /** Every criterion must match. */
    std::vector<std::variant<Name, Field, Address>> criteria;
    std::optional<std::string_view> kind = std::nullopt;
    std::optional<std::string_view> partition = std::nullopt;
    std::optional<std::vector<std::string_view>> fields = std::nullopt;
};

namespace detail {
class InventorySearchInput {
public:
    explicit InventorySearchInput(const InventorySearchQuery &query) {
        criteria_.reserve(query.criteria.size());
        for (const auto &criterion : query.criteria)
            criteria_.push_back(std::visit([&](const auto &entry) { return encode(entry); }, criterion));
        input_ = {optional_text(query.kind), optional_text(query.partition), criteria_.data(), criteria_.size(),
                  query.fields ? storage_.texts(*query.fields) : nullptr,
                  query.fields ? query.fields->size() : 0, query.fields.has_value()};
    }

    const bigip_inventory_search_query *get() const { return &input_; }

private:
    NativeValues storage_;
    std::deque<bigip_data> expected_;
    std::vector<bigip_inventory_criterion> criteria_;
    bigip_inventory_search_query input_{};

    const char *optional_text(std::optional<std::string_view> text) {
        return text ? storage_.text(*text) : nullptr;
    }

    bigip_inventory_criterion encode(const InventorySearchQuery::Name &name) {
        bigip_inventory_criterion result{};
        result.type = BIGIP_INVENTORY_NAME;
        result.text = storage_.text(name.text);
        result.max_edits = name.max_edits;
        return result;
    }

    bigip_inventory_criterion encode(const InventorySearchQuery::Field &field) {
        using Search = InventorySearchQuery;
        bigip_inventory_criterion result{};
        result.field = storage_.text(field.name);
        std::visit([&](const auto &test) {
            using Test = std::decay_t<decltype(test)>;
            if constexpr (std::is_same_v<Test, Value>) {
                result.type = BIGIP_INVENTORY_FIELD_EQUALS;
                expected_.push_back(storage_.add(test));
                result.value = &expected_.back();
            } else if constexpr (std::is_same_v<Test, Search::TextContains> ||
                                 std::is_same_v<Test, Search::OpaqueContains>) {
                result.type = std::is_same_v<Test, Search::TextContains>
                    ? BIGIP_INVENTORY_FIELD_TEXT_CONTAINS : BIGIP_INVENTORY_FIELD_OPAQUE_CONTAINS;
                result.text = storage_.text(test.text);
            } else {
                result.type = std::is_same_v<Test, Search::Null>
                    ? BIGIP_INVENTORY_FIELD_NULL : BIGIP_INVENTORY_FIELD_UNSET;
            }
        }, field.test);
        return result;
    }

    bigip_inventory_criterion encode(const InventorySearchQuery::Address &address) {
        bigip_inventory_criterion result{};
        result.type = BIGIP_INVENTORY_ADDRESS;
        result.field = optional_text(address.field);
        result.text = storage_.text(address.ip);
        if (const auto *domain = std::get_if<std::uint32_t>(&address.domain)) {
            result.domain = BIGIP_INVENTORY_EXACT_DOMAIN;
            result.route_domain = *domain;
        } else if (std::holds_alternative<InventorySearchQuery::UnqualifiedDomain>(address.domain)) {
            result.domain = BIGIP_INVENTORY_UNQUALIFIED_DOMAIN;
        } else {
            result.domain = BIGIP_INVENTORY_ANY_DOMAIN;
        }
        return result;
    }
};
} // namespace detail

/** A reusable position in one inventory scan. */
class InventoryCursor {
private:
    friend class InventoryPage;
    friend class InventoryScan;
    std::unique_ptr<const bigip_inventory_cursor, decltype(&bigip_inventory_cursor_free)> cursor_;

    explicit InventoryCursor(const bigip_inventory_cursor *cursor)
        : cursor_(cursor, bigip_inventory_cursor_free) {}
};

/** A bounded batch of observations, independent of the original scan. */
class InventoryPage {
public:
    std::size_t size() const { return bigip_inventory_page_count(page_.get()); }

    /** Lends one observation. @throws std::out_of_range If the index is outside the page. */
    Observation at(std::size_t index) const {
        const auto *row = bigip_inventory_page_at(page_.get(), index);
        if (!row) throw std::out_of_range("Inventory page index out of range");
        return Observation(row, nullptr);
    }

    /** An owning cursor, or no cursor when the scan has no further rows. */
    std::optional<InventoryCursor> next() const {
        const auto *cursor = bigip_inventory_page_next(page_.get());
        if (!cursor) return std::nullopt;
        return InventoryCursor(bigip_inventory_cursor_copy(cursor));
    }

private:
    friend class InventoryScan;
    std::unique_ptr<const bigip_inventory_page, decltype(&bigip_inventory_page_free)> page_;

    explicit InventoryPage(decltype(page_) page) : page_(std::move(page)) {}
};

/** An indexed query that shares the snapshot's evidence. */
class InventoryScan {
public:
    /** True when the source proved coverage of this query's collection. */
    bool has_coverage() const { return bigip_inventory_scan_has_coverage(scan_.get()); }

    /** The two scans use the same pinned revision. Cursors stay bound to one scan. */
    bool shares_revision(const InventoryScan &other) const {
        return bigip_inventory_scans_share_revision(scan_.get(), other.scan_.get());
    }

    /** Read a page, starting at the beginning when after is null. No I/O. */
    InventoryPage page(std::size_t limit, const InventoryCursor *after = nullptr,
                       const Call *call = nullptr) const {
        return InventoryPage(detail::Raw::get<bigip_inventory_page, bigip_inventory_page_free>(
            {nullptr, call}, [&](auto *, auto *budget, auto **result, auto **error) {
                return bigip_inventory_scan_page(scan_.get(), limit, after ? after->cursor_.get() : nullptr,
                                                 budget, result, error);
            }));
    }

private:
    friend class InventorySnapshot;
    std::unique_ptr<const bigip_inventory_scan, decltype(&bigip_inventory_scan_free)> scan_;

    explicit InventoryScan(decltype(scan_) scan) : scan_(std::move(scan)) {}
};

/** An immutable discovery view across projected REST captures. */
class InventorySnapshot {
public:
    enum class LinkState {
        resolved = BIGIP_INVENTORY_LINK_RESOLVED,
        not_configured = BIGIP_INVENTORY_LINK_NOT_CONFIGURED,
        not_found = BIGIP_INVENTORY_LINK_NOT_FOUND,
        not_loaded = BIGIP_INVENTORY_LINK_NOT_LOADED,
    };

    struct Link {
        LinkState state;
        std::optional<Observation> target; /**< Borrows the snapshot. */
    };

    /** Use one authority and one physical member/build. The result can outlive every capture. */
    static InventorySnapshot from(const std::vector<std::reference_wrapper<const RestInventory>> &captures,
                                  const Call *call = nullptr) {
        std::vector<const bigip_rest_inventory *> inputs;
        inputs.reserve(captures.size());
        for (const RestInventory &capture : captures) inputs.push_back(capture.inventory_.get());
        return InventorySnapshot(detail::Raw::get<bigip_inventory_snapshot, bigip_inventory_snapshot_free>(
            {nullptr, call}, [&](auto *, auto *budget, auto **result, auto **error) {
                return bigip_inventory_snapshot_new(inputs.data(), inputs.size(), budget, result, error);
            }));
    }

    /** The view shares ownership of the snapshot. */
    View view() const {
        return detail::Handles::view(
            std::shared_ptr<const bigip_view>(snapshot_, bigip_inventory_snapshot_view(snapshot_.get())));
    }

    /** Index the query locally. The returned scan can outlive the snapshot. */
    InventoryScan scan(const InventoryQuery &query, const Call *call = nullptr) const {
        detail::NativeValues values;
        const bigip_inventory_query input{
            values.text(query.kind), query.partition ? values.text(*query.partition) : nullptr,
            query.fields ? values.texts(*query.fields) : nullptr,
            query.fields ? query.fields->size() : 0, query.fields.has_value()};
        return InventoryScan(detail::Raw::get<bigip_inventory_scan, bigip_inventory_scan_free>(
            {nullptr, call}, [&](auto *, auto *budget, auto **result, auto **error) {
                return bigip_inventory_snapshot_scan(snapshot_.get(), &input, budget, result, error);
            }));
    }

    /** Search the original revision locally. The returned scan can outlive the snapshot. */
    InventoryScan search(const InventorySearchQuery &query, const Call *call = nullptr) const {
        detail::InventorySearchInput input(query);
        return InventoryScan(detail::Raw::get<bigip_inventory_scan, bigip_inventory_scan_free>(
            {nullptr, call}, [&](auto *, auto *budget, auto **result, auto **error) {
                return bigip_inventory_snapshot_search(snapshot_.get(), input.get(), budget, result, error);
            }));
    }

    /** Follow a direct catalogue field in the same snapshot. No I/O. */
    Link link(KeyView source, std::string_view field) const {
        const auto name = detail::c_text(field);
        const bigip_observation *target = nullptr;
        bigip_inventory_link state = BIGIP_INVENTORY_LINK_NOT_LOADED;
        detail::control_call([&](auto **error) {
            return bigip_inventory_snapshot_link(
                snapshot_.get(), detail::Handles::of(source), name.c_str(), &target, &state, error);
        });
        return {static_cast<LinkState>(state), target
            ? std::optional<Observation>(Observation(target, bigip_inventory_snapshot_view(snapshot_.get())))
            : std::nullopt};
    }

private:
    friend class InventorySet;
    std::shared_ptr<const bigip_inventory_snapshot> snapshot_;

    explicit InventorySnapshot(
        std::unique_ptr<const bigip_inventory_snapshot, decltype(&bigip_inventory_snapshot_free)> snapshot)
        : snapshot_(std::move(snapshot)) {}
};

/** One exact collection in an inventory plan. */
struct InventoryScope {
    std::string_view kind;
    std::string_view partition;
};

/** Owns a fixed inventory plan and the REST connection used to capture it. */
class InventorySet {
public:
    /** Refreshes the selected scopes, keeping the previous revision on failure. */
    void refresh(const std::vector<InventoryScope> &scopes, const Call &call = Call::none()) {
        detail::NativeValues values;
        std::vector<bigip_inventory_scope> inputs;
        inputs.reserve(scopes.size());
        for (const auto &scope : scopes) {
            inputs.push_back({values.text(scope.kind), values.text(scope.partition)});
        }
        detail::control_call([&](auto **error) {
            return bigip_inventory_set_refresh(set_.get(), inputs.data(), inputs.size(), call.native(), error);
        });
    }

    /** Returns the current immutable view for scans and links without device I/O. */
    InventorySnapshot snapshot(const Call &call = Call::none()) const {
        return InventorySnapshot(detail::Raw::get<bigip_inventory_snapshot, bigip_inventory_snapshot_free>(
            {}, [&](auto *, auto *, auto **result, auto **error) {
                return bigip_inventory_set_snapshot(set_.get(), call.native(), result, error);
            }));
    }

    /** Returns the captured rows and source timestamp for a single collection. */
    RestInventory projection(const InventoryScope &scope) const {
        detail::NativeValues values;
        const bigip_inventory_scope input{values.text(scope.kind), values.text(scope.partition)};
        return RestInventory(detail::Raw::get<bigip_rest_inventory, bigip_rest_inventory_free>(
            {}, [&](auto *, auto *, auto **result, auto **error) {
                return bigip_inventory_set_projection(set_.get(), &input, result, error);
            }));
    }

private:
    friend class Driver;
    std::unique_ptr<const bigip_inventory_set, decltype(&bigip_inventory_set_free)> set_;
    explicit InventorySet(decltype(set_) set) : set_(std::move(set)) {}
};

namespace detail {
inline bigip_rest_inventory_request inventory_input(NativeValues &values, const InventoryRequest &request) {
    return {values.text(request.authority), values.text(request.kind), values.text(request.partition),
            values.texts(request.fields), request.fields.size(), request.page_size, request.max_rows};
}
}

inline InventorySet Driver::inventory_set(const std::vector<InventoryRequest> &requests,
                                          const RequestOptions &options) const {
    detail::NativeValues values;
    std::vector<bigip_rest_inventory_request> inputs;
    inputs.reserve(requests.size());
    for (const auto &request : requests) inputs.push_back(detail::inventory_input(values, request));
    return InventorySet(detail::Raw::get<bigip_inventory_set, bigip_inventory_set_free>(
        options, [&](auto *providers, auto *call, auto **result, auto **error) {
            return bigip_driver_inventory_set(driver_.get(), providers, inputs.data(), inputs.size(), call, result, error);
        }));
}

inline RestInventory Driver::inventory(const InventoryRequest &request, const RequestOptions &options) const {
    detail::NativeValues values;
    const auto input = detail::inventory_input(values, request);
    return RestInventory(detail::Raw::get<bigip_rest_inventory, bigip_rest_inventory_free>(
        options, [&](auto *providers, auto *call, auto **result, auto **error) {
            return bigip_driver_inventory_rest(driver_.get(), providers, &input, call, result, error);
        }));
}

namespace detail {
template <typename Parameters, typename Query, typename Use>
auto with_rest_request(std::string_view route,
    const Parameters& parameters, const Query& query,
    std::uint32_t method, Use use) {
    const auto path = detail::managed_string(route);
    std::vector<std::string> arguments;
    for (const auto& param : parameters) arguments.push_back(detail::managed_string(param));
    std::vector<const char *> pointers;
    for (const auto &argument : arguments) pointers.push_back(argument.c_str());
    std::vector<std::pair<std::string, std::string>> pairs;
    for (const auto &[name, value] : query) pairs.emplace_back(detail::managed_string(name), detail::managed_string(value));
    std::vector<bigip_rest_query> request_query;
    for (const auto &[name, value] : pairs) request_query.push_back({name.c_str(), value.c_str()});
    const bigip_rest_request request{path.c_str(), pointers.data(), pointers.size(),
        request_query.data(), request_query.size(), method};
    return use(request);
}

template <typename Parameters>
std::string bind_rest_target(std::string_view route, const Parameters& parameters,
    std::initializer_list<std::pair<std::string_view, std::string_view>> query) {
    return with_rest_request(route, parameters, query, 0,
        [](const bigip_rest_request &request) {
            char *message = nullptr;
            const std::unique_ptr<char, decltype(&bigip_parse_error_free)> target(
                bigip_rest_request_target(&request, &message), bigip_parse_error_free);
            const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
            if (!target) throw std::invalid_argument(error ? error.get() : "Cannot bind BIG-IP REST route");
            return std::string(target.get());
        });
}
}

/**
 * Returns the encoded path and query of a v21 route. It does not connect to a device. A route that
 * is not valid throws std::invalid_argument. See @ref cpp_rest_target_example.
 */
inline std::string rest_request_target(std::string_view route,
    std::initializer_list<std::string_view> parameters = {},
    std::initializer_list<std::pair<std::string_view, std::string_view>> query = {}) {
    return detail::bind_rest_target(route, parameters, query);
}

/**
 * Returns the encoded path and query of a v21 route, with parameters from a vector. See
 * @ref cpp_rest_target_example.
 */
template <typename Parameter>
std::string rest_request_target(std::string_view route,
    const std::vector<Parameter>& parameters,
    std::initializer_list<std::pair<std::string_view, std::string_view>> query = {}) {
    return detail::bind_rest_target(route, parameters, query);
}

namespace detail {
template <typename Parameters, typename Query>
auto inspect_rest(const bigip_driver *driver, RestMethod method, std::string_view route, const Parameters &parameters,
                  const Query &query, const RequestOptions &options) {
    return with_rest_request(route, parameters, query, static_cast<std::uint32_t>(method),
        [&](const bigip_rest_request &request) {
            return Raw::get<bigip_rest_response, bigip_rest_response_free>(
                options, [&](auto *providers, auto *call, auto **result, auto **error) {
                    return bigip_driver_inspect_rest(driver, providers, &request, call, result, error);
                });
        });
}
}

inline RestResponse Driver::inspect(RestMethod method, std::string_view route,
    std::initializer_list<std::string_view> parameters,
    std::initializer_list<std::pair<std::string_view, std::string_view>> query, const RequestOptions &options) const {
    return RestResponse(detail::inspect_rest(driver_.get(), method, route, parameters, query, options).release());
}

template <typename Parameter, typename Query>
RestResponse Driver::inspect(RestMethod method, std::string_view route, const std::vector<Parameter> &parameters,
    const Query &query, const RequestOptions &options) const {
    return RestResponse(detail::inspect_rest(driver_.get(), method, route, parameters, query, options).release());
}

/**
 * One object of an application. The properties are a JSON object with the `name` of the object,
 * or its path below the application, and its other REST properties. A field for a secret, such
 * as `password`, contains a token such as `{"secret": "name"}` and not a value.
 */
struct Resource {
    std::string kind; /**< REST kind, such as `tm:ltm:pool`. */
    std::string properties; /**< JSON object. */
    std::optional<std::string> settings = std::nullopt; /**< JSON object with `fromData` or `serviceDiscovery`. */
};

/** All the objects of one application of the Declarative API. */
struct Declaration {
    std::string application; /**< Path of the application, such as `/Common/shop`. */
    std::vector<Resource> resources; /**< Objects. A new application needs at least one. */
    std::optional<std::string> settings = std::nullopt; /**< JSON object with other fields of the application. */
};

/** Request that a plan makes. */
enum class DeclaredAction : std::uint32_t {
    create = BIGIP_DECLARED_CREATE, /**< Makes the application. */
    replace = BIGIP_DECLARED_REPLACE, /**< Replaces all the objects of the application. */
    remove = BIGIP_DECLARED_DELETE, /**< Deletes the application and its objects. */
    unchanged = BIGIP_DECLARED_UNCHANGED /**< Sends no request. */
};

/** What a plan does to one object. */
enum class ResourceAction : std::uint32_t {
    add = BIGIP_DECLARED_ADD, /**< Makes the object. */
    update = BIGIP_DECLARED_UPDATE, /**< Changes some properties. */
    remove = BIGIP_DECLARED_REMOVE, /**< Deletes the object. */
    keep = BIGIP_DECLARED_KEEP /**< Changes nothing. */
};

/** Why a plan cannot run now. */
enum class BlockerReason : std::uint32_t {
    other = 0, /**< Another reason. See the message. */
    unqualified = BIGIP_DECLARED_UNQUALIFIED, /**< No test has proved a write on this device and build. */
    exists = BIGIP_DECLARED_EXISTS, /**< The plan creates an application that exists. */
    absent = BIGIP_DECLARED_ABSENT, /**< The plan changes an application that does not exist. */
    missing_partition = BIGIP_DECLARED_MISSING_PARTITION, /**< The device would make the partition and keep it. */
    missing_resource = BIGIP_DECLARED_MISSING_RESOURCE, /**< The application lacks a previous object. */
    secret = BIGIP_DECLARED_SECRET, /**< An object uses a secret, and the driver cannot get its value. */
    other_writers = BIGIP_DECLARED_OTHER_WRITERS /**< The caller did not set `only_writer`. */
};

/** Why a read did not confirm a declared property. */
enum class Doubt : std::uint32_t {
    not_reported = BIGIP_DECLARED_NOT_REPORTED, /**< Not in the read. The device ignores an unknown property. */
    different = BIGIP_DECLARED_DIFFERENT, /**< The read has a different value. */
    additional = BIGIP_DECLARED_ADDITIONAL, /**< The read also has other entries. */
    kept = BIGIP_DECLARED_KEPT /**< The replacement omits it, and the read has the previous value. */
};

/** Kind and name of an object in an application. */
struct DeclaredMember {
    std::string kind; /**< REST kind. */
    std::string name; /**< Name, or the path below the application. */
};

/** What a plan does to one object. */
struct DeclaredChange {
    DeclaredMember resource; /**< Object. */
    ResourceAction action; /**< What the plan does. */
    std::vector<std::string> properties; /**< Properties that an update changes. */
};

/** Why a declaration or a plan is not valid. */
enum class DeclarationReason : std::uint32_t {
    other = 0, /**< Another reason, such as JSON that is not valid. See the message. */
    path = BIGIP_DECLARATION_PATH, /**< Not a path of an application. */
    kind = BIGIP_DECLARATION_KIND, /**< Not a REST kind of a resource. */
    response_kind = BIGIP_DECLARATION_RESPONSE_KIND, /**< A kind from a response. The field `declared` corrects it. */
    properties = BIGIP_DECLARATION_PROPERTIES, /**< The properties are not an object. */
    name = BIGIP_DECLARATION_NAME, /**< The name is absent or has a path. */
    read_only = BIGIP_DECLARATION_READ_ONLY, /**< Only the device sets the property. */
    partition = BIGIP_DECLARATION_PARTITION, /**< A resource has another partition. */
    secret = BIGIP_DECLARATION_SECRET, /**< A field for a secret has a value and not a token. */
    duplicate = BIGIP_DECLARATION_DUPLICATE, /**< Two resources have the same kind and name. */
    setting = BIGIP_DECLARATION_SETTING, /**< A setting replaces a field of the declaration. */
    no_declaration = BIGIP_DECLARATION_NO_DECLARATION, /**< The plan has no declaration. */
    applications = BIGIP_DECLARATION_APPLICATIONS, /**< The declarations are for different applications. */
    settings = BIGIP_DECLARATION_SETTINGS, /**< The declarations have different settings. */
    no_resources = BIGIP_DECLARATION_NO_RESOURCES /**< The plan creates an application without resources. */
};

/** Declaration or plan that is not valid. */
class DeclarationError : public std::invalid_argument {
public:
    /** Makes an error from a message, a reason and its fields. */
    DeclarationError(const char *message, DeclarationReason reason, std::map<std::string, std::string> fields)
        : std::invalid_argument(message), reason_(reason), fields_(std::move(fields)) {}
    /** Returns the reason. */
    DeclarationReason reason() const noexcept { return reason_; }
    /** Returns the values that the reason refers to, such as `kind`, `name` and `property`. They never have a secret. */
    const std::map<std::string, std::string> &fields() const noexcept { return fields_; }

private:
    DeclarationReason reason_;
    std::map<std::string, std::string> fields_;
};

/** What a failed change did to the application. */
enum class DeclaredOutcome : std::uint32_t {
    blocked = BIGIP_DECLARED_BLOCKED, /**< Something prevented the plan, and no request was sent. */
    refused = BIGIP_DECLARED_REFUSED, /**< The device refused it, and a read shows the same application. */
    uncertain = BIGIP_DECLARED_UNCERTAIN, /**< The application possibly changed. Read it before you continue. */
    not_sent = BIGIP_DECLARED_NOT_SENT /**< The connection or a read failed before the change. */
};

/** How far the request of a change came. */
enum class Delivery : std::uint32_t {
    not_sent = BIGIP_DELIVERY_NOT_SENT, /**< The device did not get the request. */
    maybe_delivered = BIGIP_DELIVERY_MAYBE_DELIVERED, /**< The device possibly got the request. */
    answered = BIGIP_DELIVERY_ANSWERED /**< The device answered. */
};

/** What goes wrong in a rehearsal. */
enum class DeclaredFault : std::uint32_t {
    none = BIGIP_DECLARED_NO_FAULT, /**< Nothing. */
    refuse = BIGIP_DECLARED_REFUSE, /**< The device refuses the change. */
    lose_response = BIGIP_DECLARED_LOSE_RESPONSE /**< The device makes the change, and its response is lost. */
};

namespace detail {
using DeclaredFailure = std::unique_ptr<const bigip_declared_failure, decltype(&bigip_declared_failure_free)>;

/** Throws the error of a declaration or a plan. */
[[noreturn]] inline void refuse_declaration(const char *message, const bigip_declared_failure *failure) {
    std::map<std::string, std::string> fields;
    bigip_declared_failure_view view{};
    bigip_declared_failure_info(failure, &view);
    bigip_declared_field field{};
    for (std::size_t i = 0; bigip_declared_failure_field(failure, i, &field); ++i) {
        fields.emplace(read_text(field.name), read_text(field.value));
    }
    throw DeclarationError(message ? message : "The BIG-IP declaration is not valid",
                           static_cast<DeclarationReason>(view.reason), std::move(fields));
}

inline DeviceIdentity own_device(const bigip_read_device &device) {
    return {read_text(device.member), read_text(device.version), read_text(device.build)};
}

inline DeclaredMember own_member(const bigip_declared_member &member) {
    return {read_text(member.kind), read_text(member.name)};
}

/** Keeps the strings of a declaration while C reads them. */
class NativeDeclaration {
public:
    explicit NativeDeclaration(const Declaration &source)
        : application_(managed_string(source.application)),
          settings_(source.settings ? std::optional{managed_string(*source.settings)} : std::nullopt) {
        // The rows point into the strings, so the vector must not move them.
        strings_.reserve(3 * source.resources.size());
        rows_.reserve(source.resources.size());
        for (const auto &resource : source.resources) {
            const auto &kind = strings_.emplace_back(managed_string(resource.kind));
            const auto &properties = strings_.emplace_back(managed_string(resource.properties));
            const char *settings = resource.settings
                ? strings_.emplace_back(managed_string(*resource.settings)).c_str() : nullptr;
            rows_.push_back({kind.c_str(), properties.c_str(), settings});
        }
        native_ = {application_.c_str(), rows_.data(), rows_.size(), settings_ ? settings_->c_str() : nullptr};
    }
    NativeDeclaration(const NativeDeclaration &) = delete;
    NativeDeclaration &operator=(const NativeDeclaration &) = delete;
    const bigip_declaration *get() const noexcept { return &native_; }

private:
    std::string application_;
    std::optional<std::string> settings_;
    std::vector<std::string> strings_;
    std::vector<bigip_declared_resource> rows_;
    bigip_declaration native_{};
};
}

/**
 * Difference between two declarations of one application. It does not prove that a device will
 * accept the desired declaration. A copy shares the native plan.
 */
class DeclaredPlan {
public:
    /**
     * Plans a creation (no previous declaration), a replacement, or a deletion (no desired
     * declaration). The previous declaration must be the one that made the application. It does not
     * connect to a device. See @ref cpp_declared_example.
     * @throws DeclarationError If a declaration is not valid, if the two have different
     *     applications or settings, or if a new application has no resource.
     */
    DeclaredPlan(const std::optional<Declaration> &previous, const std::optional<Declaration> &desired)
        : DeclaredPlan(make(previous, desired)) {}

    /** Returns the path of the application. */
    const std::string &application() const noexcept { return application_; }
    /** Returns the request that the plan makes. */
    DeclaredAction action() const noexcept { return action_; }
    /** Returns the desired objects in their order, and then the objects to remove. */
    const std::vector<DeclaredChange> &changes() const noexcept { return changes_; }
    /**
     * Returns the plan that goes back to the previous declaration.
     * @throws DeclarationError If this plan deletes an application without resources, because the
     *     device cannot create it again.
     */
    DeclaredPlan inverse() const {
        const auto *plan = bigip_declared_plan_inverse(plan_.get());
        if (!plan) {
            throw DeclarationError("The application has no resource, so the device cannot create it again",
                                   DeclarationReason::no_resources, {{"application", application_}});
        }
        return DeclaredPlan(plan);
    }

private:
    friend class Driver;
    friend struct AppliedDeclaration rehearse_declared(
        const DeclaredPlan &plan, const std::optional<Declaration> &current, DeclaredFault fault);

    static const bigip_declared_plan *make(const std::optional<Declaration> &previous,
                                           const std::optional<Declaration> &desired) {
        std::optional<detail::NativeDeclaration> before, after;
        if (previous) before.emplace(*previous);
        if (desired) after.emplace(*desired);
        char *message = nullptr;
        const bigip_declared_failure *native = nullptr;
        const auto *plan = bigip_declared_plan_new(before ? before->get() : nullptr,
                                                   after ? after->get() : nullptr, &message, &native);
        const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
        const detail::DeclaredFailure failure(native, bigip_declared_failure_free);
        if (!plan) detail::refuse_declaration(error.get(), failure.get());
        return plan;
    }

    explicit DeclaredPlan(const bigip_declared_plan *plan) : plan_(plan, bigip_declared_plan_free) {
        bigip_declared_plan_view view{};
        if (!bigip_declared_plan_info(plan, &view)) throw std::logic_error("Missing declared plan");
        application_ = detail::read_text(view.application);
        action_ = static_cast<DeclaredAction>(view.action);
        changes_.reserve(view.change_count);
        bigip_declared_change row{};
        for (std::size_t i = 0; bigip_declared_plan_change(plan, i, &row); ++i) {
            DeclaredChange change{detail::own_member(row.resource), static_cast<ResourceAction>(row.action), {}};
            bigip_bytes property{};
            for (std::size_t j = 0; bigip_declared_plan_property(plan, i, j, &property); ++j) {
                change.properties.push_back(detail::read_text(property));
            }
            changes_.push_back(std::move(change));
        }
    }

    std::shared_ptr<const bigip_declared_plan> plan_;
    std::string application_;
    DeclaredAction action_{};
    std::vector<DeclaredChange> changes_;
};

/** Paths of the applications, and the device that reported them. */
struct DeclaredApplications {
    DeviceIdentity device; /**< Device that reported the applications. */
    std::vector<std::string> applications; /**< Paths of the applications. */
};

/** Object that a device reports. */
struct ObservedResource {
    std::string kind; /**< REST kind. */
    std::string path; /**< Full path. */
    std::string properties; /**< JSON object. It includes defaults and read-only fields. */
};

/**
 * Application as a device reports it now. This is not the declaration that made it. It shows a later
 * change to an object, and can include objects that the device made.
 */
struct ObservedApplication {
    std::string application; /**< Path of the application. */
    std::vector<ObservedResource> resources; /**< Objects. */
    std::string settings; /**< JSON object with the other fields. */
    bool incomplete = false; /**< The device could not list the objects. The driver read only the declared objects. */
};

/** Application, and the device that reported it. */
struct DeclaredApplicationRead {
    DeviceIdentity device; /**< Device that reported the application. */
    std::optional<ObservedApplication> application; /**< Empty if the application does not exist. */
};

/** Declared property that a read did not confirm. */
struct Unconfirmed {
    DeclaredMember resource; /**< Object. */
    std::string property; /**< Name of the property. */
    Doubt doubt; /**< Reason. */
};

/** Difference between a declaration and what a device reports. */
struct DeclaredComparison {
    std::vector<DeclaredMember> missing; /**< Declared objects that the device does not report. */
    std::vector<DeclaredMember> unexpected; /**< Reported objects that are not in the declaration. */
    std::vector<Unconfirmed> unconfirmed; /**< Declared properties that the read did not confirm. */
    /** The device could not list the objects. Thus `unexpected` is empty, but other objects can exist. */
    bool incomplete = false;
    /** Returns true if the read confirmed all the declaration, and the device listed no other object. */
    bool is_confirmed() const noexcept {
        return !incomplete && missing.empty() && unexpected.empty() && unconfirmed.empty();
    }
};

/** Why a plan cannot run now. */
struct DeclaredBlocker {
    BlockerReason reason; /**< Reason. */
    std::string message; /**< Message for a person. */
    std::optional<std::string> partition; /**< Partition, for BlockerReason::missing_partition. */
    std::optional<DeclaredMember> resource; /**< Object, for a missing resource or a secret. */
};

/** Change that did not run, or with a result that is not known. */
class DeclaredApplyError : public std::runtime_error {
public:
    /** Fields of the error. */
    struct Detail {
        DeclaredOutcome outcome; /**< What the change did to the application. */
        Delivery delivery; /**< How far the request came. */
        std::string application; /**< Path of the application. It is empty for DeclaredOutcome::not_sent. */
        std::vector<DeclaredBlocker> blockers; /**< Reasons that prevent the plan. */
        /** Application after an uncertain change. It is empty if it does not exist or the read failed. */
        std::optional<ObservedApplication> observed;
    };
    /** Makes an error from a message and the fields. */
    DeclaredApplyError(const char *message, Detail detail)
        : std::runtime_error(message), detail_(std::move(detail)) {}
    /** Returns the fields of the error. */
    const Detail &detail() const noexcept { return detail_; }

private:
    Detail detail_;
};

/** Application from a saved response, and its difference from a declaration. */
struct ComparedApplication {
    ObservedApplication application; /**< Application in the response. */
    DeclaredComparison comparison; /**< Declaration and application. */
};

/** What prevents a plan on a device. */
struct DeclaredCheck {
    DeviceIdentity device; /**< Device that the check read. */
    std::vector<DeclaredBlocker> blockers; /**< Empty if nothing prevents the plan. */
    /**
     * Previous declaration and current application. It is empty if there is no previous declaration or
     * the application does not exist.
     */
    std::optional<DeclaredComparison> comparison;
    /** Returns true if nothing prevents the plan. */
    bool ready() const noexcept { return blockers.empty(); }
};

/** Change that a device accepted. */
struct AppliedDeclaration {
    DeviceIdentity device; /**< Device that accepted the change. */
    std::string application; /**< Path of the application. */
    DeclaredAction action; /**< Request that the device accepted. */
    /** Desired declaration and the application after the request. It is empty after a deletion. */
    std::optional<DeclaredComparison> comparison;
};

namespace detail {
inline std::optional<DeclaredComparison> own_comparison(const bigip_declared_comparison *native) {
    if (!native) return std::nullopt;
    DeclaredComparison result;
    bigip_declared_member member{};
    for (std::size_t i = 0; bigip_declared_comparison_missing(native, i, &member); ++i) {
        result.missing.push_back(own_member(member));
    }
    for (std::size_t i = 0; bigip_declared_comparison_unexpected(native, i, &member); ++i) {
        result.unexpected.push_back(own_member(member));
    }
    bigip_declared_unconfirmed row{};
    for (std::size_t i = 0; bigip_declared_comparison_unconfirmed(native, i, &row); ++i) {
        result.unconfirmed.push_back({own_member(row.resource), read_text(row.property), static_cast<Doubt>(row.doubt)});
    }
    bigip_declared_comparison_view view{};
    result.incomplete = bigip_declared_comparison_counts(native, &view) && view.incomplete;
    return result;
}

inline std::optional<ObservedApplication> own_application(const bigip_declared_read *read) {
    bigip_declared_read_view view{};
    if (!bigip_declared_read_info(read, &view) || !view.exists) return std::nullopt;
    ObservedApplication found{read_text(view.application), {}, read_text(view.settings), view.incomplete};
    bigip_declared_object row{};
    for (std::size_t i = 0; bigip_declared_read_resource(read, i, &row); ++i) {
        found.resources.push_back({read_text(row.kind), read_text(row.path), read_text(row.properties)});
    }
    return found;
}

inline DeclaredBlocker own_blocker(const bigip_declared_blocker &row) {
    DeclaredBlocker blocker{static_cast<BlockerReason>(row.reason), read_text(row.message), {}, {}};
    if (blocker.reason == BlockerReason::missing_partition) blocker.partition = read_text(row.partition);
    if (blocker.reason == BlockerReason::missing_resource || blocker.reason == BlockerReason::secret)
        blocker.resource = own_member(row.resource);
    return blocker;
}

/** Runs one change, and throws DeclaredApplyError if it fails. */
template <typename Request> AppliedDeclaration change_declared(Request request) {
    char *message = nullptr;
    const bigip_declared_failure *native = nullptr;
    const std::unique_ptr<const bigip_declared_result, decltype(&bigip_declared_result_free)> applied(
        request(&message, &native), bigip_declared_result_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    const DeclaredFailure failure(native, bigip_declared_failure_free);
    if (!applied) {
        const char *text = error ? error.get() : "The BIG-IP application request failed";
        bigip_declared_failure_view view{};
        if (!bigip_declared_failure_info(failure.get(), &view)) throw std::runtime_error(text);
        if (view.reason != 0) refuse_declaration(text, failure.get());
        DeclaredApplyError::Detail fields{static_cast<DeclaredOutcome>(view.outcome), static_cast<Delivery>(view.delivery),
                                          read_text(view.application), {},
                                          own_application(bigip_declared_failure_observed(failure.get()))};
        bigip_declared_blocker row{};
        for (std::size_t i = 0; bigip_declared_failure_blocker(failure.get(), i, &row); ++i) {
            fields.blockers.push_back(own_blocker(row));
        }
        throw DeclaredApplyError(text, std::move(fields));
    }
    bigip_declared_result_view view{};
    if (!bigip_declared_result_info(applied.get(), &view)) throw std::logic_error("Missing application result");
    return {own_device(view.device), read_text(view.application), static_cast<DeclaredAction>(view.action),
            own_comparison(bigip_declared_result_comparison(applied.get()))};
}

}

inline DeclaredApplications Driver::declared_applications(const RequestOptions &options) const {
    const auto list = detail::Raw::get<bigip_declared_list, bigip_declared_list_free>(
        options, [&](auto *providers, auto *call, auto **result, auto **error) {
            return bigip_driver_declared_applications(driver_.get(), providers, call, result, error);
        });
    bigip_declared_list_view view{};
    if (!bigip_declared_list_info(list.get(), &view)) throw std::logic_error("Missing application list");
    DeclaredApplications result{detail::own_device(view.device), {}};
    bigip_bytes path{};
    for (std::size_t i = 0; bigip_declared_list_path(list.get(), i, &path); ++i) {
        result.applications.push_back(detail::read_text(path));
    }
    return result;
}

inline DeclaredApplicationRead Driver::declared_application(std::string_view application,
                                                            const RequestOptions &options) const {
    const auto path = detail::c_text(application);
    const auto read = detail::Raw::get<bigip_declared_read, bigip_declared_read_free>(
        options, [&](auto *providers, auto *call, auto **result, auto **error) {
            return bigip_driver_declared_application(driver_.get(), providers, path.c_str(), call, result, error);
        });
    bigip_declared_read_view view{};
    if (!bigip_declared_read_info(read.get(), &view)) throw std::logic_error("Missing application read");
    return {detail::own_device(view.device), detail::own_application(read.get())};
}

inline DeclaredCheck Driver::check_declared(const DeclaredPlan &plan, const RequestOptions &options) const {
    const auto check = detail::Raw::get<bigip_declared_check, bigip_declared_check_free>(
        options, [&](auto *providers, auto *call, auto **result, auto **error) {
            return bigip_driver_check_declared(driver_.get(), providers, plan.plan_.get(), call, result, error);
        });
    bigip_declared_check_view view{};
    if (!bigip_declared_check_info(check.get(), &view)) throw std::logic_error("Missing application check");
    DeclaredCheck result{detail::own_device(view.device), {},
                         detail::own_comparison(bigip_declared_check_comparison(check.get()))};
    bigip_declared_blocker row{};
    for (std::size_t i = 0; bigip_declared_check_blocker(check.get(), i, &row); ++i) {
        result.blockers.push_back(detail::own_blocker(row));
    }
    return result;
}

/**
 * Runs a plan on a device in memory, with the requests and checks of a real one. It does not connect
 * to a device. The device has the current declaration, or the previous declaration of the plan. It
 * accepts every declaration, so this does not prove that a BIG-IP device does the same.
 * @throws DeclaredApplyError If the rehearsal fails.
 */
inline AppliedDeclaration rehearse_declared(const DeclaredPlan &plan,
                                            const std::optional<Declaration> &current = std::nullopt,
                                            DeclaredFault fault = DeclaredFault::none) {
    std::optional<detail::NativeDeclaration> held;
    if (current) held.emplace(*current);
    return detail::change_declared([&](auto **error, auto **failure) {
        return bigip_declared_rehearse(plan.plan_.get(), held ? held->get() : nullptr,
                                       static_cast<bigip_declared_fault>(fault), error, failure);
    });
}

/**
 * Compares a declaration with the JSON body of a response that you saved. It does not connect to a
 * device.
 * @throws DeclarationError If the declaration is not valid, or the response is not for its application.
 */
inline ComparedApplication compare_declared(const Declaration &declaration, std::string_view response) {
    const detail::NativeDeclaration native(declaration);
    const bigip_bytes bytes{reinterpret_cast<const std::uint8_t *>(response.data()), response.size()};
    char *message = nullptr;
    const bigip_declared_failure *detail_of_error = nullptr;
    const std::unique_ptr<const bigip_declared_compared, decltype(&bigip_declared_compared_free)> compared(
        bigip_declared_compare(native.get(), bytes, &message, &detail_of_error), bigip_declared_compared_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    const detail::DeclaredFailure failure(detail_of_error, bigip_declared_failure_free);
    if (!compared) detail::refuse_declaration(error.get(), failure.get());
    auto application = detail::own_application(bigip_declared_compared_application(compared.get()));
    auto comparison = detail::own_comparison(bigip_declared_compared_comparison(compared.get()));
    if (!application || !comparison) throw std::logic_error("Missing compared application");
    return {std::move(*application), std::move(*comparison)};
}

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
    friend class Driver;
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

namespace detail {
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
}

inline TmshOutput Driver::read(const TmshQuery &query, const RequestOptions &options) const {
    detail::NativeTmshText memory;
    const auto native = query.native(memory);
    const auto output = detail::Raw::get<bigip_tmsh_output, bigip_tmsh_output_free>(
        options, [&](auto *providers, auto *call, auto **result, auto **error) {
            return bigip_driver_tmsh_read(driver_.get(), providers, &native, call, result, error);
        });
    return detail::tmsh_output(output.get());
}

/**
 * Changes a device through tmsh. It sends each change one time. It does not read the objects before
 * or after, and it does not save the configuration. To save it, run TmshVerb::save with `sys config`.
 * Driver::writer() makes it. After a failure, error::delivery() tells how far the change came. If it
 * is `maybe-delivered`, read the objects before you continue. See @ref cpp_tmsh_change_example.
 */
class TmshWriter {
public:
    /**
     * Returns the writer with a different limit for each change. The limit is 30 seconds if you do
     * not set it. Over iControl REST, a request also has the limit of its connection.
     */
    TmshWriter within(std::chrono::duration<double> limit) const {
        if (!(limit.count() > 0)) throw std::invalid_argument("The limit must be more than zero seconds");
        auto writer = *this;
        writer.limit_ = limit.count();
        return writer;
    }

    /** Runs one command, and returns its text. */
    std::string run(const TmshCommand &command) const {
        detail::NativeTmshText memory;
        std::list<bigip_tmsh_query> queries;
        const auto native = command.native(memory, queries);
        const auto output = detail::Raw::get<bigip_tmsh_output, bigip_tmsh_output_free>(
            options_, [&](auto *providers, auto *call, auto **result, auto **error) {
                return bigip_driver_tmsh_run(driver_.driver_.get(), providers, &native, limit_, call, result, error);
            });
        return detail::tmsh_output(output.get()).text;
    }

    /**
     * Runs commands in one transaction. Each one must create, modify or delete one object. If the
     * device refuses it, nothing changes.
     */
    void transaction(const std::vector<TmshCommand> &commands, TmshMode mode) const {
        detail::NativeTmshText memory;
        std::list<bigip_tmsh_query> queries;
        std::vector<bigip_tmsh_command> natives;
        for (const auto &command : commands) natives.push_back(command.native(memory, queries));
        detail::Raw::run(options_, [&](auto *providers, auto *call, auto **error) {
            return bigip_driver_tmsh_transaction(driver_.driver_.get(), providers, natives.data(), natives.size(),
                                                 static_cast<bigip_tmsh_mode>(mode), limit_, call, error);
        });
    }

    /**
     * Merges configuration text, such as the stanzas of an SCF. This is the way to send an iRule. Do
     * not send a secret over iControl REST: the process list of the device shows the text for a short time.
     */
    void merge(std::string_view configuration, TmshMode mode) const {
        const bigip_bytes text{reinterpret_cast<const std::uint8_t *>(configuration.data()), configuration.size()};
        detail::Raw::run(options_, [&](auto *providers, auto *call, auto **error) {
            return bigip_driver_tmsh_merge(driver_.driver_.get(), providers, text, static_cast<bigip_tmsh_mode>(mode),
                                           limit_, call, error);
        });
    }

    /**
     * Changes the text of one object, as the `edit` command of tmsh does. The function gets the text
     * without the default values, and returns the new text, which the writer merges. A merge does not
     * remove a member of a list. Another user can change the object between the read and the merge.
     * @return False if the text is the same. Then the writer sends nothing.
     */
    template <typename Edit>
    bool edit(std::string component, std::string name, TmshMode mode, Edit edit) const {
        const auto query = TmshQuery::list(std::move(component)).named(std::move(name)).without_defaults();
        const auto current = driver_.read(query, options_).text;
        const std::string text = edit(current);
        if (text == current) return false;
        merge(text, mode);
        return true;
    }

private:
    friend class Driver;
    TmshWriter(Driver driver, const RequestOptions &options) : driver_(std::move(driver)), options_(options) {}

    Driver driver_;
    RequestOptions options_;
    double limit_ = 0;
};

inline TmshWriter Driver::writer(const RequestOptions &options) const { return TmshWriter(*this, options); }

}
#endif

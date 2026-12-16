// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_DECLARED_HPP
#define TCL_LSP_BIGIP_DECLARED_HPP

#include "archive.hpp"
#include "profile.hpp"

#include <map>

namespace bigip {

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

/** Failed request for a declared application. */
class DeclaredError : public std::runtime_error {
public:
    /// Makes an error from a BIGIP_READ_* status and a message.
    DeclaredError(bigip_read_status code, const char *message) : std::runtime_error(message), code_(code) {}
    /** Returns the BIGIP_READ_* status. BIGIP_READ_BLOCKED means that a check refused the change. */
    bigip_read_status code() const noexcept { return code_; }

private:
    bigip_read_status code_;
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
    friend class ReadSession;
    friend struct AppliedDeclaration apply_declared(const RestOptions &options, const DeclaredPlan &plan,
                                                    bool only_writer);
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
class DeclaredApplyError : public DeclaredError {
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
    /** Makes an error from a BIGIP_READ_* status, a message and the fields. */
    DeclaredApplyError(bigip_read_status code, const char *message, Detail detail)
        : DeclaredError(code, message), detail_(std::move(detail)) {}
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
    bigip_read_status status = BIGIP_READ_DRIVER_ERROR;
    char *message = nullptr;
    const bigip_declared_failure *native = nullptr;
    const std::unique_ptr<const bigip_declared_result, decltype(&bigip_declared_result_free)> applied(
        request(&status, &message, &native), bigip_declared_result_free);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    const DeclaredFailure failure(native, bigip_declared_failure_free);
    if (!applied) {
        const char *text = error ? error.get() : "The BIG-IP application request failed";
        bigip_declared_failure_view view{};
        if (!bigip_declared_failure_info(failure.get(), &view)) throw DeclaredError(status, text);
        if (view.reason != 0) refuse_declaration(text, failure.get());
        DeclaredApplyError::Detail fields{static_cast<DeclaredOutcome>(view.outcome), static_cast<Delivery>(view.delivery),
                                          read_text(view.application), {},
                                          own_application(bigip_declared_failure_observed(failure.get()))};
        bigip_declared_blocker row{};
        for (std::size_t i = 0; bigip_declared_failure_blocker(failure.get(), i, &row); ++i) {
            fields.blockers.push_back(own_blocker(row));
        }
        throw DeclaredApplyError(status, text, std::move(fields));
    }
    bigip_declared_result_view view{};
    if (!bigip_declared_result_info(applied.get(), &view)) throw std::logic_error("Missing application result");
    return {own_device(view.device), read_text(view.application), static_cast<DeclaredAction>(view.action),
            own_comparison(bigip_declared_result_comparison(applied.get()))};
}

/** Runs one request, and throws DeclaredError if it returns NULL. */
template <typename Native, typename Request>
std::unique_ptr<const Native, void (*)(const Native *)> declared_request(void (*release)(const Native *), Request request) {
    const NativeCall call;
    bigip_read_status status = BIGIP_READ_DRIVER_ERROR;
    char *message = nullptr;
    std::unique_ptr<const Native, void (*)(const Native *)> result(request(&status, &message), release);
    const std::unique_ptr<char, decltype(&bigip_parse_error_free)> error(message, bigip_parse_error_free);
    if (!result) call.fail(DeclaredError(status, error ? error.get() : "The BIG-IP application request failed"));
    return result;
}
}

inline DeclaredApplications ReadSession::declared_applications() const {
    const auto list = detail::declared_request<bigip_declared_list>(bigip_declared_list_free,
        [this](auto *status, auto **error) { return bigip_session_declared_applications(session_.get(), status, error); });
    bigip_declared_list_view view{};
    if (!bigip_declared_list_info(list.get(), &view)) throw std::logic_error("Missing application list");
    DeclaredApplications result{detail::own_device(view.device), {}};
    bigip_bytes path{};
    for (std::size_t i = 0; bigip_declared_list_path(list.get(), i, &path); ++i) {
        result.applications.push_back(detail::read_text(path));
    }
    return result;
}

inline DeclaredApplicationRead ReadSession::declared_application(std::string_view application) const {
    const auto path = detail::managed_string(application);
    const auto read = detail::declared_request<bigip_declared_read>(bigip_declared_read_free,
        [&](auto *status, auto **error) {
            return bigip_session_declared_application(session_.get(), path.c_str(), status, error);
        });
    bigip_declared_read_view view{};
    if (!bigip_declared_read_info(read.get(), &view)) throw std::logic_error("Missing application read");
    return {detail::own_device(view.device), detail::own_application(read.get())};
}

inline DeclaredCheck ReadSession::check_declared(const DeclaredPlan &plan) const {
    const auto check = detail::declared_request<bigip_declared_check>(bigip_declared_check_free,
        [&](auto *status, auto **error) {
            return bigip_session_check_declared(session_.get(), plan.plan_.get(), status, error);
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
 * Checks a plan, sends its request, and compares the result with the declaration. A session can only
 * read, so this function makes its own connection. Set `only_writer` to true only if nothing else
 * changes the application or its objects until this function returns. No device is qualified for
 * a write yet. Thus a plan that needs a request always throws DeclaredApplyError with
 * BIGIP_READ_BLOCKED, and sends nothing.
 * See @ref cpp_declared_example.
 */
inline AppliedDeclaration apply_declared(const RestOptions &options, const DeclaredPlan &plan,
                                         bool only_writer) {
    const auto host = detail::managed_string(options.host);
    const auto username = detail::managed_string(options.username);
    const auto password = detail::managed_string(options.password);
    const bigip_rest_options native{host.c_str(), username.c_str(), password.c_str(), options.port, options.insecure};
    return detail::change_declared([&](auto *status, auto **error, auto **failure) {
        return bigip_apply_declared(&native, plan.plan_.get(), only_writer, status, error, failure);
    });
}

/**
 * Runs a plan on a device in memory, with the requests and checks of a real one. It does not connect
 * to a device. The device has the current declaration, or the previous declaration of the plan. It
 * accepts every declaration, so this does not prove that a BIG-IP device does the same.
 * @throws DeclaredApplyError As apply_declared() does.
 */
inline AppliedDeclaration rehearse_declared(const DeclaredPlan &plan,
                                            const std::optional<Declaration> &current = std::nullopt,
                                            DeclaredFault fault = DeclaredFault::none) {
    std::optional<detail::NativeDeclaration> held;
    if (current) held.emplace(*current);
    return detail::change_declared([&](auto *status, auto **error, auto **failure) {
        return bigip_declared_rehearse(plan.plan_.get(), held ? held->get() : nullptr,
                                       static_cast<bigip_declared_fault>(fault), status, error, failure);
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

}
#endif

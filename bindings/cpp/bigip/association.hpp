// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_ASSOCIATION_HPP
#define TCL_LSP_BIGIP_BINDING_ASSOCIATION_HPP

#include "control.hpp"
#include "../../c/bigip/association.h"

#include <exception>
#include <functional>
#include <optional>
#include <string>
#include <variant>
#include <vector>

/** @file Read-only workload associations in an estate. */

namespace bigip {

/** A workload qualified by its naming or registry provider. */
struct WorkloadId {
    std::string provider;
    std::string name;
};

/** A native key qualified by its estate authority. */
struct AssociationObject {
    std::string authority;
    Key key;
};

/** Select one side of the relationship. */
using AssociationLookup = std::variant<WorkloadId, AssociationObject>;

/** A definite relationship, or an ambiguous candidate with a reason. */
struct WorkloadAssociation {
    WorkloadId workload;
    AssociationObject object;
    std::optional<std::string> ambiguity;
};

/** Evidence from one source. A partial source may have no revision if it has no rows. */
struct AssociationSource {
    std::string source;
    std::optional<std::string> revision;
    std::optional<std::string> partial_reason;
    std::vector<WorkloadAssociation> associations;
};

/** Owned reply, with the original lookup and all source observations. */
struct AssociationReport {
    AssociationLookup lookup;
    std::vector<AssociationSource> sources;
};

namespace detail { struct AssociationCallback; }

/** Check whether the read remains active. This object lives only during the resolver callback. */
class AssociationProgress {
public:
    AssociationProgress(const AssociationProgress &) = delete;
    AssociationProgress &operator=(const AssociationProgress &) = delete;

    bool active() const noexcept { return bigip_association_answer_active(answer_); }

private:
    friend struct detail::AssociationCallback;
    explicit AssociationProgress(const bigip_association_answer *answer) noexcept : answer_(answer) {}
    const bigip_association_answer *answer_;
};

/** Runs synchronously on the calling thread. Returning no sources leaves coverage unknown. */
using AssociationResolver =
    std::function<std::vector<AssociationSource>(const AssociationLookup &, const AssociationProgress &)>;

namespace detail {

inline std::optional<std::string> association_text(const char *text) {
    return text ? std::optional<std::string>(text) : std::nullopt;
}

inline WorkloadId workload_id(const bigip_workload_id &value) {
    return {value.provider, value.name};
}

inline AssociationObject association_object(const bigip_association_object &value) {
    return {value.authority, Handles::copy_key(value.key)};
}

inline AssociationLookup read_association_lookup(const bigip_association_lookup &lookup) {
    if (lookup.by == BIGIP_ASSOCIATION_BY_WORKLOAD) return workload_id(lookup.workload);
    return association_object(lookup.object);
}

inline bigip_workload_id workload_view(NativeValues &text, const WorkloadId &value) {
    return {text.text(value.provider), text.text(value.name)};
}

inline bigip_association_object association_view(NativeValues &text, const AssociationObject &value) {
    return {text.text(value.authority), Handles::of(value.key)};
}

inline bigip_association_lookup association_lookup(NativeValues &text, const AssociationLookup &value) {
    if (const auto *workload = std::get_if<WorkloadId>(&value))
        return {BIGIP_ASSOCIATION_BY_WORKLOAD, workload_view(text, *workload), {}};
    return {BIGIP_ASSOCIATION_BY_OBJECT, {}, association_view(text, std::get<AssociationObject>(value))};
}

struct AssociationCallback {
    const AssociationResolver &resolver;

    static bool observe(void *context, const bigip_association_lookup *lookup,
                        bigip_association_answer *answer) noexcept {
        try {
            const auto &self = *static_cast<const AssociationCallback *>(context);
            const auto input = read_association_lookup(*lookup);
            for (const auto &source : self.resolver(input, AssociationProgress(answer))) {
                NativeValues text;
                const auto optional_text = [&](const std::optional<std::string> &value) {
                    return value ? text.text(*value) : nullptr;
                };
                const bigip_association_evidence evidence{
                    text.text(source.source), optional_text(source.revision), optional_text(source.partial_reason)};
                std::vector<bigip_workload_association> rows;
                rows.reserve(source.associations.size());
                for (const auto &row : source.associations) {
                    rows.push_back({workload_view(text, row.workload), association_view(text, row.object),
                                    optional_text(row.ambiguity)});
                }
                if (!bigip_association_answer_add(answer, &evidence, rows.data(), rows.size())) return false;
            }
            return true;
        } catch (...) {
            callback_exception() = std::current_exception();
            return false;
        }
    }
};

inline AssociationReport association_report(const bigip_association_report *report) {
    bigip_association_lookup lookup{};
    if (!bigip_association_report_lookup(report, &lookup))
        throw internal_error(argument_record("The C library did not return the original association lookup"));
    std::vector<AssociationSource> sources;
    const auto count = bigip_association_report_count(report);
    sources.reserve(count);
    for (std::size_t index = 0; index < count; ++index) {
        bigip_association_evidence evidence{};
        std::size_t rows = 0;
        if (!bigip_association_report_source_at(report, index, &evidence, &rows))
            throw internal_error(argument_record("The C library did not return association source evidence"));
        AssociationSource source{evidence.source, association_text(evidence.revision),
                                 association_text(evidence.partial_reason), {}};
        source.associations.reserve(rows);
        for (std::size_t row = 0; row < rows; ++row) {
            bigip_workload_association view{};
            if (!bigip_association_report_association_at(report, index, row, &view))
                throw internal_error(argument_record("The C library did not return a workload association"));
            source.associations.push_back({workload_id(view.workload), association_object(view.object),
                                           association_text(view.ambiguity)});
        }
        sources.push_back(std::move(source));
    }
    return {read_association_lookup(lookup), std::move(sources)};
}

} // namespace detail
} // namespace bigip

#endif

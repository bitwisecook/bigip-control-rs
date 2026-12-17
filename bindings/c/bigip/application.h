// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_APPLICATION_H
#define TCL_LSP_BIGIP_BINDING_APPLICATION_H

#include "call.h"
#include "model.h"

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Application layer: the plan of a canary or blue/green release. It does not connect to a
 * device.
 * The rules of bigip.h for memory and errors apply. Include bigip.h to get all the layers.
 */

/** Plan of a release. */
typedef struct bigip_release_plan bigip_release_plan;

/** Names and number of stages of a release plan. */
typedef struct {
    bigip_bytes application; /**< Application name. */
    bigip_bytes blue_revision; /**< Revision that serves traffic before the release. */
    bigip_bytes green_revision; /**< Revision that serves traffic after the release. */
    size_t stage_count; /**< Number of stages. */
} bigip_release_info;

/** One stage of a release plan. */
typedef struct {
    size_t number; /**< Number of the stage. The first is 1. */
    bool promotion; /**< True if the stage completes the change to green. */
    bigip_bytes estate_revision; /**< Revision of the estate after the stage. */
    size_t allocation_count; /**< Number of sites whose traffic changes. */
    size_t step_count; /**< Number of steps. */
} bigip_release_stage;

/** Change of traffic at one site. */
typedef struct {
    bigip_bytes site; /**< Site name. */
    bigip_plan_object ingress; /**< Listener whose traffic changes. */
    size_t before_count; /**< Targets before the stage. */
    size_t after_count; /**< Targets after the stage. */
} bigip_release_allocation;

/** Target and its share of traffic. */
typedef struct {
    bigip_plan_object object; /**< Traffic target. */
    uint16_t basis_points; /**< Share of traffic. 10,000 is all the traffic. */
} bigip_release_target;

/** One step of a stage. */
typedef struct {
    bigip_plan_object object; /**< Object to change. */
    bool activation; /**< True if the step sends traffic to the object. */
    size_t requires_count; /**< Number of objects that must be ready first. */
} bigip_release_step;

/**
 * @anchor plan_release_c
 * Plans a canary or blue/green release from a release document in JSON. It does not connect
 * to a device. Free the plan with bigip_release_plan_free().
 * See @ref c_rollout_example for a full program.
 */
const bigip_release_plan *bigip_plan_release(bigip_bytes document, char **error);

/** Frees a plan and its text. NULL is safe. */
void bigip_release_plan_free(const bigip_release_plan *plan);

/** Copies the names and the number of stages. */
bool bigip_release_plan_info(const bigip_release_plan *plan, bigip_release_info *output);

/** Copies one stage. The first index is 0. */
bool bigip_release_stage_at(const bigip_release_plan *plan, size_t stage_index, bigip_release_stage *output);

/** Copies the traffic change of one site. The sites are in name order. */
bool bigip_release_allocation_at(const bigip_release_plan *plan, size_t stage_index, size_t allocation_index,
                                 bigip_release_allocation *output);

/**
 * Copies one target of a traffic change. If `after` is false, it is a target from before
 * the stage.
 */
bool bigip_release_target_at(const bigip_release_plan *plan, size_t stage_index, size_t allocation_index,
                             bool after, size_t target_index, bigip_release_target *output);

/** Copies one step. Each step comes after the objects that it depends on. */
bool bigip_release_step_at(const bigip_release_plan *plan, size_t stage_index, size_t step_index,
                           bigip_release_step *output);

/** Copies the identity of one object that a step depends on. */
bool bigip_release_dependency_at(const bigip_release_plan *plan, size_t stage_index, size_t step_index,
                                 size_t dependency_index, bigip_plan_object *output);

#ifdef __cplusplus
}
#endif
#endif

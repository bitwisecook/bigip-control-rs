// SPDX-License-Identifier: MIT

use std::{ffi::c_char, panic::catch_unwind, slice};

use tcl_bigip_rest::{
    application::Release,
    estate::{Allocation, WeightedTarget},
    lifecycle::{Kind, ObjectId},
};

use crate::{Bytes, boxed_reply};

pub struct ReleasePlan {
    application: String,
    blue_revision: String,
    green_revision: String,
    stages: Vec<Stage>,
}

struct Stage {
    number: usize,
    promotion: bool,
    allocations: Vec<(String, Allocation)>,
    revision: String,
    steps: Vec<Step>,
}

struct Step {
    id: ObjectId,
    activation: bool,
    requires: Vec<ObjectId>,
}

impl ReleasePlan {
    fn parse(document: &[u8]) -> crate::archive::Result<Self> {
        let release: Release = serde_json::from_slice(document)?;
        let application = release.topology.application.clone();
        let blue_revision = release.blue_revision.clone();
        let green_revision = release.green_revision.clone();
        let stages = release
            .plan()?
            .into_iter()
            .map(|stage| Stage {
                number: stage.number,
                promotion: stage.promotion,
                allocations: stage.allocations.into_iter().collect(),
                revision: stage.estate.revision().to_owned(),
                steps: stage
                    .estate
                    .steps()
                    .iter()
                    .map(|step| Step {
                        id: step.object.id.clone(),
                        activation: step.activation,
                        requires: step.object.requires.iter().cloned().collect(),
                    })
                    .collect(),
            })
            .collect();
        Ok(Self {
            application,
            blue_revision,
            green_revision,
            stages,
        })
    }
}

/// # Safety
/// A nonempty document must be readable for its length. Error, if supplied, is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_plan_release(
    document: Bytes,
    error: *mut *mut c_char,
) -> *mut ReleasePlan {
    let result = catch_unwind(|| {
        if document.data.is_null() || document.length == 0 || document.length > isize::MAX as usize
        {
            return Err("expected a nonempty release document".into());
        }
        let source = unsafe { slice::from_raw_parts(document.data, document.length) };
        ReleasePlan::parse(source)
    });
    unsafe { boxed_reply(result, "release planner failed", error) }
}

/// # Safety
/// Plan is null or an owned plan allocated by this library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_release_plan_free(plan: *const ReleasePlan) {
    if !plan.is_null() {
        drop(unsafe { Box::from_raw(plan.cast_mut()) });
    }
}

#[repr(C)]
pub struct ReleaseInfo {
    application: Bytes,
    blue_revision: Bytes,
    green_revision: Bytes,
    stage_count: usize,
}

#[repr(C)]
pub struct StageInfo {
    number: usize,
    promotion: bool,
    estate_revision: Bytes,
    allocation_count: usize,
    step_count: usize,
}

#[repr(C)]
pub struct PlanObject {
    authority: Bytes,
    partition: Bytes,
    kind: u32,
    name: Bytes,
}

impl From<&ObjectId> for PlanObject {
    fn from(id: &ObjectId) -> Self {
        let kind = match id.kind {
            Kind::Virtual => 1,
            Kind::Pool => 2,
            Kind::Monitor => 3,
            Kind::Rule => 4,
            Kind::DnsPool => 5,
            Kind::WideIp => 6,
            Kind::DnsServerVirtual => 7,
            Kind::Profile => 8,
            Kind::FirewallPolicy => 9,
            Kind::WafPolicy => 10,
        };
        Self {
            authority: id.authority.as_bytes().into(),
            partition: id.partition.as_bytes().into(),
            kind,
            name: id.name.as_bytes().into(),
        }
    }
}

#[repr(C)]
pub struct AllocationInfo {
    site: Bytes,
    ingress: PlanObject,
    before_count: usize,
    after_count: usize,
}

#[repr(C)]
pub struct TargetInfo {
    object: PlanObject,
    basis_points: u16,
}

impl From<&WeightedTarget> for TargetInfo {
    fn from(target: &WeightedTarget) -> Self {
        Self {
            object: (&target.target).into(),
            basis_points: target.basis_points,
        }
    }
}

#[repr(C)]
pub struct StepInfo {
    object: PlanObject,
    activation: bool,
    requires_count: usize,
}

unsafe fn write_view<T>(output: *mut T, value: T) -> bool {
    if output.is_null() {
        return false;
    }
    unsafe { output.write(value) };
    true
}

/// # Safety
/// Plan is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_release_plan_info(
    plan: *const ReleasePlan,
    output: *mut ReleaseInfo,
) -> bool {
    let Some(plan) = (unsafe { plan.as_ref() }) else {
        return false;
    };
    unsafe {
        write_view(
            output,
            ReleaseInfo {
                application: plan.application.as_bytes().into(),
                blue_revision: plan.blue_revision.as_bytes().into(),
                green_revision: plan.green_revision.as_bytes().into(),
                stage_count: plan.stages.len(),
            },
        )
    }
}

/// # Safety
/// Plan is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_release_stage_at(
    plan: *const ReleasePlan,
    stage_index: usize,
    output: *mut StageInfo,
) -> bool {
    let stage = unsafe { plan.as_ref() }.and_then(|plan| plan.stages.get(stage_index));
    let Some(stage) = stage else {
        return false;
    };
    unsafe {
        write_view(
            output,
            StageInfo {
                number: stage.number,
                promotion: stage.promotion,
                estate_revision: stage.revision.as_bytes().into(),
                allocation_count: stage.allocations.len(),
                step_count: stage.steps.len(),
            },
        )
    }
}

/// # Safety
/// Plan is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_release_allocation_at(
    plan: *const ReleasePlan,
    stage_index: usize,
    allocation_index: usize,
    output: *mut AllocationInfo,
) -> bool {
    let allocation = unsafe { plan.as_ref() }
        .and_then(|plan| plan.stages.get(stage_index))
        .and_then(|stage| stage.allocations.get(allocation_index));
    let Some((site, allocation)) = allocation else {
        return false;
    };
    unsafe {
        write_view(
            output,
            AllocationInfo {
                site: site.as_bytes().into(),
                ingress: (&allocation.ingress).into(),
                before_count: allocation.before.len(),
                after_count: allocation.after.len(),
            },
        )
    }
}

/// # Safety
/// Plan is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_release_target_at(
    plan: *const ReleasePlan,
    stage_index: usize,
    allocation_index: usize,
    after: bool,
    target_index: usize,
    output: *mut TargetInfo,
) -> bool {
    let target = unsafe { plan.as_ref() }
        .and_then(|plan| plan.stages.get(stage_index))
        .and_then(|stage| stage.allocations.get(allocation_index))
        .and_then(|(_, allocation)| {
            if after {
                allocation.after.get(target_index)
            } else {
                allocation.before.get(target_index)
            }
        });
    let Some(target) = target else {
        return false;
    };
    unsafe { write_view(output, target.into()) }
}

/// # Safety
/// Plan is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_release_step_at(
    plan: *const ReleasePlan,
    stage_index: usize,
    step_index: usize,
    output: *mut StepInfo,
) -> bool {
    let step = unsafe { plan.as_ref() }
        .and_then(|plan| plan.stages.get(stage_index))
        .and_then(|stage| stage.steps.get(step_index));
    let Some(step) = step else {
        return false;
    };
    unsafe {
        write_view(
            output,
            StepInfo {
                object: (&step.id).into(),
                activation: step.activation,
                requires_count: step.requires.len(),
            },
        )
    }
}

/// # Safety
/// Plan is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_release_dependency_at(
    plan: *const ReleasePlan,
    stage_index: usize,
    step_index: usize,
    dependency_index: usize,
    output: *mut PlanObject,
) -> bool {
    let dependency = unsafe { plan.as_ref() }
        .and_then(|plan| plan.stages.get(stage_index))
        .and_then(|stage| stage.steps.get(step_index))
        .and_then(|step| step.requires.get(dependency_index));
    let Some(dependency) = dependency else {
        return false;
    };
    unsafe { write_view(output, dependency.into()) }
}

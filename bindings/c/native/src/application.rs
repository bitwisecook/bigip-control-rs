// SPDX-License-Identifier: MIT

use bigip_control::{
    application::Release,
    estate::{Allocation, WeightedTarget},
    lifecycle::ObjectId,
};

use crate::{
    ffi::{Bytes, Out, OwnedText, Result, reply, write_view},
    object::PlanObject,
};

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
    fn parse(document: &[u8]) -> Result<Self> {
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
/// The document must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_plan_release(
    document: Bytes,
    error: Out<'_, OwnedText>,
) -> Option<Box<ReleasePlan>> {
    reply(error, "release planner failed", || {
        // SAFETY: the caller has the same obligation.
        let source = unsafe { document.readable() }?;
        if source.is_empty() {
            return Err("expected a nonempty release document".into());
        }
        ReleasePlan::parse(source)
    })
}

/// Releases a plan. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_release_plan_free(_: Option<Box<ReleasePlan>>) {}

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

fn stage(plan: Option<&ReleasePlan>, index: usize) -> Option<&Stage> {
    plan?.stages.get(index)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_release_plan_info(
    plan: Option<&ReleasePlan>,
    output: Out<'_, ReleaseInfo>,
) -> bool {
    write_view(
        output,
        plan.map(|plan| ReleaseInfo {
            application: plan.application.as_bytes().into(),
            blue_revision: plan.blue_revision.as_bytes().into(),
            green_revision: plan.green_revision.as_bytes().into(),
            stage_count: plan.stages.len(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_release_stage_at(
    plan: Option<&ReleasePlan>,
    stage_index: usize,
    output: Out<'_, StageInfo>,
) -> bool {
    write_view(
        output,
        stage(plan, stage_index).map(|stage| StageInfo {
            number: stage.number,
            promotion: stage.promotion,
            estate_revision: stage.revision.as_bytes().into(),
            allocation_count: stage.allocations.len(),
            step_count: stage.steps.len(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_release_allocation_at(
    plan: Option<&ReleasePlan>,
    stage_index: usize,
    allocation_index: usize,
    output: Out<'_, AllocationInfo>,
) -> bool {
    let allocation =
        stage(plan, stage_index).and_then(|stage| stage.allocations.get(allocation_index));
    write_view(
        output,
        allocation.map(|(site, allocation)| AllocationInfo {
            site: site.as_bytes().into(),
            ingress: (&allocation.ingress).into(),
            before_count: allocation.before.len(),
            after_count: allocation.after.len(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_release_target_at(
    plan: Option<&ReleasePlan>,
    stage_index: usize,
    allocation_index: usize,
    after: bool,
    target_index: usize,
    output: Out<'_, TargetInfo>,
) -> bool {
    let target = stage(plan, stage_index)
        .and_then(|stage| stage.allocations.get(allocation_index))
        .and_then(|(_, allocation)| {
            if after {
                allocation.after.get(target_index)
            } else {
                allocation.before.get(target_index)
            }
        });
    write_view(output, target.map(TargetInfo::from))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_release_step_at(
    plan: Option<&ReleasePlan>,
    stage_index: usize,
    step_index: usize,
    output: Out<'_, StepInfo>,
) -> bool {
    let step = stage(plan, stage_index).and_then(|stage| stage.steps.get(step_index));
    write_view(
        output,
        step.map(|step| StepInfo {
            object: (&step.id).into(),
            activation: step.activation,
            requires_count: step.requires.len(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_release_dependency_at(
    plan: Option<&ReleasePlan>,
    stage_index: usize,
    step_index: usize,
    dependency_index: usize,
    output: Out<'_, PlanObject>,
) -> bool {
    let dependency = stage(plan, stage_index)
        .and_then(|stage| stage.steps.get(step_index))
        .and_then(|step| step.requires.get(dependency_index));
    write_view(output, dependency.map(PlanObject::from))
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_conf_tree::value::ObjectPath;
use bigip_control::lifecycle::{Kind, ObjectId};

use crate::ffi::{Bytes, Result};

/// The numbers of the object kinds in `bigip/model.h`. Zero means that there is no
/// object.
#[derive(Clone, Copy)]
#[repr(u32)]
enum ObjectKind {
    Virtual = 1,
    Pool,
    Monitor,
    Rule,
    DnsPool,
    WideIp,
    DnsServerVirtual,
    Profile,
    FirewallPolicy,
    WafPolicy,
}

impl From<Kind> for ObjectKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Virtual => Self::Virtual,
            Kind::Pool => Self::Pool,
            Kind::Monitor => Self::Monitor,
            Kind::Rule => Self::Rule,
            Kind::DnsPool => Self::DnsPool,
            Kind::WideIp => Self::WideIp,
            Kind::DnsServerVirtual => Self::DnsServerVirtual,
            Kind::Profile => Self::Profile,
            Kind::FirewallPolicy => Self::FirewallPolicy,
            Kind::WafPolicy => Self::WafPolicy,
        }
    }
}

/// The kinds that a caller can read by name. The others only occur in plans.
const READABLE: [Kind; 6] = [
    Kind::Virtual,
    Kind::Pool,
    Kind::Monitor,
    Kind::Rule,
    Kind::DnsPool,
    Kind::WideIp,
];

/// The number is a `u32` and not an [`ObjectKind`], because C can send a number
/// that has no kind.
pub fn object_id(path: &ObjectPath, kind: u32, authority: &str) -> Result<ObjectId> {
    let kind = READABLE
        .into_iter()
        .find(|&readable| ObjectKind::from(readable) as u32 == kind)
        .ok_or("unknown managed object kind")?;
    Ok(ObjectId {
        authority: authority.into(),
        partition: path.partition().short_name().into(),
        kind,
        name: path.to_string(),
    })
}

#[derive(Default)]
#[repr(C)]
pub struct PlanObject {
    authority: Bytes,
    partition: Bytes,
    kind: u32,
    name: Bytes,
}

impl From<&ObjectId> for PlanObject {
    fn from(id: &ObjectId) -> Self {
        Self {
            authority: id.authority.as_bytes().into(),
            partition: id.partition.as_bytes().into(),
            kind: ObjectKind::from(id.kind) as u32,
            name: id.name.as_bytes().into(),
        }
    }
}

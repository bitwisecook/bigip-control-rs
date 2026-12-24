// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The software of a device, and what its account can see, as structs.

use std::ffi::{CString, c_char};

use crate::ffi::Out;

use super::call::{CallHandle, wait};
use super::device::DeviceHandle;
use super::error::{ErrorOut, invalid, status, text};

/// `bigip_software`, followed by the text that it lends.
#[repr(C)]
pub struct Software {
    version: *const c_char,
    build: *const c_char,
    texts: [CString; 2],
}

/// Reads the version and the build of a device.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_software_read(
    device: Option<&DeviceHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<Software>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let device = device.device.clone();
        let found = wait(call, || None, move |call| device.identity(call))?;
        let texts = [text(&found.version), text(&found.build)];
        Ok(Software {
            version: texts[0].as_ptr(),
            build: texts[1].as_ptr(),
            texts,
        })
    })
}

/// Frees the software of a device with its text. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_software_free(_: Option<Box<Software>>) {}

/// `bigip_partition_role`.
#[repr(C)]
pub struct PartitionRole {
    partition: *const c_char,
    role: *const c_char,
}

/// `bigip_access`, followed by the text that it lends.
#[repr(C)]
pub struct Access {
    account: *const c_char,
    shell: *const c_char,
    roles: *const PartitionRole,
    role_count: usize,
    sees_all_partitions: bool,
    rows: Vec<PartitionRole>,
    texts: Vec<CString>,
}

/// Reads what the account of a device can see. Each text is NULL for a device
/// without an account.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_access_read(
    device: Option<&DeviceHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<Access>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let device = device.device.clone();
        let found = wait(call, || None, move |call| device.access(call))?;
        let mut texts = Vec::new();
        // The buffer of a CString does not move with it.
        let mut lend = |value: &str| {
            let value = text(value);
            let pointer = value.as_ptr();
            texts.push(value);
            pointer
        };
        let mut access = Access {
            account: std::ptr::null(),
            shell: std::ptr::null(),
            roles: std::ptr::null(),
            role_count: 0,
            sees_all_partitions: false,
            rows: Vec::new(),
            texts: Vec::new(),
        };
        if let Some(found) = found {
            access.account = lend(&found.account.name);
            access.shell = lend(found.shell.as_str());
            for (partition, role) in &found.roles {
                access.rows.push(PartitionRole {
                    partition: lend(&partition.to_string()),
                    role: lend(&role.to_string()),
                });
            }
            access.sees_all_partitions = found.sees_all_partitions();
        }
        access.roles = access.rows.as_ptr();
        access.role_count = access.rows.len();
        access.texts = texts;
        Ok(access)
    })
}

/// Frees the access of an account with its text. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_access_free(_: Option<Box<Access>>) {}

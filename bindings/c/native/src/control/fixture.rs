// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The fixture device, for tests.

use std::ffi::c_char;

use bigip_control::Call;
use bigip_control::transport::HttpExchange;

use crate::driver::{Answer, MessageView, answer_with, request_of};
use crate::ffi::{Out, array};

use super::error::{ErrorOut, Outcome, invalid, status};
use super::value::text_in;
/// A device in memory, for tests.
pub struct FixtureDevice(pub(super) bigip_transport_fixture::Device);

/// A member of a pool of the fixture.
#[repr(C)]
pub struct FixtureMember {
    name: *const c_char,
    ratio: i64,
}

/// A fixture device with one pool and its members.
///
/// # Safety
/// The pool and each member name are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_pool(
    pool: *const c_char,
    members: *const FixtureMember,
    member_count: usize,
    out: Out<'_, Option<Box<FixtureDevice>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises readable input.
        let (pool, members) = unsafe {
            (
                text_in(pool, "pool")?,
                array(members, member_count, "invalid members")
                    .map_err(|e| invalid(e.to_string()))?,
            )
        };
        let members = members
            .iter()
            // SAFETY: each name is readable.
            .map(|m| Ok((unsafe { text_in(m.name, "member") }?, m.ratio)))
            .collect::<Outcome<Vec<_>>>()?;
        Ok(FixtureDevice(bigip_transport_fixture::Device::with_pool(
            pool, &members,
        )))
    })
}

/// Adds a DNS wide IP with one enabled pool and one disabled pool.
///
/// # Safety
/// The three names must be readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_add_wide_ip(
    device: Option<&FixtureDevice>,
    wide_ip: *const c_char,
    enabled: *const c_char,
    disabled: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    super::error::done(error, || {
        let device = device.ok_or_else(|| invalid("missing fixture device"))?;
        // SAFETY: all names are readable for the call.
        let (wide_ip, enabled, disabled) = unsafe {
            (
                text_in(wide_ip, "wide IP")?,
                text_in(enabled, "enabled pool")?,
                text_in(disabled, "disabled pool")?,
            )
        };
        device
            .0
            .add_wide_ip(wide_ip, &[(enabled, true), (disabled, false)]);
        Ok(())
    })
}

/// A copy of the fixture that verifies its transport, so it carries secrets.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_device_verified(
    device: Option<&FixtureDevice>,
) -> Option<Box<FixtureDevice>> {
    device.map(|d| Box::new(FixtureDevice(d.0.clone().verified())))
}

/// Adds an HTTP monitor.
///
/// # Safety
/// The name is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_add_monitor(
    device: Option<&FixtureDevice>,
    name: *const c_char,
    interval: i64,
) -> bool {
    // SAFETY: the caller promises a readable string.
    let (Some(device), Ok(name)) = (device, unsafe { text_in(name, "name") }) else {
        return false;
    };
    device.0.add_monitor(name, interval);
    true
}

/// Adds an access profile, applied, with a policy of two items: `<profile>_ent`
/// with the caption `Start`, and `<profile>_end` with `Allow`. A change of an
/// item is an apply cycle, so with another change it makes a switch.
///
/// # Safety
/// The profile is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_add_portal(
    device: Option<&FixtureDevice>,
    profile: *const c_char,
) -> bool {
    // SAFETY: the caller promises a readable string.
    let (Some(device), Ok(profile)) = (device, unsafe { text_in(profile, "profile") }) else {
        return false;
    };
    let (entry, end) = (format!("{profile}_ent"), format!("{profile}_end"));
    device.0.add_access_profile(profile, 1);
    device.0.add_access_policy(
        profile,
        &format!("{profile}_ap"),
        &[(&entry, "Start"), (&end, "Allow")],
    );
    true
}

/// Adds a virtual server that uses the profile, so traffic uses it.
///
/// # Safety
/// Both are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_serve(
    device: Option<&FixtureDevice>,
    virtual_server: *const c_char,
    profile: *const c_char,
) -> bool {
    // SAFETY: the caller promises readable strings.
    let texts = unsafe {
        (
            text_in(virtual_server, "virtual"),
            text_in(profile, "profile"),
        )
    };
    let (Some(device), (Ok(virtual_server), Ok(profile))) = (device, texts) else {
        return false;
    };
    device
        .0
        .add_virtual(virtual_server, &["/Common/http", profile]);
    true
}

/// The number of profiles of a virtual server.
///
/// # Safety
/// The name is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_virtual_profiles(
    device: Option<&FixtureDevice>,
    virtual_server: *const c_char,
) -> usize {
    // SAFETY: the caller promises a readable string.
    let (Some(device), Ok(name)) = (device, unsafe { text_in(virtual_server, "virtual") }) else {
        return 0;
    };
    device.0.virtual_profiles(name).len()
}

/// The number of lock and token data groups on the device.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_device_locks(device: Option<&FixtureDevice>) -> usize {
    device.map_or(0, |d| {
        d.0.state()
            .data_groups
            .keys()
            .filter(|n| n.contains("bigip_lock_") || n.contains("bigip_held_"))
            .count()
    })
}

/// The ratio of a member, or false if it has none.
///
/// # Safety
/// The pool and the member are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_ratio(
    device: Option<&FixtureDevice>,
    pool: *const c_char,
    member: *const c_char,
    ratio: Out<'_, i64>,
) -> bool {
    // SAFETY: the caller promises readable strings.
    let (Ok(pool), Ok(member)) = (unsafe { (text_in(pool, "pool"), text_in(member, "member")) })
    else {
        return false;
    };
    let (Some(value), Some(out)) = (device.and_then(|d| d.0.ratio(pool, member)), ratio) else {
        return false;
    };
    out.write(value);
    true
}

/// True once a monitor has a password. The fixture never gives it back.
///
/// # Safety
/// The monitor is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_has_password(
    device: Option<&FixtureDevice>,
    monitor: *const c_char,
) -> bool {
    // SAFETY: the caller promises a readable string.
    let (Some(device), Ok(monitor)) = (device, unsafe { text_in(monitor, "monitor") }) else {
        return false;
    };
    device
        .0
        .state()
        .monitors
        .get(monitor)
        .is_some_and(|m| m.password.is_some())
}

/// The number of commits that the device applied.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_device_commits(device: Option<&FixtureDevice>) -> u32 {
    device.map_or(0, |d| d.0.state().commits)
}

/// The number of requests that changed the device: each that is not a GET.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_device_writes(device: Option<&FixtureDevice>) -> usize {
    device.map_or(0, |d| {
        d.0.state().log.iter().filter(|(m, _)| m != "GET").count()
    })
}

/// Answers one request, as a driver of the program sends it, so a test
/// driver can give the fixture its requests.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_device_answer(
    device: Option<&FixtureDevice>,
    message: Option<&MessageView>,
    answer: Option<&mut Answer>,
) -> bool {
    let (Some(device), Some(message), Some(answer)) = (device, message, answer) else {
        return false;
    };
    // SAFETY: the library lends the message for this call.
    let Ok(request) = (unsafe { request_of(message) }) else {
        return false;
    };
    match device.0.exchange(&Call::new(), &request) {
        Ok(reply) => answer_with(answer, &reply),
        Err(_) => false,
    }
}

/// Sends one request to the fixture and gives its reply as a response, so a
/// test driver can forward a request and return the reply as its own. Free
/// it with `bigip_rest_response_free()`.
///
/// # Safety
/// The message is readable, as the library lends it to a driver function.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_exchange(
    device: Option<&FixtureDevice>,
    message: Option<&MessageView>,
    out: Out<'_, Option<Box<crate::rest::RestResponse>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing fixture"))?;
        let message = message.ok_or_else(|| invalid("missing request"))?;
        // SAFETY: the caller promises a readable message.
        let request = unsafe { request_of(message) }.map_err(|e| invalid(e.to_string()))?;
        let reply = device.0.exchange(&Call::new(), &request)?;
        crate::rest::RestResponse::of(reply).map_err(|e| invalid(e.to_string()))
    })
}

/// Frees a fixture. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_device_free(_: Option<Box<FixtureDevice>>) {}

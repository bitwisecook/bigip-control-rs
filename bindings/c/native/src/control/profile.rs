// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Profiles and providers.

use std::ffi::c_char;
use std::sync::Arc;

use bigip_control::blocking::{Profile, Providers};
use bigip_control::transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_control::{Call, Class, Delivery, Problem};

use crate::driver::Driver;
use crate::ffi::{Bytes, Out, array};
use crate::resolver::Resolver;

use super::error::{ErrorOut, Outcome, done, invalid, status};
use super::fixture::FixtureDevice;
use super::value::text_in;
/// The profiles of an adaptor, keyed by authority.
#[derive(Default)]
pub struct Profiles(pub(super) Vec<(String, Profile)>);

/// A REST driver of the program, as a transport of the core.
struct Exchange(Driver);

impl HttpExchange for Exchange {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        self.0.exchange(request).map_err(|_| {
            Problem::new(
                Class::Unavailable,
                "bigip.driver.failed",
                "the function of the driver gave no answer",
            )
            .delivered(Delivery::MaybeDelivered)
        })
    }

    fn protects_secrets(&self) -> bool {
        self.0.verifies_tls()
    }
}

/// Makes an empty set of profiles.
#[unsafe(no_mangle)]
#[expect(
    clippy::unnecessary_box_returns,
    reason = "C gets a pointer that it frees"
)]
pub extern "C" fn bigip_profiles_new() -> Box<Profiles> {
    Box::default()
}

/// Frees profiles. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_profiles_free(_: Option<Box<Profiles>>) {}

/// Adds iControl REST through a driver of the program for an authority.
///
/// # Safety
/// The authority is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_profiles_add_driver(
    profiles: Option<&mut Profiles>,
    authority: *const c_char,
    driver: Option<&Driver>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let profiles = profiles.ok_or_else(|| invalid("missing profiles"))?;
        // SAFETY: the caller promises a readable string.
        let authority = unsafe { text_in(authority, "authority") }?;
        let driver = driver.ok_or_else(|| invalid("missing driver"))?.clone();
        profiles
            .0
            .push((authority.into(), Profile::rest(Exchange(driver))));
        Ok(())
    })
}

/// Adds an archive (UCS or SCF) from bytes for an authority. Read-only.
///
/// # Safety
/// The texts are readable C strings, and the bytes are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_profiles_add_archive(
    profiles: Option<&mut Profiles>,
    authority: *const c_char,
    name: *const c_char,
    content: Bytes,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let profiles = profiles.ok_or_else(|| invalid("missing profiles"))?;
        // SAFETY: the caller promises readable strings and bytes.
        let (authority, name, content) = unsafe {
            (
                text_in(authority, "authority")?,
                text_in(name, "name")?,
                content.readable().map_err(|e| invalid(e.to_string()))?,
            )
        };
        profiles.0.push((
            authority.into(),
            Profile::archive(bigip_control::transport::file::Bytes::new(
                name,
                content.to_vec(),
            )),
        ));
        Ok(())
    })
}

/// Adds the fixture device, for tests, for an authority.
///
/// # Safety
/// The authority is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_profiles_add_fixture(
    profiles: Option<&mut Profiles>,
    authority: *const c_char,
    device: Option<&FixtureDevice>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let profiles = profiles.ok_or_else(|| invalid("missing profiles"))?;
        // SAFETY: the caller promises a readable string.
        let authority = unsafe { text_in(authority, "authority") }?;
        let device = device.ok_or_else(|| invalid("missing fixture"))?;
        profiles
            .0
            .push((authority.into(), Profile::rest(device.0.clone())));
        Ok(())
    })
}

/// One way to reach a device, before it goes into the profiles.
pub struct ProfileHandle(Profile);

/// iControl REST through a driver of the program, as a profile value.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_profile_driver(
    driver: Option<&Driver>,
    out: Out<'_, Option<Box<ProfileHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let driver = driver.ok_or_else(|| invalid("missing driver"))?.clone();
        Ok(ProfileHandle(Profile::rest(Exchange(driver))))
    })
}

/// iControl REST of the fixture device, as a profile value.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_profile_fixture(
    device: Option<&FixtureDevice>,
    out: Out<'_, Option<Box<ProfileHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing fixture"))?;
        Ok(ProfileHandle(Profile::rest(device.0.clone())))
    })
}

/// tmsh of the fixture device, as a profile value.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_profile_fixture_tmsh(
    device: Option<&FixtureDevice>,
    out: Out<'_, Option<Box<ProfileHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing fixture"))?;
        Ok(ProfileHandle(Profile::tmsh(device.0.clone())))
    })
}

/// One device through more than one driver, in this order. A read uses the
/// next driver only when the one before it did not send; a write goes
/// through the first driver that carries the whole change. The parts stay
/// the caller's.
///
/// # Safety
/// The array has `count` readable profile pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_profile_ordered(
    parts: *const Option<&ProfileHandle>,
    count: usize,
    out: Out<'_, Option<Box<ProfileHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises `count` readable pointers.
        let parts = unsafe { array(parts, count, "invalid list of profiles") }
            .map_err(|e| invalid(e.to_string()))?;
        let parts = parts
            .iter()
            .map(|p| {
                p.map(|p| p.0.clone())
                    .ok_or_else(|| invalid("missing profile"))
            })
            .collect::<Outcome<Vec<_>>>()?;
        Ok(ProfileHandle(Profile::ordered(parts)))
    })
}

/// Frees a profile value. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_profile_free(_: Option<Box<ProfileHandle>>) {}

/// Adds a profile value for an authority. The profile stays the caller's.
///
/// # Safety
/// The authority is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_profiles_add(
    profiles: Option<&mut Profiles>,
    authority: *const c_char,
    profile: Option<&ProfileHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let profiles = profiles.ok_or_else(|| invalid("missing profiles"))?;
        // SAFETY: the caller promises a readable string.
        let authority = unsafe { text_in(authority, "authority") }?;
        let profile = profile.ok_or_else(|| invalid("missing profile"))?;
        profiles.0.push((authority.into(), profile.0.clone()));
        Ok(())
    })
}

/// The providers of an adaptor: the journal and the resolver of secrets.
pub struct ProvidersHandle(pub(super) Providers);

/// Providers with a journal in memory, which ends with the process.
#[unsafe(no_mangle)]
#[expect(
    clippy::unnecessary_box_returns,
    reason = "C gets a pointer that it frees"
)]
pub extern "C" fn bigip_providers_in_memory() -> Box<ProvidersHandle> {
    Box::new(ProvidersHandle(Providers::in_memory()))
}

/// Providers with a durable journal in a directory.
///
/// # Safety
/// The directory is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_providers_journal(
    directory: *const c_char,
    out: Out<'_, Option<Box<ProvidersHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises a readable string.
        let directory = unsafe { text_in(directory, "directory") }?;
        Ok(ProvidersHandle(Providers::journal(directory)?))
    })
}

/// Gives the providers a resolver of secrets. The driver calls it just
/// before the send.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_providers_set_secrets(
    providers: Option<&mut ProvidersHandle>,
    resolver: Option<&Resolver>,
) -> bool {
    let (Some(providers), Some(resolver)) = (providers, resolver) else {
        return false;
    };
    providers.0 = providers.0.clone().secrets(Arc::new(resolver.clone()));
    true
}

/// Frees providers. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_providers_free(_: Option<Box<ProvidersHandle>>) {}

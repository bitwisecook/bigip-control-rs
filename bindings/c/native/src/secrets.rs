// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    error::Error,
    ffi::{CStr, CString, NulError, c_char},
    ptr, result,
};

use bigip_control::{
    estate::{Manifest, Plan},
    secret::{
        FormatError, SecretAgent, SecretError, SecretLookup, SecretMap, SecretToken, SecretValue,
        SecretWriteError,
    },
};

use crate::{
    ffi::{Bytes, Out, OwnedText, Result, array, borrowed, reply, string, write_view},
    resolver::{NoValue, Resolver},
};

/// The code of each reason is its index here plus one. The last one is for an
/// argument that is not correct.
const REASONS: [&CStr; 15] = [
    c"unknown_secret",
    c"unknown_source",
    c"not_allowed",
    c"invalid_location",
    c"invalid_token",
    c"no_resolver",
    c"not_found",
    c"resolver_failed",
    c"invalid_value",
    c"not_written",
    c"refused",
    c"uncertain",
    c"unconfirmed",
    c"not_encrypted",
    c"invalid_argument",
];

fn reason_code(name: &str) -> u32 {
    let index = REASONS
        .iter()
        .position(|reason| reason.to_bytes() == name.as_bytes())
        .unwrap_or(REASONS.len() - 1);
    u32::try_from(index + 1).unwrap_or_default()
}

fn reason(error: &(dyn Error + 'static)) -> &'static str {
    if let Some(error) = error.downcast_ref::<SecretError>() {
        error.reason()
    } else if let Some(error) = error.downcast_ref::<SecretWriteError>() {
        error.reason()
    } else if let Some(error) = error.downcast_ref::<NoValue>() {
        error.reason
    } else if error.is::<FormatError>() {
        "invalid_token"
    } else {
        "invalid_argument"
    }
}

/// Returns the name of a reason. Null means that there is no such reason.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_secret_reason_name(reason: u32) -> *const c_char {
    usize::try_from(reason)
        .ok()
        .and_then(|reason| REASONS.get(reason.checked_sub(1)?))
        .map_or(ptr::null(), |name| name.as_ptr())
}

#[repr(C)]
pub struct TokenInput {
    secret: *const c_char,
    source: *const c_char,
    version: *const c_char,
}

impl TokenInput {
    /// # Safety
    /// Each non-null string must be a readable C string.
    pub unsafe fn token(&self) -> Result<SecretToken> {
        // SAFETY: the caller has the same obligation.
        let secret = unsafe { string(self.secret) }?;
        let token = if self.source.is_null() {
            SecretToken::new(secret)
        } else {
            // SAFETY: the caller has the same obligation.
            SecretToken::at(unsafe { string(self.source) }?, secret)
        }?;
        if self.version.is_null() {
            return Ok(token);
        }
        // SAFETY: the caller has the same obligation.
        let version = unsafe { string(self.version) }?;
        Ok(token.with_version(version)?)
    }
}

/// Does the work of one request, and writes the reason if it fails.
pub fn answer<T>(
    output: Out<'_, u32>,
    error: Out<'_, OwnedText>,
    run: impl FnOnce() -> Result<T>,
) -> Option<Box<T>> {
    let mut code = reason_code("invalid_argument");
    let value = reply(error, "secret request failed", || {
        run().inspect_err(|error| code = reason_code(reason(&**error)))
    });
    if let Some(output) = output {
        output.write(if value.is_some() { 0 } else { code });
    }
    value
}

pub struct SecretMapHandle {
    map: SecretMap,
    sources: Vec<(CString, CString)>,
    names: Vec<CString>,
    json: CString,
}

#[repr(C)]
pub struct SourceView {
    name: *const c_char,
    kind: *const c_char,
}

/// # Safety
/// A non-null text must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_map_parse(
    text: *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<SecretMapHandle>> {
    reply(error, "secret map parser failed", || {
        // SAFETY: the caller passes a readable C string.
        let map: SecretMap = unsafe { string(text) }?.parse()?;
        Ok(SecretMapHandle {
            sources: map
                .sources()
                .map(|(name, kind)| Ok((CString::new(name)?, CString::new(kind)?)))
                .collect::<result::Result<_, NulError>>()?,
            names: map
                .names()
                .map(CString::new)
                .collect::<result::Result<_, NulError>>()?,
            json: CString::new(serde_json::to_string(&map)?)?,
            map,
        })
    })
}

/// Releases a map. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_secret_map_free(_: Option<Box<SecretMapHandle>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_secret_map_source_at(
    map: Option<&SecretMapHandle>,
    index: usize,
    output: Out<'_, SourceView>,
) -> bool {
    let view = map
        .and_then(|map| map.sources.get(index))
        .map(|(name, kind)| SourceView {
            name: name.as_ptr(),
            kind: kind.as_ptr(),
        });
    write_view(output, view)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_secret_map_name_at(
    map: Option<&SecretMapHandle>,
    index: usize,
) -> *const c_char {
    borrowed(map.and_then(|map| map.names.get(index)))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_secret_map_json(map: Option<&SecretMapHandle>) -> *const c_char {
    borrowed(map.map(|map| &map.json))
}

#[repr(C)]
pub struct Setting {
    name: *const c_char,
    value: *const c_char,
}

/// The strings belong to the caller, or to the [`Lookup`] around this view.
#[repr(C)]
pub struct LookupView {
    source: *const c_char,
    kind: *const c_char,
    location: *const c_char,
    version: *const c_char,
    application: *const c_char,
    settings: *const Setting,
    setting_count: usize,
}

impl LookupView {
    /// A field that is null is empty, as in a lookup without a map.
    ///
    /// # Safety
    /// Each non-null string must be a readable C string, and the array must have
    /// `setting_count` values.
    pub unsafe fn read(&self) -> Result<SecretLookup> {
        let text = |field: *const c_char| -> Result<String> {
            if field.is_null() {
                return Ok(String::new());
            }
            // SAFETY: the caller has the same obligation.
            Ok(unsafe { string(field) }?.into())
        };
        // SAFETY: the caller has the same obligation.
        let settings = unsafe { array(self.settings, self.setting_count, "invalid settings") }?;
        // Only a token can make a lookup, and then each field gets its own text.
        let mut lookup = SecretLookup::from(&SecretToken::new("secret")?);
        // SAFETY: the caller has the same obligation.
        lookup.location = unsafe { string(self.location) }?.into();
        lookup.source = text(self.source)?;
        lookup.kind = text(self.kind)?;
        lookup.version = (!self.version.is_null())
            .then(|| text(self.version))
            .transpose()?;
        lookup.application = text(self.application)?;
        lookup.settings = settings
            .iter()
            .map(|setting| Ok((text(setting.name)?, text(setting.value)?)))
            .collect::<Result<_>>()?;
        Ok(lookup)
    }
}

/// The view is the first field, so a pointer to this is a pointer to the view.
#[repr(C)]
pub struct Lookup {
    pub view: LookupView,
    _settings: Vec<Setting>,
    _texts: Vec<CString>,
}

impl TryFrom<&SecretLookup> for Lookup {
    type Error = NulError;

    fn try_from(lookup: &SecretLookup) -> result::Result<Self, NulError> {
        let mut texts = Vec::new();
        // The text stays at the same address when the vector moves the string.
        let mut own = |text: &str| {
            let text = CString::new(text)?;
            let address = text.as_ptr();
            texts.push(text);
            Ok::<_, NulError>(address)
        };
        let settings = lookup
            .settings
            .iter()
            .map(|(name, value)| {
                Ok(Setting {
                    name: own(name)?,
                    value: own(value)?,
                })
            })
            .collect::<result::Result<Vec<_>, NulError>>()?;
        let view = LookupView {
            source: own(&lookup.source)?,
            kind: own(&lookup.kind)?,
            location: own(&lookup.location)?,
            version: match &lookup.version {
                Some(version) => own(version)?,
                None => ptr::null(),
            },
            application: own(&lookup.application)?,
            settings: settings.as_ptr(),
            setting_count: settings.len(),
        };
        Ok(Self {
            view,
            _settings: settings,
            _texts: texts,
        })
    }
}

/// # Safety
/// The application and each non-null string of the token must be readable C
/// strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_map_lookup(
    map: Option<&SecretMapHandle>,
    application: *const c_char,
    token: Option<&TokenInput>,
    reason: Out<'_, u32>,
    error: Out<'_, OwnedText>,
) -> Option<Box<Lookup>> {
    answer(reason, error, || {
        let map = map.ok_or("missing secret map")?;
        // SAFETY: the caller passes a readable C string.
        let application = unsafe { string(application) }?;
        // SAFETY: the caller passes readable C strings.
        let token = unsafe { token.ok_or("missing secret token")?.token() }?;
        let lookup = map
            .map
            .lookup(application, &token)
            .map_err(SecretError::from)?;
        Ok(Lookup::try_from(&lookup)?)
    })
}

/// Releases a lookup. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_secret_lookup_free(_: Option<Box<Lookup>>) {}

/// # Safety
/// The lookup must have readable settings. A non-null name must be a readable C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_lookup_setting(
    lookup: Option<&LookupView>,
    name: *const c_char,
) -> *const c_char {
    let find = || {
        let lookup = lookup?;
        // SAFETY: the caller passes a readable C string.
        let name = unsafe { string(name) }.ok()?;
        // SAFETY: the array has `setting_count` values.
        let settings = unsafe { array(lookup.settings, lookup.setting_count, "settings") }.ok()?;
        settings
            .iter()
            // SAFETY: the names of a lookup are C strings.
            .find(|setting| unsafe { string(setting.name) }.is_ok_and(|text| text == name))
            .map(|setting| setting.value)
    };
    find().unwrap_or(ptr::null())
}

#[repr(C)]
pub struct AgentResolver<'a> {
    kind: *const c_char,
    resolver: Option<&'a Resolver>,
}

/// # Safety
/// The array must have `count` values. Each kind must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_agent_new(
    map: Option<&SecretMapHandle>,
    resolvers: *const AgentResolver<'_>,
    count: usize,
    error: Out<'_, OwnedText>,
) -> Option<Box<SecretAgent>> {
    reply(error, "secret agent failed", || {
        let map = map.ok_or("missing secret map")?.map.clone();
        // SAFETY: the caller passes an array of this size.
        let resolvers = unsafe { array(resolvers, count, "invalid array of secret resolvers") }?;
        resolvers
            .iter()
            .try_fold(SecretAgent::new(map), |agent, input| {
                // SAFETY: the caller passes a readable C string.
                let kind = unsafe { string(input.kind) }?;
                let resolver = input.resolver.ok_or("missing secret resolver")?;
                Ok(agent.with_resolver(kind, resolver.clone()))
            })
    })
}

/// # Safety
/// The application must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_agent_for_application(
    agent: Option<&SecretAgent>,
    application: *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<Resolver>> {
    reply(error, "secret resolver failed", || {
        let agent = agent.ok_or("missing secret agent")?;
        // SAFETY: the caller passes a readable C string.
        let application = unsafe { string(application) }?;
        Ok(Resolver::new(agent.for_application(application)))
    })
}

/// Releases an agent. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_secret_agent_free(_: Option<Box<SecretAgent>>) {}

/// # Safety
/// The application and each non-null string of the token must be readable C
/// strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_agent_get(
    agent: Option<&SecretAgent>,
    application: *const c_char,
    token: Option<&TokenInput>,
    reason: Out<'_, u32>,
    error: Out<'_, OwnedText>,
) -> Option<Box<SecretValue>> {
    answer(reason, error, || {
        let agent = agent.ok_or("missing secret agent")?;
        // SAFETY: the caller passes a readable C string.
        let application = unsafe { string(application) }?;
        // SAFETY: the caller passes readable C strings.
        let token = unsafe { token.ok_or("missing secret token")?.token() }?;
        Ok(agent.get(application, &token)?)
    })
}

/// # Safety
/// As for [`bigip_secret_agent_get`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_agent_check(
    agent: Option<&SecretAgent>,
    application: *const c_char,
    token: Option<&TokenInput>,
    reason: Out<'_, u32>,
    error: Out<'_, OwnedText>,
) -> bool {
    // SAFETY: the caller has the same obligation.
    unsafe { bigip_secret_agent_get(agent, application, token, reason, error) }.is_some()
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_secret_value_bytes(value: Option<&SecretValue>) -> Bytes {
    value.map_or_default(|value| value.reveal().into())
}

/// Overwrites and releases a value. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_secret_value_free(_: Option<Box<SecretValue>>) {}

struct EstateSecret {
    authority: CString,
    secret: CString,
    source: Option<CString>,
    version: Option<CString>,
}

pub struct EstateSecrets {
    application: CString,
    secrets: Vec<EstateSecret>,
}

#[repr(C)]
pub struct EstateSecretView {
    authority: *const c_char,
    token: TokenInput,
}

/// # Safety
/// The manifest must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_secrets_new(
    manifest: Bytes,
    error: Out<'_, OwnedText>,
) -> Option<Box<EstateSecrets>> {
    reply(error, "estate secrets failed", || {
        // SAFETY: the caller has the same obligation.
        let manifest: Manifest = serde_json::from_slice(unsafe { manifest.readable() }?)?;
        let application = CString::new(manifest.application.clone())?;
        let plan = Plan::build(manifest)?;
        let mut secrets = Vec::new();
        for (authority, tokens) in plan.secrets() {
            for token in tokens {
                secrets.push(EstateSecret {
                    authority: CString::new(authority)?,
                    secret: CString::new(token.reference())?,
                    source: token.source().map(CString::new).transpose()?,
                    version: token.version().map(CString::new).transpose()?,
                });
            }
        }
        Ok(EstateSecrets {
            application,
            secrets,
        })
    })
}

/// Releases the list. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_secrets_free(_: Option<Box<EstateSecrets>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_secrets_application(
    secrets: Option<&EstateSecrets>,
) -> *const c_char {
    borrowed(secrets.map(|secrets| &secrets.application))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_secret_at(
    secrets: Option<&EstateSecrets>,
    index: usize,
    output: Out<'_, EstateSecretView>,
) -> bool {
    let view = secrets
        .and_then(|secrets| secrets.secrets.get(index))
        .map(|item| EstateSecretView {
            authority: item.authority.as_ptr(),
            token: TokenInput {
                secret: item.secret.as_ptr(),
                source: borrowed(item.source.as_ref()),
                version: borrowed(item.version.as_ref()),
            },
        });
    write_view(output, view)
}

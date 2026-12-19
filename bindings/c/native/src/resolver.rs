// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    error::Error,
    ffi::{c_char, c_int, c_void},
    fmt, result,
    sync::Arc,
};

use bigip_control::{
    Report,
    secret::{
        ArgumentSecretResolver, ChainSecretResolver, DotEnvSecretResolver, EnvSecretResolver,
        KeyValueSecretResolver, ResolverError, SecretError, SecretLookup, SecretResolver,
        SecretValue, resolve,
    },
};

use crate::{
    ffi::{Out, OwnedText, Result, array, reply, string},
    secrets::{Lookup, LookupView, TokenInput, answer},
};

/// A chain, an agent and a writer each keep their own copy of this, so the
/// caller can release a resolver at any time.
#[derive(Clone)]
pub struct Resolver(Arc<dyn SecretResolver>);

impl Resolver {
    pub fn new(resolver: impl SecretResolver + 'static) -> Self {
        Self(Arc::new(resolver))
    }
}

impl SecretResolver for Resolver {
    fn resolve(&self, lookup: &SecretLookup) -> result::Result<Option<SecretValue>, ResolverError> {
        self.0.resolve(lookup)
    }
}

fn make<R: SecretResolver + 'static>(
    error: Out<'_, OwnedText>,
    run: impl FnOnce() -> Result<R>,
) -> Option<Box<Resolver>> {
    reply(error, "secret resolver failed", || run().map(Resolver::new))
}

/// Returns the text before the name of each variable. Null is no text.
///
/// # Safety
/// A non-null prefix must be a readable C string.
unsafe fn prefix<'a>(text: *const c_char) -> Result<&'a str> {
    if text.is_null() {
        return Ok("");
    }
    // SAFETY: the caller has the same obligation.
    unsafe { string(text) }
}

/// # Safety
/// A non-null prefix must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_resolver_env(
    text: *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<Resolver>> {
    make(error, || {
        // SAFETY: the caller has the same obligation.
        Ok(EnvSecretResolver::with_prefix(unsafe { prefix(text) }?))
    })
}

/// # Safety
/// Each non-null string must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_resolver_dotenv(
    path: *const c_char,
    text: *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<Resolver>> {
    make(error, || {
        // SAFETY: the caller has the same obligation.
        let (path, prefix) = unsafe { (string(path)?, prefix(text)?) };
        Ok(DotEnvSecretResolver::new(path).with_prefix(prefix))
    })
}

/// # Safety
/// A non-null path must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_resolver_key_value(
    path: *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<Resolver>> {
    make(error, || {
        // SAFETY: the caller has the same obligation.
        Ok(KeyValueSecretResolver::new(unsafe { string(path) }?))
    })
}

/// # Safety
/// The array must have `count` values, each null or a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_resolver_arguments(
    count: c_int,
    arguments: *const *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<Resolver>> {
    const PROBLEM: &str = "invalid array of arguments";
    make(error, || {
        let count = usize::try_from(count).map_err(|_| PROBLEM)?;
        // SAFETY: the caller passes an array of this size.
        let arguments = unsafe { array(arguments, count, PROBLEM) }?
            .iter()
            .skip(1)
            // SAFETY: the caller passes readable C strings.
            .map(|&argument| unsafe { string(argument) })
            .collect::<Result<Vec<_>>>()?;
        Ok(ArgumentSecretResolver::new(arguments)?)
    })
}

/// # Safety
/// The array must have `count` values, each null or a resolver.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_resolver_chain(
    resolvers: *const Option<&Resolver>,
    count: usize,
    error: Out<'_, OwnedText>,
) -> Option<Box<Resolver>> {
    make(error, || {
        // SAFETY: the caller passes an array of this size.
        let resolvers = unsafe { array(resolvers, count, "invalid array of secret resolvers") }?;
        resolvers
            .iter()
            .try_fold(ChainSecretResolver::new(), |chain, resolver| {
                Ok(chain.then(resolver.ok_or("missing secret resolver")?.clone()))
            })
    })
}

/// The place for the value that a function gives.
#[derive(Default)]
pub struct Answer(Option<SecretValue>);

impl Answer {
    /// The value that the function gave, if any.
    pub fn into_value(self) -> Option<SecretValue> {
        self.0
    }
}

/// # Safety
/// Non-null data must be readable for the length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_answer_set(
    answer: Option<&mut Answer>,
    data: *const c_void,
    length: usize,
) -> bool {
    // SAFETY: the caller has the same obligation.
    let data = unsafe { array(data.cast::<u8>(), length, "invalid secret") };
    let (Some(answer), Ok(data)) = (answer, data) else {
        return false;
    };
    answer.0 = Some(data.to_vec().into());
    true
}

type ResolverFunction = unsafe extern "C" fn(*mut c_void, &LookupView, &mut Answer) -> bool;
type ReleaseFunction = unsafe extern "C" fn(*mut c_void);

/// The function of a C caller, and its context.
struct Callback {
    resolve: ResolverFunction,
    context: *mut c_void,
    release: Option<ReleaseFunction>,
}

// SAFETY: the header tells the caller that each thread that uses the resolver
// can call the functions with this context.
unsafe impl Send for Callback {}
// SAFETY: as for `Send`.
unsafe impl Sync for Callback {}

impl SecretResolver for Callback {
    fn resolve(&self, lookup: &SecretLookup) -> result::Result<Option<SecretValue>, ResolverError> {
        let lookup = Lookup::try_from(lookup)?;
        let mut answer = Answer::default();
        // SAFETY: the caller of `bigip_secret_resolver_new` keeps the context
        // until this value is dropped.
        if !unsafe { (self.resolve)(self.context, &lookup.view, &mut answer) } {
            return Err("the function of the resolver failed".into());
        }
        Ok(answer.0)
    }
}

impl Drop for Callback {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            // SAFETY: the context is valid until this call, and this is the
            // last use of it.
            unsafe { release(self.context) }
        }
    }
}

/// # Safety
/// The context must stay valid until the library calls `release`. If there is no
/// `release`, it must stay valid until the caller released the resolver and each
/// object that uses it. Each thread that uses the resolver must be able to call
/// the two functions.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_resolver_new(
    resolve: Option<ResolverFunction>,
    context: *mut c_void,
    release: Option<ReleaseFunction>,
    error: Out<'_, OwnedText>,
) -> Option<Box<Resolver>> {
    make(error, || {
        Ok(Callback {
            resolve: resolve.ok_or("missing function of a secret resolver")?,
            context,
            release,
        })
    })
}

/// Releases a resolver. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_secret_resolver_free(_: Option<Box<Resolver>>) {}

/// An answer of a resolver that is not a value, with its reason in C.
///
/// The text never has a value: a built-in resolver does not put one in an error,
/// and the error of a [`Callback`] is always the same.
#[derive(Debug)]
pub struct NoValue {
    pub reason: &'static str,
    text: String,
}

impl fmt::Display for NoValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text)
    }
}

impl Error for NoValue {}

/// # Safety
/// The strings and the settings of the lookup must be readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_resolver_resolve(
    resolver: Option<&Resolver>,
    lookup: Option<&LookupView>,
    reason: Out<'_, u32>,
    error: Out<'_, OwnedText>,
) -> Option<Box<SecretValue>> {
    answer(reason, error, || {
        let resolver = resolver.ok_or("missing secret resolver")?;
        // SAFETY: the caller has the same obligation.
        let lookup = unsafe { lookup.ok_or("missing secret lookup")?.read() }?;
        match resolver.resolve(&lookup) {
            Ok(Some(value)) => Ok(value),
            Ok(None) => Err(NoValue {
                reason: "not_found",
                text: format!("the secret resolver does not have {}", lookup.location),
            }
            .into()),
            // An agent is also a resolver, and its error already has a reason.
            Err(error) if error.is::<SecretError>() => Err(error),
            Err(error) => Err(NoValue {
                reason: "resolver_failed",
                text: Report::new(&*error).to_string(),
            }
            .into()),
        }
    })
}

/// # Safety
/// Each non-null string of the token must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_secret_resolver_get(
    resolver: Option<&Resolver>,
    token: Option<&TokenInput>,
    reason: Out<'_, u32>,
    error: Out<'_, OwnedText>,
) -> Option<Box<SecretValue>> {
    answer(reason, error, || {
        let resolver = resolver.ok_or("missing secret resolver")?;
        // SAFETY: the caller passes readable C strings.
        let token = unsafe { token.ok_or("missing secret token")?.token() }?;
        Ok(resolve(resolver, &token)?)
    })
}

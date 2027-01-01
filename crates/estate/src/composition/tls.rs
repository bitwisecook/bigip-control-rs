// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Pure client TLS composition for the trial. A device pack still has to
//! qualify the profile and verify the referenced material and attachments.

use std::collections::BTreeSet;

use thiserror::Error;

/// Protocol versions supported by the trial client composition.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Protocol {
    Tls12,
    Tls13,
}

/// Independent client identity policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClientAuthentication {
    None,
    Required { trust_handle: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Settings {
    pub protocols: BTreeSet<Protocol>,
    pub client_authentication: ClientAuthentication,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum KeyFamily {
    Rsa,
    Ec,
}

/// A versioned input handle and its already resolved public identity
/// descriptors. Raw private key bytes never form part of composition.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Identity {
    pub material_handle: String,
    pub names: BTreeSet<String>,
    pub family: KeyFamily,
    pub default: bool,
}

/// Effective client-side configuration, independent of how it was composed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Behavior {
    pub settings: Settings,
    pub cipher_policy: String,
    pub identities: BTreeSet<Identity>,
}

/// A profile resolved from an approved immutable installation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Parent {
    pub projection: String,
    pub behavior: Behavior,
    pub permits_child_identity: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum ClientInputs<'a> {
    Parent {
        profile: &'a Parent,
        identities: &'a BTreeSet<Identity>,
    },
    Fragments {
        settings: &'a Settings,
        cipher_policy: &'a str,
        identities: &'a BTreeSet<Identity>,
    },
}

/// Device ownership information to preserve during rendering.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Representation {
    Borrow(String),
    ChildOf(String),
    Owned,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClientProfile {
    pub behavior: Behavior,
    pub representation: Representation,
}

#[derive(Debug, Eq, Error, PartialEq)]
pub enum TlsInputError {
    #[error("the approved parent does not permit a child identity selection")]
    ChildNotPermitted,
    #[error("TLS protocol, cipher or trust settings are incomplete")]
    IncompleteSettings,
    #[error("TLS identity handles or presented names are incomplete or ambiguous")]
    IncompleteIdentity,
    #[error("an intended host is not covered by the presented identities")]
    HostNotCovered,
}

/// Bind client settings, negotiation and identity material. This compares
/// scoped input declarations and leaves native-device qualification to the pack.
///
/// # Errors
///
/// Rejects incomplete settings, uncovered hosts, ambiguous certificates and
/// changes that would require editing a borrowed profile.
pub fn client_profile(
    input: ClientInputs<'_>,
    required_names: &BTreeSet<String>,
) -> Result<ClientProfile, TlsInputError> {
    let (settings, cipher_policy, identities, representation) = match input {
        ClientInputs::Parent {
            profile,
            identities,
        } => {
            if profile.projection.is_empty() {
                return Err(TlsInputError::IncompleteSettings);
            }
            let representation = if &profile.behavior.identities == identities {
                Representation::Borrow(profile.projection.clone())
            } else if profile.permits_child_identity {
                Representation::ChildOf(profile.projection.clone())
            } else {
                return Err(TlsInputError::ChildNotPermitted);
            };
            (
                &profile.behavior.settings,
                profile.behavior.cipher_policy.as_str(),
                identities,
                representation,
            )
        }
        ClientInputs::Fragments {
            settings,
            cipher_policy,
            identities,
        } => (settings, cipher_policy, identities, Representation::Owned),
    };
    if settings.protocols.is_empty()
        || cipher_policy.is_empty()
        || matches!(&settings.client_authentication, ClientAuthentication::Required { trust_handle } if trust_handle.is_empty())
    {
        return Err(TlsInputError::IncompleteSettings);
    }

    let mut handles = BTreeSet::new();
    let mut selections = BTreeSet::new();
    let mut defaults = 0usize;
    for identity in identities {
        defaults += usize::from(identity.default);
        if identity.material_handle.is_empty()
            || !handles.insert(&identity.material_handle)
            || identity.names.is_empty()
        {
            return Err(TlsInputError::IncompleteIdentity);
        }
        for name in &identity.names {
            // The trial supports exact names, so overlapping wildcard selectors
            // cannot be silently assumed equivalent.
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
                || !selections.insert((name.to_ascii_lowercase(), identity.family))
            {
                return Err(TlsInputError::IncompleteIdentity);
            }
        }
    }
    if defaults != 1 {
        return Err(TlsInputError::IncompleteIdentity);
    }
    if required_names.is_empty()
        || required_names.iter().any(|name| {
            !selections
                .iter()
                .any(|(covered, _)| covered.eq_ignore_ascii_case(name))
        })
    {
        return Err(TlsInputError::HostNotCovered);
    }
    Ok(ClientProfile {
        behavior: Behavior {
            settings: settings.clone(),
            cipher_policy: cipher_policy.into(),
            identities: identities.clone(),
        },
        representation,
    })
}

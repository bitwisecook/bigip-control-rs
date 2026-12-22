//! The codecs: one for each driver (rest, tmsh, tmui, archive) and one for
//! each service on a driver (asm, declared, zonerunner). A codec encodes the units of a
//! change for its driver and decodes what the driver reads.

pub mod archive;
pub mod asm;
pub mod declared;
pub(crate) mod extensions;
pub(crate) mod iapps;
pub(crate) mod iapps_lx;
pub(crate) mod onboarding;
pub mod rest;
pub mod tmsh;
pub mod tmui;
pub mod zonerunner;

/// The entries of a DNS object that the catalogue has only as text: the native
/// field and the kind of each entry. Each codec reads them as parts.
pub(crate) fn dns_entries(kind: &bigip_object::Kind) -> Option<(&'static str, bigip_object::Kind)> {
    let path = kind.path();
    let field = match path.split('/').collect::<Vec<_>>()[..] {
        ["gtm", "server"] => "virtual-servers",
        ["gtm", "pool", _] => "members",
        ["gtm", "wideip", _] => "pools",
        _ => return None,
    };
    Some((field, bigip_object::Kind::new(&format!("{path}/{field}"))))
}

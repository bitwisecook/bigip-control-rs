//! The codecs: one for each driver (rest, tmsh, tmui, archive) and one for
//! each service on a driver (asm, declared, zonerunner). A codec encodes the units of a
//! change for its driver and decodes what the driver reads.

pub mod archive;
pub mod asm;
pub mod declared;
mod exact;
pub(crate) mod extensions;
pub(crate) mod iapps;
pub(crate) mod iapps_lx;
pub(crate) mod onboarding;
pub mod rest;
pub mod tmsh;
pub mod tmui;
pub mod zonerunner;

use bigip_object::{Field, Form, Kind};

/// The kinds whose objects are in no partition, among those that a field of
/// the catalogue refers to. A bare name of one, such as `1.1`, is its full name.
const NO_FOLDER: [&str; 2] = ["net/interface", "asm/signature-sets"];

fn in_no_folder(kinds: &[Kind]) -> bool {
    !kinds.is_empty() && kinds.iter().all(|kind| NO_FOLDER.contains(&&*kind.path()))
}

/// True for the text of a reference that has a name without its folder. A
/// device gives full paths, so nothing shows which folder completes the name.
pub(crate) fn is_short(field: &Field, text: &str) -> bool {
    let short = |name: &str| {
        !name.starts_with('/')
            && !matches!(name, "" | "none")
            && !field.keywords.iter().any(|word| **word == *name)
    };
    match &field.form {
        Form::Monitors(_) => text
            .split(|c: char| c.is_whitespace() || matches!(c, '{' | '}'))
            .filter(|word| !matches!(*word, "and" | "min" | "of" | "default"))
            .any(|word| short(word) && !word.bytes().all(|byte| byte.is_ascii_digit())),
        Form::Link(kinds) | Form::Links(kinds) => !in_no_folder(kinds) && short(text),
        _ => false,
    }
}

/// The entries of a DNS object that the catalogue has only as text: the native
/// field and the kind of each entry. Each codec reads them as parts.
pub(crate) fn dns_entries(kind: &Kind) -> Option<(&'static str, Kind)> {
    let path = kind.path();
    let field = match path.split('/').collect::<Vec<_>>()[..] {
        ["gtm", "server"] => "virtual-servers",
        ["gtm", "pool", _] => "members",
        ["gtm", "wideip", _] => "pools",
        _ => return None,
    };
    Some((field, Kind::new(&format!("{path}/{field}"))))
}

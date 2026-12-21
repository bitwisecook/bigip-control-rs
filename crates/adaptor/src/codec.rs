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

//! The codecs: one for each driver (rest, tmsh, tmui, archive) and one for
//! each service on a driver (asm, zonerunner). A codec encodes the units of a
//! change for its driver and decodes what the driver reads.

pub mod archive;
pub mod asm;
pub mod rest;
pub mod tmsh;
pub mod tmui;
pub mod zonerunner;

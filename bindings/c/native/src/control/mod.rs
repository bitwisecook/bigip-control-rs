// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The C ABI of `bigip/control.h`: `bigip_adaptor_open`, a device for each
//! authority, loads into views, and transactions with durable runs and
//! outcomes.
//!
//! Each call returns `BIGIP_OK` or `BIGIP_FAILED`, and gives a
//! `bigip_error` through its last parameter. A handle that a call makes
//! belongs to the caller, who frees it with its own function. A text or a
//! struct that a handle lends stays valid until that handle is freed.

mod abi;
mod account;
mod adaptor;
mod as3;
mod association;
mod cache;
mod call;
mod claim;
mod connection;
mod device;
mod document;
mod error;
mod estate;
mod fixture;
mod generated;
mod http_probe;
mod inventory;
mod key;
mod lent;
mod links;
mod logout;
mod logs;
mod persistence;
mod preview;
pub(crate) mod raw;
mod report;
mod rrd_archive;
mod run;
mod tcp;
mod tls;
mod tls_handshake;
mod tls_inspection;
mod tls_rollout;
mod tls_serving;
mod transaction;
mod ucs_download;
mod value;
mod variables;
mod view;

pub(crate) use call::CallHandle;
pub(crate) use connection::{DriverHandle, Drivers, ProvidersHandle};
pub(crate) use error::ErrorOut;

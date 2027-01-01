// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Transfer exact TCP evidence from the SDK to the Python adaptor.

use bigip_control::{
    Class, DeviceIdentity, Error, Problem,
    blocking::Providers,
    files::Digest,
    stats::tmsh::{
        TcpConnection, TcpListenerOwnership, TcpListenerScope, TcpMatch, TcpOwnerScope, TcpTuple,
        TmshSamples,
    },
    tls::serving::{ListenerProbe, observe_listener},
    transport::https::CaCertificates,
};
use pyo3::{prelude::*, types::PyBytes};

use crate::{
    call::{async_in_sync, wait},
    connection::{PyProviders, PyTmshDriver},
    endpoint::Endpoint,
    error::core,
    exchange::capture,
    tls::unix_ns,
    tls_handshake,
    tls_inspection::{Address, address},
};

type Identity = (String, String, String);
type Endpoints = (Endpoint, Endpoint);
type Owner = (String, String, Vec<String>);
type Row = (Endpoints, Option<Endpoint>, Option<Endpoint>);
type Record = (Identity, Endpoints, i128, &'static str, usize, Option<Row>);

fn owner_scope((group, local, names): Owner) -> Result<TcpOwnerScope, Error> {
    let count = names.len();
    let members: std::collections::BTreeSet<_> = names.into_iter().collect();
    if members.len() != count {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.key.invalid",
            "the reviewed member set contains a duplicate",
        )
        .into());
    }
    Ok(TcpOwnerScope {
        group,
        local,
        members,
    })
}

fn endpoints(tuple: TcpTuple) -> PyResult<Endpoints> {
    Ok((
        Endpoint::from_tcp_endpoint(tuple.client)?,
        Endpoint::from_tcp_endpoint(tuple.listener)?,
    ))
}

fn row(connection: &TcpConnection) -> PyResult<Row> {
    Ok((
        endpoints(connection.client_side)?,
        connection
            .translated_source
            .map(Endpoint::from_tcp_endpoint)
            .transpose()?,
        connection
            .origin
            .map(Endpoint::from_tcp_endpoint)
            .transpose()?,
    ))
}

#[pyfunction]
#[pyo3(signature = (driver, expected, query, *, owner=None, listener=None, providers=None, timeout=None))]
#[expect(
    clippy::too_many_arguments,
    reason = "the reviewed identity and individually optional evidence scopes are separate arguments"
)]
pub(crate) fn read_tcp_connection(
    py: Python<'_>,
    driver: &PyTmshDriver,
    expected: Identity,
    query: Endpoints,
    owner: Option<Owner>,
    listener: Option<(String, String)>,
    providers: Option<&PyProviders>,
    timeout: Option<f64>,
) -> PyResult<Record> {
    let connection = driver.primary_connection();
    if connection.1 || providers.is_some_and(|p| p.1) {
        return Err(async_in_sync(py));
    }
    let connection = connection.0.clone();
    let providers = providers.map_or_else(Providers::in_memory, |providers| providers.0.clone());
    let owner = core(py, owner.map(owner_scope).transpose())?;
    let query = core(
        py,
        (|| {
            Ok(TcpTuple {
                client: query.0.tcp_endpoint()?,
                listener: query.1.tcp_endpoint()?,
            })
        })(),
    )?;
    let (member, version, build) = expected;
    let (sample, raised) = wait(
        py,
        timeout,
        false,
        || None,
        move |call| {
            Ok(capture(|| {
                providers.configure_connection(&connection);
                let sampler = TmshSamples::pinned(
                    connection,
                    DeviceIdentity {
                        member,
                        version,
                        build,
                    },
                );
                match (listener, owner) {
                    (Some((virtual_server, virtual_address)), owner) => {
                        let ownership = owner.map_or(
                            TcpListenerOwnership::LocalOnly,
                            TcpListenerOwnership::Floating,
                        );
                        sampler.listener_tcp_connection(
                            call,
                            query,
                            &TcpListenerScope {
                                virtual_server,
                                virtual_address,
                                ownership,
                            },
                        )
                    }
                    (None, Some(owner)) => sampler.owned_tcp_connection(call, query, &owner),
                    (None, None) => sampler.exact_tcp_connection(call, query),
                }
            }))
        },
    )?;
    record(with_exchange_cause(py, sample.map_err(Into::into), raised)?)
}

fn with_exchange_cause<T>(
    py: Python<'_>,
    result: Result<T, Error>,
    raised: Option<PyErr>,
) -> PyResult<T> {
    core(py, result).inspect_err(|error| {
        if let Some(raised) = raised {
            error.set_cause(py, Some(raised));
        }
    })
}

fn record(sample: bigip_control::stats::tmsh::TcpSample) -> PyResult<Record> {
    let (matched, count, connection) = match sample.result {
        TcpMatch::Absent => ("absent", 0, None),
        TcpMatch::Unique(connection) => ("unique", 1, Some(row(&connection)?)),
        TcpMatch::Ambiguous { count } => ("ambiguous", count, None),
    };
    Ok((
        (
            sample.device.member,
            sample.device.version,
            sample.device.build,
        ),
        endpoints(sample.query)?,
        unix_ns(sample.observed_at),
        matched,
        count,
        connection,
    ))
}

type ListenerReceipt = (tls_handshake::Record, Address, Address, Record);

#[pyfunction]
#[pyo3(signature = (driver, expected, listener, *, endpoint, verification_name, sni, ca_pem, timeout_ms, route_domain, owner=None, leaf_sha256=None, providers=None))]
#[expect(
    clippy::too_many_arguments,
    reason = "typed native arguments mirror the independent management and probe scopes"
)]
pub(crate) fn observe_tls_listener(
    py: Python<'_>,
    driver: &PyTmshDriver,
    expected: Identity,
    listener: (String, String),
    endpoint: &str,
    verification_name: String,
    sni: &str,
    ca_pem: &Bound<'_, PyBytes>,
    timeout_ms: i64,
    route_domain: u32,
    owner: Option<Owner>,
    leaf_sha256: Option<Vec<u8>>,
    providers: Option<&PyProviders>,
) -> PyResult<ListenerReceipt> {
    let connection = driver.primary_connection();
    if connection.1 || providers.is_some_and(|p| p.1) {
        return Err(async_in_sync(py));
    }
    let connection = connection.0.clone();
    let providers = providers.map_or_else(Providers::in_memory, |providers| providers.0.clone());
    let owner = core(py, owner.map(owner_scope).transpose())?;
    let (endpoint, sni, timeout) = core(py, tls_handshake::inputs(endpoint, sni, timeout_ms))?;
    let pem = ca_pem.as_bytes().to_vec();
    let (member, version, build) = expected;
    let (virtual_server, virtual_address) = listener;
    let listener = TcpListenerScope {
        virtual_server,
        virtual_address,
        ownership: owner.map_or(
            TcpListenerOwnership::LocalOnly,
            TcpListenerOwnership::Floating,
        ),
    };
    let leaf_pin = core(
        py,
        leaf_sha256
            .map(|bytes| {
                <[u8; 32]>::try_from(bytes)
                    .map(Digest::from_sha256)
                    .map_err(|_| {
                        Problem::new(
                            Class::Invalid,
                            "bigip.tls.probe-input",
                            "the expected leaf fingerprint must have 32 bytes",
                        )
                        .into()
                    })
            })
            .transpose(),
    )?;
    let (observed, raised) = wait(
        py,
        None,
        false,
        || None,
        move |call| {
            let authorities = CaCertificates::from_pem(pem).map_err(|error| error.problem())?;
            providers.configure_connection(&connection);
            Ok(capture(|| {
                observe_listener(
                    call,
                    connection,
                    ListenerProbe {
                        endpoint,
                        verification_name: &verification_name,
                        sni,
                        authorities: &authorities,
                        timeout,
                        leaf_pin: leaf_pin.as_ref(),
                        route_domain,
                        expected: DeviceIdentity {
                            member,
                            version,
                            build,
                        },
                        listener: &listener,
                    },
                )
            }))
        },
    )?;
    let observed = with_exchange_cause(py, observed.map_err(Into::into), raised)?;
    Ok((
        tls_handshake::record(py, &observed.handshake),
        address(observed.local),
        address(observed.peer),
        record(observed.sample)?,
    ))
}

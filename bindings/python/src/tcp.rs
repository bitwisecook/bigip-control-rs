// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Transfer exact TCP evidence from the SDK to the Python adaptor.

use bigip_control::{
    Class, DeviceIdentity, Error, Problem,
    blocking::Providers,
    stats::tmsh::{
        TcpConnection, TcpListenerOwnership, TcpListenerScope, TcpMatch, TcpOwnerScope, TcpTuple,
        TmshSamples,
    },
};
use pyo3::prelude::*;

use crate::{
    call::{async_in_sync, wait},
    connection::{PyProviders, PyTmshDriver},
    endpoint::Endpoint,
    error::core,
    exchange::capture,
    tls::unix_ns,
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

fn row(connection: TcpConnection) -> PyResult<Row> {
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
    let sample = core(py, sample.map_err(Into::into)).map_err(|error| {
        if let Some(raised) = raised {
            error.set_cause(py, Some(raised));
        }
        error
    })?;
    let (matched, count, connection) = match sample.result {
        TcpMatch::Absent => ("absent", 0, None),
        TcpMatch::Unique(connection) => ("unique", 1, Some(row(connection)?)),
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

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    num::NonZeroUsize,
};

use bigip_control::{
    Call, Class, Delivery, DeviceIdentity, Kind, Problem,
    inventory::{InventoryScope, ProjectedInventorySet},
    managed::InventoryRequest,
    transport::{HttpReply, HttpRequest},
};
use js_sys::{Function, Promise};
use serde::Deserialize;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

use crate::NativeProjectedSnapshot;

#[wasm_bindgen]
extern "C" {
    /// A browser cancellation signal used by the carrier.
    #[wasm_bindgen(typescript_type = "AbortSignal")]
    pub type InventorySignal;

    #[wasm_bindgen(method, getter)]
    fn aborted(this: &InventorySignal) -> bool;
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    member: String,
    version: String,
    build: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    kind: String,
    partition: String,
}

impl From<Scope> for InventoryScope {
    fn from(scope: Scope) -> Self {
        Self {
            kind: Kind::new(&scope.kind),
            partition: scope.partition,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    authority: String,
    kind: String,
    partition: String,
    fields: BTreeSet<String>,
    page_size: NonZeroUsize,
    max_rows: NonZeroUsize,
}

impl From<Selection> for InventoryRequest {
    fn from(selection: Selection) -> Self {
        Self {
            authority: selection.authority,
            kind: Kind::new(&selection.kind),
            partition: selection.partition,
            fields: selection.fields,
            page_size: selection.page_size,
            max_rows: selection.max_rows,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    status: u16,
    body: String,
}

fn thrown(problem: Problem) -> JsValue {
    JsValue::from_str(&bigip_control::record::record(&problem.into()).to_string())
}

fn invalid(message: &'static str) -> Problem {
    Problem::new(Class::Invalid, "bigip.wasm.argument", message).delivered(Delivery::NotSent)
}

fn decode<T: serde::de::DeserializeOwned>(
    input: &str,
    message: &'static str,
) -> Result<T, JsValue> {
    if input.len() > bigip_control_protocol::MAX_REQUEST_BYTES {
        return Err(thrown(invalid(message)));
    }
    serde_json::from_str(input).map_err(|_| thrown(invalid(message)))
}

fn check(call: &Call, signal: Option<&InventorySignal>) -> Result<(), Problem> {
    if signal.is_some_and(InventorySignal::aborted) {
        call.cancel();
    }
    call.check()
}

async fn exchange(
    send: &Function,
    call: &Call,
    signal: Option<&InventorySignal>,
    request: HttpRequest,
) -> Result<HttpReply, Problem> {
    check(call, signal)?;
    let path = JsValue::from_str(&request.path);
    let undefined = JsValue::UNDEFINED;
    let signal_value = signal.map_or(&undefined, AsRef::as_ref);
    let dispatch = || {
        Problem::new(
            Class::Unavailable,
            "bigip.transport.failed",
            "the browser inventory exchange failed",
        )
        .delivered(Delivery::MaybeDelivered)
    };
    let pending = send
        .call2(&JsValue::UNDEFINED, &path, signal_value)
        .map_err(|_| dispatch())?;
    let reply = JsFuture::from(Promise::resolve(&pending)).await;
    check(call, signal)?;
    let invalid_reply = || {
        Problem::new(
            Class::Integrity,
            "bigip.rest.reply",
            "invalid browser inventory response",
        )
        .delivered(Delivery::Answered)
    };
    let text = reply
        .map_err(|_| dispatch())?
        .as_string()
        .ok_or_else(invalid_reply)?;
    if text.len() > bigip_control_protocol::MAX_REQUEST_BYTES {
        return Err(invalid_reply());
    }
    let reply: Reply = serde_json::from_str(&text).map_err(|_| invalid_reply())?;
    Ok(HttpReply {
        status: reply.status,
        headers: Vec::new(),
        body: reply.body.into_bytes(),
    })
}

/// A fixed inventory plan read through an asynchronous browser carrier.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativeInventorySet {
    current: RefCell<ProjectedInventorySet>,
    refreshing: Cell<bool>,
    send: Function,
}

struct RefreshGuard<'a>(&'a Cell<bool>);

impl Drop for RefreshGuard<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

#[wasm_bindgen]
impl NativeInventorySet {
    /// Capture one fixed projection plan. The send callback receives a relative
    /// GET path and the optional abort signal. It returns JSON with status and raw
    /// body. The caller binds it to the same authenticated HTTPS origin for every read.
    ///
    /// # Errors
    /// Invalid input, unverified identity, failed read or cancellation.
    pub async fn capture(
        device: String,
        requests: String,
        send: Function,
        signal: Option<InventorySignal>,
    ) -> Result<NativeInventorySet, JsValue> {
        let Identity {
            member,
            version,
            build,
        } = decode(&device, "expected a physical member and build")?;
        if member.is_empty() || version.is_empty() || build.is_empty() {
            return Err(thrown(invalid("expected a physical member and build")));
        }
        let requests: Vec<Selection> = decode(&requests, "expected an inventory collection plan")?;
        crate::use_browser_clock();
        let call = Call::new();
        let signal = signal.as_ref();
        check(&call, signal).map_err(thrown)?;
        let current = ProjectedInventorySet::capture_over(
            &call,
            DeviceIdentity {
                member,
                version,
                build,
            },
            requests.into_iter().map(InventoryRequest::from),
            |request| exchange(&send, &call, signal, request),
        )
        .await
        .map_err(thrown)?;
        check(&call, signal).map_err(thrown)?;
        Ok(Self {
            current: RefCell::new(current),
            refreshing: Cell::new(false),
            send,
        })
    }

    /// Reread selected scopes as one revision. A failed or cancelled batch
    /// preserves the old revision. Only one refresh can run at a time.
    ///
    /// # Errors
    /// Unknown scope, unverified identity, failed read, overlap or cancellation.
    pub async fn refresh(
        &self,
        scopes: String,
        signal: Option<InventorySignal>,
    ) -> Result<(), JsValue> {
        let scopes: Vec<Scope> = decode(&scopes, "expected inventory scopes")?;
        let scopes: Vec<_> = scopes.into_iter().map(InventoryScope::from).collect();
        if self.refreshing.replace(true) {
            return Err(thrown(
                Problem::new(
                    Class::Exhausted,
                    "bigip.inventory.busy",
                    "inventory refresh is in progress",
                )
                .delivered(Delivery::NotSent),
            ));
        }
        let _busy = RefreshGuard(&self.refreshing);
        let mut candidate = self.current.borrow().clone();
        let call = Call::new();
        let signal = signal.as_ref();
        check(&call, signal).map_err(thrown)?;
        candidate
            .refresh_over(&call, &scopes, |request| {
                exchange(&self.send, &call, signal, request)
            })
            .await
            .map_err(thrown)?;
        check(&call, signal).map_err(thrown)?;
        *self.current.borrow_mut() = candidate;
        Ok(())
    }

    /// Pin the current local revision without contacting the source.
    ///
    /// # Errors
    /// Conflicting evidence that cannot be represented in a snapshot.
    pub fn snapshot(&self) -> Result<NativeProjectedSnapshot, JsValue> {
        self.current
            .borrow()
            .snapshot(&Call::new())
            .map(NativeProjectedSnapshot)
            .map_err(thrown)
    }

    /// Copy one retained projection as tagged JSON without device I/O.
    ///
    /// # Errors
    /// Unknown scope or invalid input.
    pub fn projection(&self, scope: &str) -> Result<String, JsValue> {
        let scope: Scope = decode(scope, "expected one inventory scope")?;
        let current = self.current.borrow();
        let projection = current.projection(&scope.into()).ok_or_else(|| {
            thrown(Problem::new(
                Class::NotFound,
                "bigip.inventory.scope",
                "inventory scope was not captured",
            ))
        })?;
        Ok(bigip_control_protocol::projected_inventory::document(projection).to_string())
    }
}

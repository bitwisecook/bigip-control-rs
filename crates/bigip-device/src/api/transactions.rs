// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The commands in the queue of a transaction, and the other ways to submit it.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    http::{HeaderMap, Method},
    transport::Transport,
};

use super::{Api, Error, TRANSACTIONS, Transaction, TransactionId, decode, valid_transaction};

/// One command in the queue of a transaction.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TransactionCommand {
    #[serde(rename = "commandId")]
    pub id: u64,
    #[serde(rename = "evalOrder")]
    pub evaluation_order: u64,
    pub method: String,
    pub uri: String,
    #[serde(default)]
    pub body: Value,
}

#[derive(Deserialize)]
struct Items<R> {
    #[serde(default = "Vec::new")]
    items: Vec<R>,
}

impl<T: Transport> Api<T> {
    /// Lists the open transactions of the user.
    ///
    /// # Errors
    /// Returns a transport or appliance error.
    pub fn transactions(&self) -> Result<Vec<Transaction>, Error> {
        let response = self.json(Method::GET, TRANSACTIONS, None, HeaderMap::new(), |value| {
            value["kind"] == "tm:transactioncollectionstate"
        })?;
        decode::<Items<Transaction>>(response).map(|list| list.items)
    }

    /// Lists the commands in the queue of a transaction.
    ///
    /// # Errors
    /// Returns a transport or appliance error.
    pub fn transaction_commands(
        &self,
        id: TransactionId,
    ) -> Result<Vec<TransactionCommand>, Error> {
        let path = format!("{}/commands", id.path());
        let response = self.json(Method::GET, &path, None, HeaderMap::new(), |value| {
            value.get("items").is_none_or(Value::is_array)
        })?;
        decode::<Items<TransactionCommand>>(response).map(|list| list.items)
    }

    /// Moves a command to a different position in the queue.
    ///
    /// # Errors
    /// Returns a transport or appliance error.
    pub fn move_transaction_command(
        &self,
        id: TransactionId,
        command: u64,
        evaluation_order: u64,
    ) -> Result<(), Error> {
        self.send_change(
            Method::PATCH,
            &format!("{}/commands/{command}", id.path()),
            Some(&json!({"evalOrder": evaluation_order})),
            HeaderMap::new(),
        )
        .map(drop)
    }

    /// Removes a command from the queue. The appliance gives new positions to
    /// the commands that remain.
    ///
    /// # Errors
    /// Returns a transport or appliance error. An absent command is an error.
    pub fn remove_transaction_command(&self, id: TransactionId, command: u64) -> Result<(), Error> {
        self.send_change(
            Method::DELETE,
            &format!("{}/commands/{command}", id.path()),
            None,
            HeaderMap::new(),
        )
        .map(drop)
    }

    /// Examines a transaction, and does not change the configuration.
    ///
    /// # Errors
    /// Returns a transport or appliance error. The appliance error gives the
    /// reason why a commit would fail.
    pub fn validate(&self, id: TransactionId) -> Result<Transaction, Error> {
        self.transaction(
            Method::PATCH,
            id,
            Some(&json!({"state": "VALIDATING", "validateOnly": true})),
        )
    }

    /// Submits a transaction that runs in the background. Then read
    /// [`Api::transaction_state`] until it completes or fails.
    ///
    /// # Errors
    /// Returns a transport or appliance error. After an exchange error the state
    /// is not known, so read the transaction.
    pub fn commit_in_background(&self, id: TransactionId) -> Result<(), Error> {
        self.json(
            Method::PATCH,
            &id.path(),
            Some(&json!({"state": "VALIDATING", "asyncExecution": true})),
            HeaderMap::new(),
            |value| value.get("transId").is_none() || valid_transaction(value, Some(id)),
        )
        .map(drop)
    }
}

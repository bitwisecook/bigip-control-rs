// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Tasks that the appliance runs in the background, below `/mgmt/tm/task`.

use serde::{Deserialize, Deserializer, de::Error as _};
use serde_json::{Value, json};

use crate::{
    http::{HeaderMap, Method, Response},
    routes::EndpointPath,
    transport::Transport,
};

use super::{Api, Error, TransactionState, decode};

/// The state of one task. The task has the same states as a transaction.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub struct Task {
    #[serde(rename = "_taskId", alias = "_taskID", deserialize_with = "task_id")]
    pub id: u64,
    #[serde(rename = "_taskState")]
    pub state: TransactionState,
    #[serde(rename = "_taskTimeInStateMs", default)]
    pub milliseconds_in_state: u64,
}

/// Some releases send the number as text.
fn task_id<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::String(text) => text.parse().map_err(D::Error::custom),
        value => value
            .as_u64()
            .ok_or_else(|| D::Error::custom("the task identifier is not a number")),
    }
}

impl<T: Transport> Api<T> {
    /// Creates a task, and does not start it. Keep the ID, because the other
    /// task operations use it.
    ///
    /// `tasks` is the endpoint of the command below `/mgmt/tm/task`, for example
    /// `/mgmt/tm/task/sys/ucs`. The payload is the same as for the command
    /// without a task. The appliance deletes a task that does not start.
    ///
    /// A UCS archive contains private keys, so its payload must have a
    /// passphrase, as in [`Api::save_ucs`].
    ///
    /// # Errors
    /// Returns a transport or appliance error.
    pub fn create_task(&self, tasks: &EndpointPath, payload: &Value) -> Result<Task, Error> {
        self.task_request(Method::POST, tasks.as_str(), Some(payload), None)
    }

    /// Starts a task. Then read [`Api::task`] until the task completes or fails.
    ///
    /// # Errors
    /// Returns a transport or appliance error. After an exchange error the state
    /// is not known, so read the task.
    pub fn start_task(&self, tasks: &EndpointPath, id: u64) -> Result<(), Error> {
        self.json(
            Method::PUT,
            &format!("{}/{id}", tasks.as_str()),
            Some(&json!({"_taskState": "VALIDATING"})),
            HeaderMap::new(),
            |_| true,
        )
        .map(drop)
    }

    /// Reads the state of a task.
    ///
    /// # Errors
    /// Returns a transport or appliance error.
    pub fn task(&self, tasks: &EndpointPath, id: u64) -> Result<Task, Error> {
        let path = format!("{}/{id}", tasks.as_str());
        self.task_request(Method::GET, &path, None, Some(id))
    }

    /// Reads the result of a task that is complete.
    ///
    /// # Errors
    /// Returns a transport or appliance error. For a task that failed or did not
    /// complete, the appliance gives only its state, and that is also an error.
    pub fn task_result(&self, tasks: &EndpointPath, id: u64) -> Result<Response<Value>, Error> {
        let result = self.json(
            Method::GET,
            &format!("{}/{id}/result", tasks.as_str()),
            None,
            HeaderMap::new(),
            |_| true,
        )?;
        match result.body()["_taskState"].as_str() {
            None | Some("COMPLETED") => Ok(result),
            Some(state) => Err(Error::response(format!(
                "task {id} has no result, and its state is {state}"
            ))),
        }
    }

    /// Deletes the result of a task and then the task. An absent task or result
    /// is not an error.
    ///
    /// # Errors
    /// Returns a transport or appliance error.
    pub fn discard_task(&self, tasks: &EndpointPath, id: u64) -> Result<(), Error> {
        let task = format!("{}/{id}", tasks.as_str());
        self.delete_if_present(&format!("{task}/result"))?;
        self.delete_if_present(&task)
    }

    fn task_request(
        &self,
        method: Method,
        path: &str,
        payload: Option<&Value>,
        expected: Option<u64>,
    ) -> Result<Task, Error> {
        decode(self.json(method, path, payload, HeaderMap::new(), |value| {
            Task::deserialize(value).is_ok_and(|task| {
                task.state != TransactionState::Unknown && expected.is_none_or(|id| id == task.id)
            })
        })?)
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The meaning of iControl REST responses.

use bigip_model::observe::{Class, Delivery};
use serde_json::Value;
use ureq::http::{Method, Response, StatusCode};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum AuthenticationIssue {
    PasswordExpired,
    InvalidOrExpiredToken,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct McpdCode {
    pub code: String,
    pub severity: u8,
}

#[derive(Debug, thiserror::Error)]
#[error("{method} {path}: HTTP {status} ({class}): {message}")]
pub struct ApplianceError {
    pub method: Method,
    pub path: String,
    pub class: Class,
    pub delivery: Delivery,
    pub status: StatusCode,
    pub api_error: Option<i64>,
    pub mcpd: Option<McpdCode>,
    pub message: String,
    pub retry_after: Option<String>,
    pub warning: Option<String>,
    pub authentication_issue: Option<AuthenticationIssue>,
}

struct Rule {
    path: &'static str,
    suffix: &'static str,
    method: Option<Method>,
    status: u16,
    api_error: Option<i64>,
    code: Option<(&'static str, u8)>,
    kind: Option<&'static str>,
    message: &'static str,
    class: Class,
    authentication_issue: Option<AuthenticationIssue>,
}

const ROLE_SYNTAX: Rule = Rule {
    path: "",
    suffix: "",
    method: None,
    status: 400,
    api_error: Some(26_214_401),
    code: None,
    kind: None,
    message: "",
    class: Class::Denied,
    authentication_issue: None,
};

/// A rule for the Declarative API, which has no `apiError`.
const DECLARED: Rule = Rule {
    path: "/mgmt/shared/declarative/app-service",
    api_error: None,
    class: Class::Rejected,
    ..ROLE_SYNTAX
};

const RULES: &[Rule] = &[
    Rule {
        path: "/mgmt/tm/ltm/virtual/",
        method: Some(Method::PATCH),
        message: "\"virtual\" unexpected argument",
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/ltm/rule",
        method: Some(Method::POST),
        message: "\"rule\" unexpected argument",
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/ltm/rule-profiler",
        method: Some(Method::POST),
        message: "\"rule-profiler\" unexpected argument",
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/ltm/rule-profiler/",
        method: Some(Method::DELETE),
        message: "\"rule-profiler\" unexpected argument",
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/ltm/rule-profiler",
        method: Some(Method::POST),
        message: "unexpected argument \"start\"",
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/ltm/rule-profiler",
        method: Some(Method::POST),
        message: "unexpected argument \"stop\"",
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/util/bash",
        method: Some(Method::POST),
        message: "\"bash\" unexpected argument",
        ..ROLE_SYNTAX
    },
    Rule {
        status: 400,
        api_error: Some(3),
        code: Some(("01070822", 3)),
        message: "Access Denied",
        ..ROLE_SYNTAX
    },
    Rule {
        status: 401,
        api_error: Some(1),
        message: "doesn't have access to",
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/ltm/rule-profiler/",
        suffix: "/stats",
        method: Some(Method::GET),
        status: 403,
        api_error: Some(1),
        message: "Operation is not allowed on component /ltm/rule-profiler.",
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/sys/log/",
        suffix: "/stats",
        method: Some(Method::GET),
        api_error: Some(3),
        message: "No log message found",
        class: Class::Empty,
        ..ROLE_SYNTAX
    },
    Rule {
        status: 401,
        kind: Some(":resterrorresponse"),
        api_error: None,
        message: "Password expired",
        class: Class::Unauthenticated,
        authentication_issue: Some(AuthenticationIssue::PasswordExpired),
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/ltm/rule-profiler",
        method: Some(Method::POST),
        api_error: Some(3),
        code: Some(("01071bdd", 4)),
        message: "Another profiler is already enabled",
        class: Class::Busy,
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/transaction/",
        method: Some(Method::PATCH),
        api_error: Some(2),
        message: "doesn't have access to",
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/transaction/",
        method: Some(Method::PATCH),
        api_error: Some(2),
        message: "transaction failed:can't parse TCL script",
        class: Class::Rejected,
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/transaction/",
        method: Some(Method::PATCH),
        status: 409,
        api_error: Some(2),
        code: Some(("01020066", 3)),
        message: "already exists in partition",
        class: Class::Rejected,
        ..ROLE_SYNTAX
    },
    Rule {
        path: "/mgmt/tm/transaction/",
        method: Some(Method::PATCH),
        code: Some(("01070151", 3)),
        message: "transaction failed:",
        class: Class::Rejected,
        ..ROLE_SYNTAX
    },
    // A `404` is also the answer for a reference to an object that does not
    // exist, so only this message means that the application is absent.
    Rule {
        status: 404,
        message: ": requested application instance (",
        class: Class::NotFound,
        ..DECLARED
    },
    Rule {
        status: 400,
        message: ": transaction commit failed with status 400",
        ..DECLARED
    },
    Rule {
        status: 404,
        message: ": transaction commit failed with status 404",
        ..DECLARED
    },
    Rule {
        status: 409,
        message: ": transaction commit failed with status 409",
        ..DECLARED
    },
    Rule {
        status: 422,
        message: " already exists, please use the update operation instead",
        ..DECLARED
    },
    Rule {
        status: 422,
        message: "additional properties ",
        ..DECLARED
    },
    Rule {
        status: 422,
        message: "validation error",
        ..DECLARED
    },
];

impl Rule {
    fn matches(&self, error: &ApplianceError, kind: Option<&str>, body_code: Option<u64>) -> bool {
        let path = error.path.split('?').next().unwrap_or_default();
        path.starts_with(self.path)
            && path.ends_with(self.suffix)
            && self
                .method
                .as_ref()
                .is_none_or(|method| *method == error.method)
            && self.status == error.status.as_u16()
            && body_code == Some(u64::from(self.status))
            && self
                .api_error
                .is_none_or(|code| error.api_error == Some(code))
            && self.code.is_none_or(|(code, severity)| {
                error
                    .mcpd
                    .as_ref()
                    .is_some_and(|mcpd| mcpd.code == code && mcpd.severity == severity)
            })
            && self.kind.is_none_or(|expected| kind == Some(expected))
            && error.message.contains(self.message)
    }
}

/// Returns true if the answer proves that the resource of the request does not
/// exist.
///
/// A change can get the same answers for a different object that it names, so
/// only the answers to GET and DELETE are proof. An unknown route and a resource
/// without statistics also have the status 404, and they are not absence.
fn is_absence(error: &ApplianceError, kind: Option<&str>) -> bool {
    let path = error.path.split('?').next().unwrap_or_default();
    let message = error.message.as_str();
    if !matches!(error.method, Method::GET | Method::DELETE) {
        return false;
    }
    let from_mcpd = error
        .mcpd
        .as_ref()
        .is_some_and(|mcpd| mcpd.code == "01020036" && mcpd.severity == 3)
        && message.ends_with(" was not found.");
    match (error.status.as_u16(), kind, error.api_error) {
        (404, None, Some(3)) | (400, Some(":resterrorresponse"), None) => from_mcpd,
        // A task that failed has no result.
        (400, None, Some(2)) => message == "Task result DELETE operation requires a result",
        (404, None, Some(2)) => {
            message.starts_with("there is no command with the command id ")
                && path.starts_with("/mgmt/tm/transaction/")
        }
        (404, None, Some(1)) => {
            message.starts_with("Task not found - ID: ")
                || (message.starts_with("Object not found - ") && !path.ends_with("/stats"))
        }
        (404, Some(":resterrorresponse"), None) => {
            from_mcpd
                || path.strip_prefix("/mgmt/") == Some(message)
                || (path.starts_with("/mgmt/tm/asm/")
                    && message.ends_with("No matching record was found."))
                || (path.starts_with("/mgmt/tm/live-update/") && message.starts_with("No such "))
        }
        _ => false,
    }
}

/// Returns true if the configuration daemon examined a change and refused it.
///
/// Its errors start with its own code, and a submitted transaction puts a prefix
/// before it. Other errors, such as a timeout, do not show the result.
fn is_refused_change(error: &ApplianceError) -> bool {
    let transaction = error.path.starts_with("/mgmt/tm/transaction/");
    matches!(
        error.method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    ) && error.status.is_client_error()
        && error.mcpd.as_ref().is_some_and(|mcpd| mcpd.severity == 3)
        && match error.api_error {
            Some(3) => !transaction,
            Some(2) => transaction && error.message.starts_with("transaction failed:"),
            _ => false,
        }
}

/// Returns true if the appliance limits the number of requests, or if a task in
/// the background blocks the request. The web server gives the first answer, and
/// its body is not JSON.
fn is_busy(error: &ApplianceError) -> bool {
    error.status == StatusCode::TOO_MANY_REQUESTS
        || error
            .message
            .starts_with("There is an active asynchronous ")
        // The Declarative API puts that message in its own, with a `404` for a
        // read and a `500` for a change.
        || (error.path.starts_with(DECLARED.path)
            && error.message.contains("There is an active asynchronous "))
}

/// An extension of a response on a connection that sent the value of a secret.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SecretSent;

impl ApplianceError {
    pub(crate) fn from_response(
        method: Method,
        path: &str,
        response: &Response<Vec<u8>>,
        detail: Option<&Value>,
    ) -> Self {
        let message = detail
            .and_then(|body| body.get("message"))
            .and_then(Value::as_str)
            .map_or_else(
                || format!("unrecognised response ({} bytes)", response.body().len()),
                str::to_owned,
            );
        let mut error = Self {
            method,
            path: path.into(),
            class: Class::Unrecognised,
            delivery: Delivery::Answered,
            status: response.status(),
            api_error: detail
                .and_then(|body| body.get("apiError"))
                .and_then(Value::as_i64),
            mcpd: parse_mcpd(&message),
            message,
            retry_after: header(response, "retry-after"),
            warning: header(response, "x-f5-api-status"),
            authentication_issue: None,
        };
        let kind = detail
            .and_then(|body| body.get("kind"))
            .and_then(Value::as_str);
        let code = detail
            .and_then(|body| body.get("code"))
            .and_then(Value::as_u64);
        if let Some(rule) = RULES.iter().find(|rule| rule.matches(&error, kind, code)) {
            error.class = rule.class;
            error.authentication_issue = rule.authentication_issue;
        } else if code == Some(u64::from(error.status.as_u16())) && is_absence(&error, kind) {
            error.class = Class::NotFound;
        } else if code == Some(u64::from(error.status.as_u16())) && is_refused_change(&error) {
            error.class = Class::Rejected;
        } else if is_busy(&error) {
            error.class = Class::Busy;
        }
        // The rules read the text, so this is last.
        if response.extensions().get::<SecretSent>().is_some() {
            error.message =
                "the text of the appliance is withheld, because it can repeat a secret".into();
        }
        error
    }
}

fn header(response: &Response<Vec<u8>>, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)?
        .to_str()
        .ok()
        .map(str::to_owned)
}

fn parse_mcpd(message: &str) -> Option<McpdCode> {
    let message = message
        .strip_prefix("transaction failed:")
        .unwrap_or(message)
        .trim_start();
    let (code, tail) = message.split_once(':')?;
    if code.len() != 8 || !code.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let (severity, _) = tail.split_once(':')?;
    Some(McpdCode {
        code: code.into(),
        severity: severity.parse().ok()?,
    })
}

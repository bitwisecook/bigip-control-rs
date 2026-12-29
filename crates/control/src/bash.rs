// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Typed capability discovery for an explicit Bash login.
//!
//! Select this driver when the SSH account has Bash and tmsh must go through
//! that shell. The adaptor still checks tmsh capabilities and permissions.
//! Use the original SSH connection to select the native tmsh login route.
//!
//! ```
//! use bigip_control::blocking::{Adaptor, Providers};
//! use bigip_control::driver::bash::BashDriver;
//! use bigip_control::transport::Connection;
//! use bigip_control::Error;
//!
//! fn open(ssh: &Connection, providers: Providers) -> Result<Adaptor, Error> {
//!     let tmsh = BashDriver::new(ssh)?.tmsh()?;
//!     Adaptor::open([("east", tmsh)], providers)
//! }
//! ```

use bigip_call::{Call, Class, Delivery, Error, Problem};
use bigip_driver_tmsh::TmshDriver;
use bigip_transport::{ShellCarrier, ShellRequest};

use crate::transport::Connection;

/// The capabilities of the qualified Bash route.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BashCapabilities {
    /// The version returned by the authenticated Bash login.
    pub version: Box<str>,
    /// Protected input goes to the verified device only as standard input.
    pub protected_input: bool,
    /// Replies with protected data can travel over this route.
    pub protected_replies: bool,
}

/// A driver for an explicit Bash login over native SSH. Its typed operations
/// use the same credentials and host-key checks as the SSH connection.
#[derive(Clone, Debug)]
pub struct BashDriver(Connection);

impl BashDriver {
    /// Selects Bash as the only permitted login shell. Construction makes no
    /// connection. The first exchange checks the authenticated login.
    ///
    /// # Errors
    ///
    /// Refuses a connection that is not native SSH.
    pub fn new(ssh: &Connection) -> Result<Self, Error> {
        Ok(Self(Connection::bash(ssh)?))
    }

    /// Reads the version and transport protection of this Bash login.
    ///
    /// # Errors
    ///
    /// The login, transport or response could not be verified.
    pub fn capabilities(&self, call: &Call) -> Result<BashCapabilities, Error> {
        let shell = &self.0;
        let reply = shell
            .read(call, &ShellRequest::new("printf '%s\\n' \"$BASH_VERSION\""))?
            .finished()?;
        let version = std::str::from_utf8(&reply.stdout)
            .ok()
            .and_then(|line| line.strip_suffix('\n'))
            .filter(|line| {
                (1..=128).contains(&line.len())
                    && line.starts_with(|c: char| c.is_ascii_digit())
                    && line
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b".-+_()".contains(&byte))
            });
        let Some(version) = version.filter(|_| reply.exit == Some(0) && reply.stderr.is_empty())
        else {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.bash.version",
                "the Bash login did not return its version",
            )
            .delivered(Delivery::Answered)
            .into());
        };
        Ok(BashCapabilities {
            version: version.into(),
            protected_input: shell.protects_stdin(),
            protected_replies: shell.protects_shell_replies(),
        })
    }

    /// Uses the usual tmsh driver through the same Bash login route.
    ///
    /// # Errors
    ///
    /// The source no longer carries the explicit Bash route.
    pub fn tmsh(&self) -> Result<TmshDriver<Connection>, Error> {
        Ok(TmshDriver::new(Connection::tmsh_over_bash(&self.0)?))
    }
}

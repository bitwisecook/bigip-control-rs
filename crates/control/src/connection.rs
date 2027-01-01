// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The connection: the transport to one authority.

use std::fmt;
use std::path::Path;
#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
use std::path::PathBuf;
use std::sync::Arc;

use bigip_call::credential::{CredentialProvider, CredentialSlot, Owner};
use bigip_call::{Call, Class, Error, Problem};
use bigip_transport::{
    ByteSource, FileCarrier, HttpExchange, HttpReply, HttpRequest, ShellCarrier, ShellReply,
    ShellRequest, TmshCarrier, TmshReply, TmshRequest,
};

/// The transport to one authority: HTTPS, SSH, shell over REST, a file, bytes,
/// a fixture device, or an exchange or a carrier of the program. A driver
/// takes it. It holds no password: at each login it asks the credentials
/// provider of its slot, which the adaptor fills from
/// [`Providers::credentials`](crate::blocking::Providers::credentials) when it
/// opens. A clone is the same connection. The drop of the last clone gives the
/// token of an iControl REST login back to the device.
///
/// It is each carrier that its kind supports, and refuses the others with
/// `unsupported`, code `bigip.connection.carrier`, before a send.
#[derive(Clone)]
pub struct Connection(Arc<Inner>);

/// What a connection carries, from the most useful driver to the least.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum Carries {
    Rest,
    Tmsh,
    Archive,
    Shell,
}

#[derive(Clone)]
struct Inner {
    kind: &'static str,
    base: Base,
    authority: Option<String>,
    account: Option<String>,
    credentials: CredentialSlot,
    /// The exchange of the REST driver, with its login.
    http: Option<Arc<dyn HttpExchange>>,
    #[cfg(not(target_family = "wasm"))]
    session: Option<Arc<bigip_driver_rest::Session<Arc<bigip_transport_https::Https>>>>,
    /// The exchange without the REST login, for the tmui driver.
    plain: Option<Arc<dyn HttpExchange>>,
    tmsh: Option<Arc<dyn TmshCarrier>>,
    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    ssh: Option<Arc<bigip_transport_ssh::Ssh>>,
    shell: Option<Arc<dyn ShellCarrier>>,
    shell_rest_origin: Option<Connection>,
    asm_shell_origin: Option<Connection>,
    files: Option<Arc<dyn FileCarrier>>,
    bytes: Option<Arc<dyn ByteSource>>,
    /// The name of the program that alone reboots the device.
    reboot_writer: Option<String>,
}

/// What the connection is made from again when its account changes.
#[derive(Clone)]
enum Base {
    #[cfg(not(target_family = "wasm"))]
    Https {
        https: Arc<bigip_transport_https::Https>,
        login_provider: String,
        /// Whether each request has the account, in place of a token.
        each_request: bool,
    },
    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    Ssh {
        known_hosts: PathBuf,
        route: SshRoute,
    },
    Other,
}

#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum SshRoute {
    LoginShell,
    Bash,
    TmshOverBash,
}

impl Inner {
    fn of(kind: &'static str) -> Self {
        Self {
            kind,
            base: Base::Other,
            authority: None,
            account: None,
            credentials: CredentialSlot::default(),
            http: None,
            #[cfg(not(target_family = "wasm"))]
            session: None,
            plain: None,
            tmsh: None,
            #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
            ssh: None,
            shell: None,
            shell_rest_origin: None,
            asm_shell_origin: None,
            files: None,
            bytes: None,
            reboot_writer: None,
        }
    }

    /// Makes the carriers of HTTPS and SSH again, for the account.
    fn rebuild(&mut self) -> Result<(), Error> {
        match &self.base {
            #[cfg(not(target_family = "wasm"))]
            Base::Https {
                https,
                login_provider,
                each_request,
            } => {
                let (Some(authority), Some(account)) = (&self.authority, &self.account) else {
                    return Ok(());
                };
                let (user, authority) = (account.clone(), authority.clone());
                let slot = self.credentials.clone();
                let credentials = if *each_request {
                    bigip_driver_rest::Credentials::EachRequest {
                        user,
                        authority,
                        slot,
                    }
                } else {
                    bigip_driver_rest::Credentials::Provided {
                        user,
                        provider: login_provider.clone(),
                        authority,
                        slot,
                    }
                };
                let session = Arc::new(bigip_driver_rest::Session::new(
                    Arc::clone(https),
                    credentials,
                ));
                self.http = Some(session.clone());
                self.session = Some(session);
                self.plain = Some(Arc::clone(https) as Arc<dyn HttpExchange>);
            }
            #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
            Base::Ssh { known_hosts, route } => {
                let (Some(authority), Some(account)) = (&self.authority, &self.account) else {
                    return Ok(());
                };
                let ssh = Arc::new(
                    bigip_transport_ssh::Ssh::new(
                        authority,
                        account,
                        known_hosts.clone(),
                        self.credentials.clone(),
                    )
                    .map_err(|error| invalid_authority(authority, &error.to_string()))?,
                );
                self.set_ssh(ssh, *route);
            }
            Base::Other => {}
        }
        Ok(())
    }

    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    fn set_ssh(&mut self, ssh: Arc<bigip_transport_ssh::Ssh>, route: SshRoute) {
        if route == SshRoute::LoginShell {
            self.tmsh = Some(ssh.clone());
            self.shell = Some(ssh.clone());
            self.files = Some(ssh.clone());
            self.ssh = Some(ssh);
        } else {
            let bash = Arc::new(bigip_transport_ssh::BashSsh::new(Arc::unwrap_or_clone(ssh)));
            self.set_bash(bash, route);
        }
    }

    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    fn set_bash(&mut self, bash: Arc<dyn ShellCarrier>, route: SshRoute) {
        self.tmsh = (route == SshRoute::TmshOverBash).then(|| {
            let carrier = bigip_transport::tmsh_over_shell::TmshOverShell::new(bash.clone());
            Arc::new(carrier) as Arc<dyn TmshCarrier>
        });
        self.shell = Some(bash);
        self.files = None;
        self.ssh = None;
    }
}

#[cfg(not(target_family = "wasm"))]
fn invalid_authority(authority: &str, reason: &str) -> Error {
    Problem::new(
        Class::Invalid,
        "bigip.connection.authority",
        format!("{authority} is not a valid authority: {reason}"),
    )
    .into()
}

impl Connection {
    fn new(inner: Inner) -> Self {
        Self(Arc::new(inner))
    }

    /// Changes a copy of the connection, and makes its carriers again. It
    /// fails only for a new authority that is not valid.
    fn change(self, f: impl FnOnce(&mut Inner)) -> Result<Self, Error> {
        let mut inner = Arc::unwrap_or_clone(self.0);
        f(&mut inner);
        inner.rebuild()?;
        Ok(Self::new(inner))
    }

    /// HTTPS to a management authority, such as `bigip.example:443`, for one
    /// account. The REST driver logs in with a token, and renews it; the
    /// tmui driver logs in through its own form. Each login asks the
    /// credentials provider for the password.
    ///
    /// # Errors
    /// `invalid`, code `bigip.connection.authority`, for an authority that is
    /// not valid or that holds credentials, or code `bigip.connection.ca` for
    /// private certificate authorities without verification.
    #[cfg(not(target_family = "wasm"))]
    pub fn https(
        authority: &str,
        account: &str,
        options: &bigip_transport_https::Options,
    ) -> Result<Self, Error> {
        let https =
            bigip_transport_https::Https::new(authority, options).map_err(|error| match error {
                bigip_transport_https::Error::Ca(_) => error.problem().into(),
                error => invalid_authority(authority, &error.to_string()),
            })?;
        let mut inner = Inner {
            base: Base::Https {
                https: Arc::new(https),
                login_provider: "tmos".into(),
                each_request: false,
            },
            authority: Some(authority.into()),
            account: Some(account.into()),
            ..Inner::of("https")
        };
        inner.rebuild()?;
        Ok(Self::new(inner))
    }

    /// The HTTPS connection with another login provider of the device, such
    /// as an LDAP provider, in place of `tmos`. Other kinds keep no login
    /// provider, so they stay as they are.
    #[must_use]
    pub fn with_login_provider(self, name: &str) -> Self {
        self.change(|inner| {
            #[cfg(not(target_family = "wasm"))]
            if let Base::Https { login_provider, .. } = &mut inner.base {
                name.clone_into(login_provider);
            }
            #[cfg(target_family = "wasm")]
            let _ = (inner, name);
        })
        .expect("the authority is valid")
    }

    /// The HTTPS connection with the account in each iControl REST request, in
    /// place of the token of a login. Choose it for an account that cannot get
    /// a token. No failed login selects it for you.
    ///
    /// The REST driver asks the credentials provider for the password for each
    /// request, so the provider must answer fast and without a person. The
    /// login provider has no effect. The tmui driver still logs in through its
    /// form. Other kinds have no such request, so they stay as they are.
    #[must_use]
    pub fn with_account_in_each_request(self) -> Self {
        self.change(|inner| {
            #[cfg(not(target_family = "wasm"))]
            if let Base::Https { each_request, .. } = &mut inner.base {
                *each_request = true;
            }
            #[cfg(target_family = "wasm")]
            let _ = inner;
        })
        .expect("the authority is valid")
    }

    /// SSH to an authority, such as `bigip.example` or `bigip.example:2222`,
    /// for one account, with an OpenSSH known-hosts file. The first
    /// connection to a new host records its key; a changed key fails. Each
    /// connection asks the credentials provider for the password. It carries
    /// tmsh, the device shell and SFTP.
    ///
    /// # Errors
    /// `invalid`, code `bigip.connection.authority`, for an authority that is
    /// not a host with an optional port.
    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    pub fn ssh(
        authority: &str,
        account: &str,
        known_hosts: impl Into<PathBuf>,
    ) -> Result<Self, Error> {
        let mut inner = Inner {
            base: Base::Ssh {
                known_hosts: known_hosts.into(),
                route: SshRoute::LoginShell,
            },
            authority: Some(authority.into()),
            account: Some(account.into()),
            ..Inner::of("ssh")
        };
        inner.rebuild()?;
        Ok(Self::new(inner))
    }

    /// Uses an SSH connection only as Bash. Each authenticated SSH session
    /// must prove a Bash login before any requested operation or protected
    /// input is sent. The connection keeps the same host key policy and
    /// credential slot.
    ///
    /// # Errors
    ///
    /// Refuses a connection that is not native SSH.
    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    pub fn bash(ssh: &Self) -> Result<Self, Error> {
        Self::bash_route(ssh, SshRoute::Bash, "Bash over SSH")
    }

    /// Sends tmsh through the explicit Bash route of an SSH connection. A
    /// tmsh-only account is refused before the requested exchange. A driver
    /// uses the usual tmsh catalogue and access checks with this connection.
    ///
    /// # Errors
    ///
    /// Refuses a connection that is not native SSH.
    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    pub fn tmsh_over_bash(ssh: &Self) -> Result<Self, Error> {
        Self::bash_route(ssh, SshRoute::TmshOverBash, "tmsh over Bash")
    }

    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    fn bash_route(ssh: &Self, route: SshRoute, kind: &'static str) -> Result<Self, Error> {
        let Base::Ssh {
            known_hosts,
            route: parent_route,
        } = &ssh.0.base
        else {
            return Err(ssh.refuse("a native SSH login for Bash").into());
        };
        let mut inner = (*ssh.0).clone();
        inner.kind = kind;
        inner.base = Base::Ssh {
            known_hosts: known_hosts.clone(),
            route,
        };
        if *parent_route == SshRoute::LoginShell {
            let parent = ssh.0.ssh.as_ref().ok_or_else(|| ssh.refuse("native SSH"))?;
            inner.set_ssh(parent.clone(), route);
        } else {
            inner.set_bash(ssh.shell_carrier("an explicit Bash login")?, route);
        }
        Ok(Self::new(inner))
    }

    /// The connection as the only one that reboots the device, under a name
    /// that is no secret, such as `upgrade-lab1`. Without it a boot into
    /// another volume is refused.
    ///
    /// The name is your promise: until the boot has settled, no other program
    /// or person reboots the device or changes its software. The SDK checks the
    /// boot volumes again just before the command, but it cannot stop another
    /// writer. The journal keeps the name, so use the same one to recover the
    /// run. The name has no effect without a carrier of tmsh.
    #[must_use]
    pub fn with_reboot_writer(self, name: &str) -> Self {
        self.change(|inner| inner.reboot_writer = Some(name.into()))
            .expect("the authority is valid")
    }

    /// The device shell and tmsh through the iControl REST driver of an
    /// HTTPS connection, with its login and its account.
    ///
    /// # Errors
    /// `unsupported`, code `bigip.connection.carrier`, for a connection that
    /// does not carry iControl REST.
    #[cfg(not(target_family = "wasm"))]
    pub fn shell_over_rest(https: &Self) -> Result<Self, Error> {
        https.http("shell over REST")?;
        let carrier = Arc::new(bigip_transport_shell_over_rest::ShellOverRest::new(
            bigip_driver_rest::RestDriver::new(https.clone()),
        ));
        Ok(Self::new(Inner {
            authority: https.0.authority.clone(),
            account: https.0.account.clone(),
            credentials: https.0.credentials.clone(),
            tmsh: Some(carrier.clone()),
            shell: Some(carrier),
            shell_rest_origin: Some(https.clone()),
            ..Inner::of("shell over REST")
        }))
    }

    /// The `/mgmt/tm/asm` routes of the WAF service through the device shell
    /// of a connection, for its account. It refuses every other route
    /// without a send. Give it to a tmsh driver.
    ///
    /// # Errors
    /// `unsupported`, code `bigip.connection.carrier`, for a connection that
    /// has no shell, and `invalid`, code `bigip.connection.account`, for one
    /// without an account.
    #[cfg(not(target_family = "wasm"))]
    pub fn asm_shell(shell: &Self) -> Result<Self, Error> {
        shell.shell_carrier("asm over shell")?;
        let account = shell.0.account.clone().ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.connection.account",
                "asm over shell needs the account of the shell connection",
            )
        })?;
        let carrier: Arc<dyn HttpExchange> = Arc::new(bigip_transport_asm_shell::AsmShell::new(
            shell.clone(),
            account.clone(),
        ));
        Ok(Self::new(Inner {
            authority: shell.0.authority.clone(),
            account: Some(account),
            credentials: shell.0.credentials.clone(),
            http: Some(carrier.clone()),
            plain: Some(carrier),
            asm_shell_origin: Some(shell.clone()),
            ..Inner::of("asm over shell")
        }))
    }

    /// A local file, such as a UCS or an SCF. It is read when a driver asks.
    #[must_use]
    pub fn file(path: impl AsRef<Path>) -> Self {
        Self::new(Inner {
            bytes: Some(Arc::new(bigip_transport_file::File::new(path))),
            ..Inner::of("file")
        })
    }

    /// Bytes in memory, with a name for provenance.
    #[must_use]
    pub fn bytes(name: &str, bytes: Vec<u8>) -> Self {
        Self::new(Inner {
            bytes: Some(Arc::new(bigip_transport_file::Bytes::new(name, bytes))),
            ..Inner::of("bytes")
        })
    }

    /// An HTTP exchange of the program, such as its own HTTPS client. The
    /// program adds the credentials of iControl REST itself.
    pub fn exchange(exchange: impl HttpExchange + 'static) -> Self {
        let exchange: Arc<dyn HttpExchange> = Arc::new(exchange);
        Self::new(Inner {
            http: Some(exchange.clone()),
            plain: Some(exchange),
            ..Inner::of("exchange")
        })
    }

    /// A tmsh carrier of the program.
    pub fn tmsh(carrier: impl TmshCarrier + 'static) -> Self {
        Self::new(Inner {
            tmsh: Some(Arc::new(carrier)),
            ..Inner::of("tmsh carrier")
        })
    }

    /// A shell carrier of the program, such as SSH with a bash login.
    pub fn shell(carrier: impl ShellCarrier + 'static) -> Self {
        Self::new(Inner {
            shell: Some(Arc::new(carrier)),
            ..Inner::of("shell carrier")
        })
    }

    /// A source of bytes of the program.
    pub fn source(source: impl ByteSource + 'static) -> Self {
        Self::new(Inner {
            bytes: Some(Arc::new(source)),
            ..Inner::of("source")
        })
    }

    /// A fixture device, for tests: one value that answers as iControl REST
    /// and as tmsh.
    pub fn fixture<D>(device: D) -> Self
    where
        D: HttpExchange + TmshCarrier + Clone + 'static,
    {
        let exchange: Arc<dyn HttpExchange> = Arc::new(device.clone());
        Self::new(Inner {
            http: Some(exchange.clone()),
            plain: Some(exchange),
            tmsh: Some(Arc::new(device)),
            ..Inner::of("fixture")
        })
    }

    /// The connection for another account. A driver reads the login shell
    /// and the roles of the account at the first `qualify`, and refuses an
    /// operation that they do not permit. HTTPS and SSH log in as it.
    #[must_use]
    pub fn with_account(self, account: &str) -> Self {
        self.change(|inner| inner.account = Some(account.into()))
            .expect("the authority is valid")
    }

    /// The connection, with the authority that the credentials provider and
    /// the tmui driver name, such as `bigip.example`. HTTPS and SSH have the
    /// authority that they connect to. Without one, the adaptor names the
    /// authority of its drivers.
    ///
    /// # Errors
    /// With the `ssh` feature, returns `bigip.connection.authority` if the new
    /// authority is invalid for an SSH connection.
    #[cfg_attr(
        all(not(target_family = "wasm"), feature = "ssh"),
        doc = "See [`Self::ssh`] for the authority format."
    )]
    pub fn with_authority(self, authority: &str) -> Result<Self, Error> {
        self.change(|inner| inner.authority = Some(authority.into()))
    }

    /// The connection with a credentials provider of its own, for a driver
    /// that a program uses without an adaptor. The adaptor keeps it.
    #[must_use]
    pub fn with_credentials(self, provider: Arc<dyn CredentialProvider>) -> Self {
        self.0.credentials.set(provider);
        self
    }

    /// The kind, such as `https`, `ssh` or `file`.
    #[must_use]
    pub fn kind(&self) -> &str {
        self.0.kind
    }

    /// The authority, if the connection has one.
    #[must_use]
    pub fn authority(&self) -> Option<&str> {
        self.0.authority.as_deref()
    }

    /// The account, if the connection has one.
    #[must_use]
    pub fn account(&self) -> Option<&str> {
        self.0.account.as_deref()
    }

    /// The place of the credentials provider.
    #[must_use]
    pub fn credentials(&self) -> &CredentialSlot {
        &self.0.credentials
    }

    /// Puts the provider in the slot if it has none.
    pub(crate) fn fill(&self, provider: Option<&Arc<dyn CredentialProvider>>) {
        if let Some(provider) = provider {
            self.0.credentials.fill(provider);
        }
    }

    /// Puts the provider of an adaptor in the slot while the adaptor is open.
    pub(crate) fn claim(
        &self,
        provider: &Arc<dyn CredentialProvider>,
        owner: &Arc<Owner>,
    ) -> Result<(), Problem> {
        // A connection without an account never asks a provider.
        if self.0.account.is_none() {
            return Ok(());
        }
        self.0.credentials.claim(provider, owner)
    }

    /// Gives back the token of the iControl REST login. The connection logs in
    /// again when something uses it.
    pub(crate) fn log_out(&self) {
        #[cfg(not(target_family = "wasm"))]
        if let Some(session) = &self.0.session {
            session.close();
        }
        if let Some(https) = &self.0.shell_rest_origin {
            https.log_out();
        }
    }

    /// The driver that can use the connection.
    #[doc(hidden)]
    #[must_use]
    pub fn carries(&self) -> Carries {
        if self.0.http.is_some() {
            Carries::Rest
        } else if self.0.tmsh.is_some() {
            Carries::Tmsh
        } else if self.0.bytes.is_some() {
            Carries::Archive
        } else {
            Carries::Shell
        }
    }

    fn refuse(&self, what: &str) -> Problem {
        Problem::new(
            Class::Unsupported,
            "bigip.connection.carrier",
            format!("a {} connection does not carry {what}", self.0.kind),
        )
    }

    pub(crate) fn http(&self, what: &str) -> Result<Arc<dyn HttpExchange>, Problem> {
        self.0.http.clone().ok_or_else(|| self.refuse(what))
    }

    pub(crate) fn plain(&self, what: &str) -> Result<Arc<dyn HttpExchange>, Problem> {
        self.0.plain.clone().ok_or_else(|| self.refuse(what))
    }

    pub(crate) fn tmsh_carrier(&self, what: &str) -> Result<Arc<dyn TmshCarrier>, Problem> {
        self.0.tmsh.clone().ok_or_else(|| self.refuse(what))
    }

    /// Reads the roles of the shell login through its own binding.
    pub(crate) fn tmsh_for_shell_access(&self) -> Option<Arc<dyn TmshCarrier>> {
        if let Some(carrier) = &self.0.tmsh {
            return Some(carrier.clone());
        }
        #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
        if matches!(
            &self.0.base,
            Base::Ssh {
                route: SshRoute::Bash,
                ..
            }
        ) {
            let shell = self.0.shell.as_ref()?.clone();
            let tmsh = bigip_transport::tmsh_over_shell::TmshOverShell::new(shell);
            return Some(Arc::new(tmsh));
        }
        None
    }

    /// The SSH carrier, if this connection uses SSH.
    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    #[must_use]
    pub fn ssh_carrier(&self) -> Option<&Arc<bigip_transport_ssh::Ssh>> {
        self.0.ssh.as_ref()
    }

    /// The REST login of a shell-over-REST carrier, for account evidence
    /// without invoking the shell utility.
    #[must_use]
    pub fn shell_rest_origin(&self) -> Option<&Self> {
        self.0.shell_rest_origin.as_ref()
    }

    pub(crate) fn asm_shell_origin(&self) -> Option<&Self> {
        self.0.asm_shell_origin.as_ref()
    }

    pub(crate) fn same_binding(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn shell_carrier(&self, what: &str) -> Result<Arc<dyn ShellCarrier>, Problem> {
        self.0.shell.clone().ok_or_else(|| self.refuse(what))
    }

    pub(crate) fn byte_source(&self, what: &str) -> Result<Arc<dyn ByteSource>, Problem> {
        self.0.bytes.clone().ok_or_else(|| self.refuse(what))
    }

    pub(crate) fn file_carrier(&self, what: &str) -> Result<&Arc<dyn FileCarrier>, Problem> {
        self.0.files.as_ref().ok_or_else(|| self.refuse(what))
    }
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection")
            .field("kind", &self.0.kind)
            .field("authority", &self.0.authority)
            .field("account", &self.0.account)
            .field("credentials", &self.0.credentials)
            .finish_non_exhaustive()
    }
}

impl HttpExchange for Connection {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        self.http("iControl REST")?.exchange(call, request)
    }

    fn protects_secrets(&self) -> bool {
        self.0
            .http
            .as_ref()
            .is_some_and(HttpExchange::protects_secrets)
    }

    fn batch(&self, call: &Call, requests: &[HttpRequest]) -> Result<Vec<HttpReply>, Problem> {
        self.http("iControl REST")?.batch(call, requests)
    }
}

impl TmshCarrier for Connection {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        self.tmsh_carrier("tmsh")?.run(call, request)
    }

    fn run_read(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        self.tmsh_carrier("tmsh")?.run_read(call, request)
    }

    fn protects_replies(&self) -> bool {
        self.0
            .tmsh
            .as_deref()
            .is_some_and(TmshCarrier::protects_replies)
    }

    fn protects_input(&self) -> bool {
        self.0
            .tmsh
            .as_deref()
            .is_some_and(TmshCarrier::protects_input)
    }

    fn software_boot_scope(&self, boot_id: &str, command: &str) -> Option<String> {
        let carrier = self.0.tmsh.as_deref()?;
        let name = self.0.reboot_writer.clone();
        name.or_else(|| carrier.software_boot_scope(boot_id, command))
    }
}

impl ShellCarrier for Connection {
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        self.shell_carrier("a device shell")?.run(call, request)
    }

    fn read(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        self.shell_carrier("a device shell")?.read(call, request)
    }

    fn protects_stdin(&self) -> bool {
        self.0
            .shell
            .as_deref()
            .is_some_and(ShellCarrier::protects_stdin)
    }

    fn protects_shell_replies(&self) -> bool {
        self.0
            .shell
            .as_deref()
            .is_some_and(ShellCarrier::protects_shell_replies)
    }

    fn part_size(&self) -> usize {
        self.shell_carrier("a device shell")
            .map_or(bigip_transport::SHELL_PART, |shell| shell.part_size())
    }
}

impl FileCarrier for Connection {
    fn put(&self, call: &Call, path: &str, bytes: &[u8]) -> Result<(), Problem> {
        self.file_carrier("files")?.put(call, path, bytes)
    }

    fn get(&self, call: &Call, path: &str, limit: u64) -> Result<Vec<u8>, Problem> {
        self.file_carrier("files")?.get(call, path, limit)
    }

    fn remove(&self, call: &Call, path: &str) -> Result<(), Problem> {
        self.file_carrier("files")?.remove(call, path)
    }
}

impl ByteSource for Connection {
    fn read_all(&self, call: &Call, limit: u64) -> Result<Vec<u8>, Problem> {
        self.byte_source("bytes")?.read_all(call, limit)
    }

    fn name(&self) -> &str {
        self.0.bytes.as_ref().map_or(self.0.kind, |b| b.name())
    }
}

#[cfg(all(test, not(target_family = "wasm"), feature = "ssh"))]
mod tests {
    use std::sync::Mutex;

    use bigip_adaptor::access::{Access, AccountRef};
    use bigip_driver_tmsh::TmshDriver;

    use super::*;

    #[derive(Default)]
    struct AccountShell(Mutex<Vec<ShellRequest>>);

    impl ShellCarrier for AccountShell {
        fn run(&self, _: &Call, _: &ShellRequest) -> Result<ShellReply, Problem> {
            panic!("the login role must use the prepared read route")
        }

        fn read(&self, _: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
            self.0.lock().unwrap().push(request.clone());
            Ok(ShellReply {
                stdout: b"auth user stat-reader { partition-access { all-partitions { role admin } } shell bash }".to_vec(),
                stderr: vec![],
                exit: Some(0),
            })
        }
    }

    #[test]
    fn shell_access_uses_the_explicit_bash_binding_without_exposing_a_tmsh_carrier() {
        let shell = Arc::new(AccountShell::default());
        let bash = Connection::new(Inner {
            authority: Some("example".into()),
            account: Some("stat-reader".into()),
            base: Base::Ssh {
                known_hosts: PathBuf::from("fixture-known-hosts"),
                route: SshRoute::Bash,
            },
            shell: Some(shell.clone()),
            ..Inner::of("Bash over SSH")
        });
        assert!(matches!(bash.carries(), Carries::Shell));
        assert!(bash.tmsh_carrier("tmsh").is_err());
        let roles = TmshDriver::new(bash.tmsh_for_shell_access().unwrap());
        let account = AccountRef {
            name: "stat-reader".into(),
            authority: "example".into(),
        };
        let access = Access::read_tmsh(&Call::new(), &roles, account).unwrap();
        assert!(access.grants.shell_statistics_driver("tmctl"));
        assert_eq!(
            shell.0.lock().unwrap().as_slice(),
            &[ShellRequest::new(
                "tmsh -q -c 'cd / ; list auth user stat-reader partition-access shell'"
            )]
        );
        let custom = Connection::shell(shell.clone()).with_account("stat-reader");
        assert!(custom.tmsh_for_shell_access().is_none());
        assert_eq!(shell.0.lock().unwrap().len(), 1);
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Accounts, roles and partitions: what one session can read and change.
//!
//! The adaptor reads the login shell and the roles of the account when a
//! session opens. The roles part of the catalogue gives what each built-in
//! role can do, and [`Grants`] apply it to a unit before any send, so a plan
//! fails before a change, not during it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::OnceLock;

use bigip_call::{Advice, Call, Class, Problem};
use bigip_driver_rest::{RestDriver, routes::encode_object_name};
use bigip_driver_tmsh::{
    TmshDriver,
    query::write::{input_line, write_name},
};
use bigip_object::catalogue::{Catalogue, Part, Record};
use bigip_planner::Operation;
use bigip_planner::baseline::WHOLE_DEVICE;
use bigip_transport::{HttpExchange, TmshCarrier, TmshRequest};
use serde_json::{Value as Json, json};

use crate::port::{Unit, operation_name};

/// The login shell of an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LoginShell {
    /// A shell of the device. Administrators only.
    Bash,
    /// tmsh. An exec command runs as tmsh commands, with an exit status.
    Tmsh,
    /// No SSH. REST still works.
    None,
}

impl LoginShell {
    /// The name on the device.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::Tmsh => "tmsh",
            Self::None => "none",
        }
    }

    /// The shell with this name on the device.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        [Self::Bash, Self::Tmsh, Self::None]
            .into_iter()
            .find(|shell| shell.as_str() == name)
    }
}

/// The partitions that one role of an account applies to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Partition {
    /// Every partition: `all-partitions` on the device.
    All,
    /// One partition, such as `tenant-a`.
    Named(Box<str>),
}

impl Partition {
    /// The partition with this name on the device.
    #[must_use]
    pub fn named(name: &str) -> Self {
        if name == "all-partitions" {
            Self::All
        } else {
            Self::Named(name.into())
        }
    }
}

impl fmt::Display for Partition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::All => f.write_str("all-partitions"),
            Self::Named(name) => f.write_str(name),
        }
    }
}

/// An account: a name and an authority, never a secret.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountRef {
    /// The name of the user.
    pub name: Box<str>,
    /// The authority of the device.
    pub authority: Box<str>,
}

/// Where a role applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Every partition.
    All,
    /// The partition of the role.
    Partition,
}

/// What a role saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Save {
    /// The full configuration.
    All,
    /// Only the partitions of the plan. A full save also saves the unsaved
    /// changes of other tenants.
    Partition,
}

/// The operations that a role can do on a kind and the kinds of its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    /// The kind, such as `ltm/pool`, or `*` for every kind.
    pub kind: Box<str>,
    /// The capability operations, or `None` for all.
    pub operations: Option<BTreeSet<Box<str>>>,
    /// The fields that an operation on a field can change, or `None` for all.
    pub fields: Option<BTreeSet<Box<str>>>,
}

impl Grant {
    /// Whether the grant is for this kind, in the catalogue form.
    #[must_use]
    pub fn covers(&self, kind: &str) -> bool {
        &*self.kind == "*"
            || kind == &*self.kind
            || kind
                .strip_prefix(&*self.kind)
                .is_some_and(|rest| rest.starts_with('/'))
    }

    /// Whether the grant permits an operation on a field of the kind.
    #[must_use]
    pub fn permits(&self, operation: &str, field: Option<&str>) -> bool {
        let operation_ok = self
            .operations
            .as_ref()
            .is_none_or(|ops| ops.contains(operation));
        let field_ok = match (field, &self.fields) {
            (Some(field), Some(fields)) => fields.contains(field),
            _ => true,
        };
        operation_ok && field_ok
    }
}

/// A built-in role, from the roles part of the catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    /// The ID, such as `manager`.
    pub id: Box<str>,
    /// The name on the device.
    pub native: Box<str>,
    /// Where it applies.
    pub scope: Scope,
    /// The login shells that it can have.
    pub shells: Vec<LoginShell>,
    /// Whether the account can run a shell on the device.
    pub device_shell: bool,
    /// The drivers of statistics that it can use.
    pub drivers: BTreeSet<Box<str>>,
    /// What it saves.
    pub save: Save,
    /// Whether it can merge configuration from input.
    pub merge: bool,
    /// The utilities that it can run.
    pub utilities: BTreeSet<Box<str>>,
    /// The name in messages.
    pub display: Box<str>,
    /// What it can change.
    pub grants: Vec<Grant>,
}

/// The roles part of the catalogue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roles {
    roles: BTreeMap<Box<str>, Role>,
}

fn bad(record: &Record, what: &str) -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.catalogue.roles",
        format!("{} {}: {what}", record.record, record.id),
    )
}

fn list(text: &str) -> BTreeSet<Box<str>> {
    text.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(Into::into)
        .collect()
}

impl Roles {
    /// Reads the roles part of a catalogue.
    ///
    /// # Errors
    /// `invalid` for a record with a fact that is not of its form, or a grant
    /// of a role that the part does not give.
    pub fn read(catalogue: &Catalogue) -> Result<Self, Problem> {
        let mut roles = BTreeMap::new();
        for record in catalogue.records_of(Part::Roles, "role") {
            let get = |name: &str| record.get(name).ok_or_else(|| bad(record, name));
            let yes = |name: &str| -> Result<bool, Problem> {
                match get(name)? {
                    "yes" => Ok(true),
                    "no" => Ok(false),
                    _ => Err(bad(record, name)),
                }
            };
            let role = Role {
                id: record.id.clone(),
                native: get("native")?.into(),
                scope: match get("scope")? {
                    "all" => Scope::All,
                    "partition" => Scope::Partition,
                    _ => return Err(bad(record, "scope")),
                },
                shells: list(get("shells")?)
                    .iter()
                    .map(|shell| LoginShell::named(shell).ok_or_else(|| bad(record, shell)))
                    .collect::<Result<_, _>>()?,
                device_shell: yes("device-shell")?,
                drivers: list(get("drivers")?),
                save: match get("save")? {
                    "all" => Save::All,
                    "partition" => Save::Partition,
                    _ => return Err(bad(record, "save")),
                },
                merge: yes("merge")?,
                utilities: list(record.get("utilities").unwrap_or_default()),
                display: get("display")?.into(),
                grants: vec![],
            };
            roles.insert(role.id.clone(), role);
        }
        for record in catalogue.records_of(Part::Roles, "grant") {
            let (role, kind) = record
                .id
                .split_once('#')
                .ok_or_else(|| bad(record, "the ID is not role#kind"))?;
            let operations = record
                .get("operations")
                .ok_or_else(|| bad(record, "operations"))?;
            let grant = Grant {
                kind: kind.into(),
                operations: (operations != "*").then(|| list(operations)),
                fields: record.get("fields").map(list),
            };
            roles
                .get_mut(role)
                .ok_or_else(|| bad(record, "no role record"))?
                .grants
                .push(grant);
        }
        Ok(Self { roles })
    }

    /// The role with this ID or native name.
    #[must_use]
    pub fn role(&self, name: &str) -> Option<&Role> {
        self.roles
            .get(name)
            .or_else(|| self.roles.values().find(|role| &*role.native == name))
    }

    /// Every role.
    pub fn iter(&self) -> impl Iterator<Item = &Role> {
        self.roles.values()
    }
}

/// The roles part of the catalogue of the adaptor.
///
/// # Panics
/// If the compiled catalogue has a roles part that does not read, which the
/// tests of the build prevent.
#[must_use]
pub fn roles() -> &'static Roles {
    static ROLES: OnceLock<Roles> = OnceLock::new();
    ROLES.get_or_init(|| Roles::read(crate::catalogue()).expect("the roles part reads"))
}

/// A probe or a refusal in this session, as evidence of what the account can
/// do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    /// What was tried, such as `read auth user`.
    pub probe: Box<str>,
    /// What the device gave, such as `ok` or the code of a problem.
    pub outcome: Box<str>,
}

/// What one session can do: the roles of its account, applied to the roles
/// part of the catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grants {
    by_partition: BTreeMap<Partition, Role>,
    /// The roles that the catalogue does not give. They grant nothing.
    unknown: BTreeMap<Partition, Box<str>>,
}

/// The coverage of a kind for one session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coverage {
    /// The session can read the kind.
    pub observable: bool,
    /// The session can change the kind, at least in part.
    pub manageable: bool,
}

fn partition_of(op: &Operation) -> &str {
    let owner = op.owner();
    if let Some(partition) = bigip_planner::baseline::partition(owner) {
        return partition;
    }
    owner
        .name
        .as_deref()
        .and_then(|name| name.strip_prefix('/'))
        .and_then(|name| name.split('/').next())
        .unwrap_or("Common")
}

fn denied(code: &str, message: String) -> Problem {
    let mut problem = Problem::new(Class::Denied, code, message);
    // The class is permanent for the session: another try gives the same.
    problem.retry = Advice::Never;
    problem
}

impl Grants {
    /// The grants of roles by partition. A role that the catalogue does not
    /// give grants nothing, so the session can only read.
    #[must_use]
    pub fn new(roles: &BTreeMap<Partition, Box<str>>) -> Self {
        let by_partition = roles
            .iter()
            .filter_map(|(partition, role)| {
                Some((partition.clone(), self::roles().role(role)?.clone()))
            })
            .collect();
        let unknown = roles
            .iter()
            .filter(|(_, role)| self::roles().role(role).is_none())
            .map(|(partition, role)| (partition.clone(), role.clone()))
            .collect();
        Self {
            by_partition,
            unknown,
        }
    }

    /// The role of the account in a partition.
    #[must_use]
    pub fn role_in(&self, partition: &str) -> Option<&Role> {
        self.by_partition
            .get(&Partition::Named(partition.into()))
            .or_else(|| self.by_partition.get(&Partition::All))
    }

    /// The partitions that a read can see: those of the account and
    /// `/Common`. A read of another partition never gives "absent".
    #[must_use]
    pub fn visible(&self) -> Option<BTreeSet<Box<str>>> {
        if self.by_partition.contains_key(&Partition::All) {
            return None;
        }
        let mut out: BTreeSet<Box<str>> = self
            .by_partition
            .keys()
            .filter_map(|partition| match partition {
                Partition::Named(name) => Some(name.clone()),
                Partition::All => None,
            })
            .collect();
        out.insert("Common".into());
        Some(out)
    }

    /// Whether the account has a shell on the device, which the tmctl driver,
    /// the connection table and file transfers need.
    #[must_use]
    pub fn device_shell(&self) -> bool {
        self.by_partition.values().any(|role| role.device_shell)
    }

    /// Whether some role of the account can use a driver of statistics.
    #[must_use]
    pub fn statistics_driver(&self, driver: &str) -> bool {
        self.by_partition
            .values()
            .any(|role| role.drivers.contains(driver))
    }

    /// Whether the device-wide role permits this statistics driver over a shell.
    #[must_use]
    pub fn shell_statistics_driver(&self, driver: &str) -> bool {
        self.by_partition
            .get(&Partition::All)
            .is_some_and(|role| role.device_shell && role.drivers.contains(driver))
    }

    /// Whether some role of the account can run a utility of the device,
    /// such as `files` or `ucs`.
    #[must_use]
    pub fn utility(&self, name: &str) -> bool {
        self.by_partition
            .values()
            .any(|role| role.utilities.contains(name))
    }

    /// Whether the account has roles only in named partitions.
    #[must_use]
    pub fn partition_only(&self) -> bool {
        !self.by_partition.contains_key(&Partition::All)
    }

    /// Whether some role of the account can merge configuration from input.
    #[must_use]
    pub fn merge(&self) -> bool {
        self.by_partition.values().any(|role| role.merge)
    }

    /// The coverage of a kind for this session.
    #[must_use]
    pub fn coverage(&self, kind: &str) -> Coverage {
        Coverage {
            observable: true,
            manageable: self
                .by_partition
                .values()
                .any(|role| role.grants.iter().any(|grant| grant.covers(kind))),
        }
    }

    /// Checks one operation on a field of a kind in a partition.
    ///
    /// # Errors
    /// `denied`, code `bigip.access.partition`, when the account has no role
    /// in the partition, and `bigip.access.not-in-role` when its role does not
    /// permit the operation. The message names the role and the partition.
    pub fn check(
        &self,
        kind: &str,
        operation: &str,
        field: Option<&str>,
        partition: &str,
    ) -> Result<(), Problem> {
        let Some(role) = self.role_in(partition) else {
            let unknown = self
                .unknown
                .get(&Partition::Named(partition.into()))
                .or_else(|| self.unknown.get(&Partition::All));
            if let Some(role) = unknown {
                return Err(denied(
                    "bigip.access.not-in-role",
                    format!("the catalogue does not say what the role {role} can change"),
                ));
            }
            // Every partition role reads /Common, and none changes it.
            if partition == "Common"
                && let Some(role) = self.by_partition.values().next()
            {
                return Err(denied(
                    "bigip.access.not-in-role",
                    format!(
                        "the role {} reads the partition Common and does not change it",
                        role.display
                    ),
                ));
            }
            return Err(denied(
                "bigip.access.partition",
                if partition == WHOLE_DEVICE {
                    "the account has no role for the whole device".into()
                } else {
                    format!("the account has no role in the partition {partition}")
                },
            ));
        };
        // A partition role reads /Common, and never changes it.
        let common = partition == "Common" && role.scope == Scope::Partition;
        let permitted = !common
            && role
                .grants
                .iter()
                .any(|grant| grant.covers(kind) && grant.permits(operation, field));
        if permitted {
            return Ok(());
        }
        let what = field.map_or_else(
            || format!("{operation} of {kind}"),
            |field| format!("{operation} of {kind} field {field}"),
        );
        Err(denied(
            "bigip.access.not-in-role",
            format!(
                "the role {} in the partition {partition} does not permit {what}",
                role.display
            ),
        ))
    }

    /// Checks every operation of a unit.
    ///
    /// # Errors
    /// As [`Self::check`], for the first operation that the grants do not
    /// permit.
    pub fn check_unit(&self, unit: &Unit) -> Result<(), Problem> {
        for op in &unit.operations {
            self.check(
                &op.target.kind.path(),
                operation_name(op),
                op.field.as_deref(),
                partition_of(op),
            )
            .map_err(|problem| problem.operation("adaptor.qualify"))?;
        }
        Ok(())
    }

    /// Classifies a refusal of the device for an operation. When the grants
    /// do not permit the operation, the refusal is by role, whatever the text
    /// of the device: `denied`, code `bigip.access.not-in-role`, with the
    /// native problem as its cause. REST gives such a refusal as a 400, not
    /// a 403. Otherwise the problem stays as it is.
    #[must_use]
    pub fn classify(&self, problem: Problem, op: &Operation) -> Problem {
        let refusal = matches!(
            problem.class,
            Class::Invalid | Class::Denied | Class::NotFound | Class::Refused
        );
        if !refusal {
            return problem;
        }
        match self.check(
            &op.target.kind.path(),
            operation_name(op),
            op.field.as_deref(),
            partition_of(op),
        ) {
            Ok(()) => problem,
            Err(mut by_role) => {
                by_role.delivery = problem.delivery;
                by_role.native.clone_from(&problem.native);
                by_role.operation.clone_from(&problem.operation);
                by_role.target.clone_from(&problem.target);
                by_role
            }
        }
    }

    fn save_partition_names(&self, partitions: &BTreeSet<Box<str>>) -> Option<String> {
        if partitions.is_empty() {
            return None;
        }
        let mut names = Vec::with_capacity(partitions.len());
        for partition in partitions {
            if &**partition == "all-partitions" {
                return None;
            }
            self.role_in(partition)?;
            write_name(partition, &mut names).ok()?;
        }
        input_line(&names)
    }

    /// Whether a save of these partitions is a full save.
    fn saves_all(&self, partitions: &BTreeSet<Box<str>>) -> bool {
        partitions.contains("Common")
            && self
                .by_partition
                .get(&Partition::All)
                .is_some_and(|role| role.save == Save::All)
            && partitions.iter().all(|partition| {
                self.role_in(partition)
                    .is_some_and(|role| role.save == Save::All)
            })
    }

    /// The tmsh command that saves a nonempty scope covered by the session's
    /// partition grants. A full save requires an all-partition grant.
    #[must_use]
    pub fn save_command(&self, partitions: &BTreeSet<Box<str>>) -> Option<String> {
        let names = self.save_partition_names(partitions)?;
        if self.saves_all(partitions) {
            Some("save sys config".into())
        } else {
            Some(format!("save sys config partitions {{ {names} }}"))
        }
    }

    /// The body of `POST /mgmt/tm/sys/config` that saves the scope of
    /// [`Self::save_command`] over REST.
    #[must_use]
    pub fn rest_save(&self, partitions: &BTreeSet<Box<str>>) -> Option<Json> {
        let names = self.save_partition_names(partitions)?;
        let mut body = json!({"command": "save"});
        if !self.saves_all(partitions) {
            body["options"] = json!([{"partitions": format!("{{ {names} }}")}]);
        }
        Some(body)
    }
}

/// What one session can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    /// The account.
    pub account: AccountRef,
    /// The login shell.
    pub shell: LoginShell,
    /// The role in each partition, as the device gives it.
    pub roles: BTreeMap<Partition, Box<str>>,
    /// The grants of the roles.
    pub grants: Grants,
    /// The probes and refusals of this session.
    pub evidence: Vec<Evidence>,
}

fn not_a_user(account: &AccountRef, what: &str) -> Problem {
    let mut problem = Problem::new(
        Class::Invalid,
        "bigip.access.user",
        format!("the user {} of {}: {what}", account.name, account.authority),
    );
    problem.retry = Advice::Never;
    problem
}

impl Access {
    /// The access of an account with these roles and this shell.
    #[must_use]
    pub fn new(
        account: AccountRef,
        shell: LoginShell,
        roles: BTreeMap<Partition, Box<str>>,
    ) -> Self {
        let grants = Grants::new(&roles);
        Self {
            account,
            shell,
            roles,
            grants,
            evidence: vec![],
        }
    }

    /// True if the account sees the objects of every partition. A load then
    /// proves with [`crate::Read::whole`] that an object is not there. BIG-IP
    /// can still refuse a kind to a role, which [`crate::Read::partial`] shows.
    #[must_use]
    pub fn sees_all_partitions(&self) -> bool {
        self.roles
            .get(&Partition::All)
            .is_some_and(|role| **role != *"no-access")
    }

    /// The access from the iControl REST form of the user.
    ///
    /// # Errors
    /// `invalid` when the reply has a shell that is not known or a role with
    /// no name.
    pub fn from_rest(account: AccountRef, user: &Json) -> Result<Self, Problem> {
        // REST leaves out a shell of `none`, the default.
        let shell = user
            .get("shell")
            .map_or(Some("none"), Json::as_str)
            .and_then(LoginShell::named)
            .ok_or_else(|| not_a_user(&account, "no login shell"))?;
        let mut roles = BTreeMap::new();
        for entry in user
            .get("partitionAccess")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
        {
            let name = entry.get("name").and_then(Json::as_str);
            let role = entry.get("role").and_then(Json::as_str);
            let (Some(name), Some(role)) = (name, role) else {
                return Err(not_a_user(&account, "a partition access with no role"));
            };
            roles.insert(Partition::named(name), role.into());
        }
        Ok(Self::new(account, shell, roles))
    }

    /// The access from the tmsh form of the user, in one line or more.
    ///
    /// # Errors
    /// `invalid` when the text has no user, no shell or a partition access
    /// with no role.
    pub fn from_tmsh(account: AccountRef, text: &str) -> Result<Self, Problem> {
        // tmsh writes each brace as a word, also in the one-line form, so
        // the words of the conf crates give the braces as words.
        let words = bigip_conf_tree::tmsh::words(text);
        let mut shell = None;
        let mut roles = BTreeMap::new();
        let mut depth = 0usize;
        let mut at = 0;
        while at < words.len() {
            match words[at].as_str() {
                "{" => depth += 1,
                "}" => depth = depth.saturating_sub(1),
                "shell" if depth == 1 => {
                    shell = words.get(at + 1).and_then(|w| LoginShell::named(w));
                    at += 1;
                }
                "partition-access" if depth == 1 => {
                    // partition-access { NAME { role ROLE } ... }
                    at += 2;
                    while at < words.len() && words[at] != "}" {
                        let name = &words[at];
                        let mut role = None;
                        at += 2;
                        while at < words.len() && words[at] != "}" {
                            if words[at] == "role" {
                                role = words.get(at + 1).cloned();
                                at += 1;
                            }
                            at += 1;
                        }
                        let role = role.ok_or_else(|| {
                            not_a_user(&account, "a partition access with no role")
                        })?;
                        roles.insert(Partition::named(name), role.into());
                        at += 1;
                    }
                }
                _ => {}
            }
            at += 1;
        }
        let shell = shell.ok_or_else(|| not_a_user(&account, "no login shell"))?;
        Ok(Self::new(account, shell, roles))
    }

    /// Reads the access of the account of a REST session. Every role can
    /// read its own user.
    ///
    /// # Errors
    /// The problem of the driver; as [`Self::from_rest`].
    pub fn read_rest<E: HttpExchange>(
        call: &Call,
        driver: &RestDriver<E>,
        account: AccountRef,
    ) -> Result<Self, Problem> {
        let path = format!("/mgmt/tm/auth/user/{}", encode_object_name(&account.name));
        let user = driver.get(call, &path)?;
        let mut access = Self::from_rest(account, &user)?;
        access.evidence.push(Evidence {
            probe: "read auth user through REST".into(),
            outcome: "ok".into(),
        });
        Ok(access)
    }

    /// Reads the access of the account of a tmsh session. The command names
    /// the user and starts from `/`, because a partition user sees other
    /// names relative to its partition.
    ///
    /// # Errors
    /// The problem of the driver; as [`Self::from_tmsh`].
    pub fn read_tmsh<C: TmshCarrier>(
        call: &Call,
        driver: &TmshDriver<C>,
        account: AccountRef,
    ) -> Result<Self, Problem> {
        if account
            .name
            .contains(|c: char| c.is_whitespace() || "{};\"".contains(c))
        {
            return Err(not_a_user(&account, "the name is not a tmsh word"));
        }
        let request = TmshRequest {
            command: Some(format!(
                "cd / ; list auth user {} partition-access shell",
                account.name
            )),
            input: None,
            secret: false,
        };
        let reply = driver.run(call, &request, crate::steps::ACCESS_READ.class)?;
        let mut access = Self::from_tmsh(account, &reply.stdout)?;
        access.evidence.push(Evidence {
            probe: "read auth user through tmsh".into(),
            outcome: "ok".into(),
        });
        Ok(access)
    }

    /// Whether the session has a device shell: a role with one, and a login
    /// shell or REST to reach it.
    #[must_use]
    pub fn device_shell(&self) -> bool {
        self.grants.device_shell()
    }

    /// Whether the session can use SFTP. A tmsh login shell has none.
    #[must_use]
    pub fn sftp(&self) -> bool {
        self.shell == LoginShell::Bash
    }
}

/// A reader of the access of an account over iControl REST.
#[must_use]
pub fn rest_reader(
    exchange: std::sync::Arc<dyn HttpExchange>,
    account: AccountRef,
) -> crate::appliance::AccessReader {
    let driver = RestDriver::new(exchange).with_classifier(crate::classify);
    std::sync::Arc::new(move |call: &Call| Access::read_rest(call, &driver, account.clone()))
}

/// A reader of the access of an account over tmsh.
#[must_use]
pub fn tmsh_reader(
    carrier: std::sync::Arc<dyn TmshCarrier>,
    account: AccountRef,
) -> crate::appliance::AccessReader {
    let driver = TmshDriver::new(carrier).with_classifier(crate::classify);
    std::sync::Arc::new(move |call: &Call| Access::read_tmsh(call, &driver, account.clone()))
}

/// One operation that a mechanism needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MechanismNeed {
    /// The kind, such as `ltm/pool`.
    pub kind: Box<str>,
    /// The capability operation, such as `set-field`.
    pub operation: Box<str>,
    /// The field, for an operation on a field.
    pub field: Option<Box<str>>,
}

impl MechanismNeed {
    /// An operation on a kind.
    #[must_use]
    pub fn new(kind: &str, operation: &str) -> Self {
        Self {
            kind: kind.into(),
            operation: operation.into(),
            field: None,
        }
    }

    /// An operation on one field of a kind.
    #[must_use]
    pub fn field(kind: &str, operation: &str, field: &str) -> Self {
        Self {
            field: Some(field.into()),
            ..Self::new(kind, operation)
        }
    }
}

impl fmt::Display for MechanismNeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of {}", self.operation, self.kind)?;
        if let Some(field) = &self.field {
            write!(f, " field {field}")?;
        }
        Ok(())
    }
}

/// A versioned implementation of a control, as a pack states it: the
/// operations to prepare it, and the operations of each release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mechanism {
    /// The ID, such as `weighted-data-group@1`.
    pub id: Box<str>,
    /// The operations to prepare the mechanism, one time.
    pub prepare: Vec<MechanismNeed>,
    /// The operations of each release.
    pub release: Vec<MechanismNeed>,
}

/// A mechanism that the role of a tenant can run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selected<'m> {
    /// The mechanism.
    pub mechanism: &'m Mechanism,
    /// The prepare operations that the role cannot do. The provider, or a
    /// tenant manager, does them in a prepare plan.
    pub provider: Vec<&'m MechanismNeed>,
}

impl Grants {
    /// Selects the first mechanism whose release operations the role in the
    /// partition permits.
    ///
    /// # Errors
    /// `denied`, code `bigip.access.no-mechanism`, when no mechanism fits.
    /// The message gives, for each mechanism, the operations that are
    /// missing, and the roles that have them.
    pub fn select<'m>(
        &self,
        mechanisms: &'m [Mechanism],
        partition: &str,
    ) -> Result<Selected<'m>, Problem> {
        let permitted = |need: &MechanismNeed| {
            self.check(
                &need.kind,
                &need.operation,
                need.field.as_deref(),
                partition,
            )
            .is_ok()
        };
        let mut reasons = Vec::new();
        for mechanism in mechanisms {
            let missing: Vec<&MechanismNeed> =
                mechanism.release.iter().filter(|n| !permitted(n)).collect();
            if missing.is_empty() {
                return Ok(Selected {
                    mechanism,
                    provider: mechanism.prepare.iter().filter(|n| !permitted(n)).collect(),
                });
            }
            let missing: Vec<String> = missing
                .iter()
                .map(|need| {
                    let holders: Vec<&str> = roles()
                        .iter()
                        .filter(|role| role.scope == Scope::Partition)
                        .filter(|role| {
                            role.grants.iter().any(|grant| {
                                grant.covers(&need.kind)
                                    && grant.permits(&need.operation, need.field.as_deref())
                            })
                        })
                        .map(|role| &*role.display)
                        .collect();
                    let holders = if holders.is_empty() {
                        "Administrator".to_owned()
                    } else {
                        holders.join(", ")
                    };
                    format!("{need} ({holders})")
                })
                .collect();
            reasons.push(format!("{}: {}", mechanism.id, missing.join("; ")));
        }
        let role = self
            .role_in(partition)
            .map_or("no role", |role| &*role.display);
        Err(denied(
            "bigip.access.no-mechanism",
            format!(
                "no mechanism fits the role {role} in the partition {partition}: {}",
                reasons.join(" | ")
            ),
        ))
    }
}

#[cfg(test)]
mod tests;

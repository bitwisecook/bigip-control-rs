// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The items of a definition. One table gives the types, the JSON names and the
//! words of the text form, so the three cannot become different.

use std::{convert::Infallible, fmt, net::IpAddr, panic::Location, str::FromStr};

use ipnet::IpNet;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::{
    Amounts, Call, Endpoint, Error, Field, Functions, Labels, Prefix,
    call::Answers,
    field::{Known, Shape, Slot, is_unset, one_value, values},
};

macro_rules! words {
    ($(
        $(#[$doc:meta])*
        $name:ident { $($(#[$vdoc:meta])* $variant:ident = $word:literal),+ $(,)? }
    )+) => {
        $(
            $(#[$doc])*
            #[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
            #[non_exhaustive]
            pub enum $name {
                $($(#[$vdoc])* #[serde(rename = $word)] $variant,)+
            }

            impl $name {
                #[must_use]
                pub const fn as_str(self) -> &'static str {
                    match self {
                        $(Self::$variant => $word,)+
                    }
                }
            }

            impl fmt::Display for $name {
                fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    formatter.write_str(self.as_str())
                }
            }
        )+
        values!($($name => $name),+);
        one_value!($($name),+);
    };
}

words! {
    /// The service that a provider offers to the estate.
    ProviderKind {
        #[default]
        Ipam = "ipam",
        ActiveDirectory = "active-directory",
        Ldap = "ldap",
        Radius = "radius",
        Tacacs = "tacacs",
        Oidc = "oidc",
        OAuth = "oauth",
        Saml = "saml",
        Kerberos = "kerberos",
    }

    /// The configuration that a group shares, or that a role changes.
    Configures {
        #[default]
        Ltm = "ltm",
        Gtm = "gtm",
    }

    /// How the members of a group get the same configuration.
    SyncMode {
        /// Each member has its own writer.
        #[default]
        None = "none",
        Automatic = "automatic",
        Manual = "manual",
    }

    /// Who can change the configuration. A plan writes only where it is
    /// `managed` or `delegated`.
    Management {
        #[default]
        Managed = "managed",
        Delegated = "delegated",
        Borrowed = "borrowed",
        Observed = "observed",
        Static = "static",
    }

    /// What a role does with TLS.
    Tls {
        /// The role decrypts TLS.
        #[default]
        End = "end",
        /// The role sees only the address, the port and the host name.
        Pass = "pass",
    }

    /// What selects the far end of a link for a request.
    LinkBy {
        #[default]
        Address = "address",
        /// The host name, so that applications can share an address.
        Host = "host",
    }

    /// What traffic on a link uses.
    Over {
        #[default]
        Network = "network",
        /// The iRule command `virtual`, which gives a connection to another
        /// virtual server on the same device.
        Virtual = "virtual",
    }

    /// What goes over a link.
    Carries {
        #[default]
        Traffic = "traffic",
        /// An answer that names the far end.
        Dns = "dns",
    }

    /// What the next hop of a route advertises.
    Advertise {
        #[default]
        Prefix = "prefix",
        /// Each address on its own, so that one address can leave a site.
        Address = "address",
    }
}

impl Management {
    /// True if a plan can write.
    #[must_use]
    pub const fn is_writable(self) -> bool {
        matches!(self, Self::Managed | Self::Delegated)
    }
}

/// What selects the units of a role.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum RoleBy {
    #[default]
    Application,
    /// All ports of one address use the same unit.
    Address,
    /// A label such as `project`. The application must give its value.
    Label(String),
}

impl RoleBy {
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Application => "application",
            Self::Address => "address",
            Self::Label(label) => label,
        }
    }
}

impl FromStr for RoleBy {
    type Err = Infallible;

    fn from_str(word: &str) -> Result<Self, Infallible> {
        Ok(word.into())
    }
}

impl From<&str> for RoleBy {
    fn from(word: &str) -> Self {
        match word {
            "application" => Self::Application,
            "address" => Self::Address,
            label => Self::Label(label.to_owned()),
        }
    }
}

impl Serialize for RoleBy {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for RoleBy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|word| word.as_str().into())
    }
}

values!(RoleBy => RoleBy, &str => RoleBy);
one_value!(RoleBy);

/// How the text form writes an item.
pub(crate) struct Grammar {
    pub(crate) word: &'static str,
    pub(crate) keys: &'static [&'static str],
    pub(crate) options: &'static [(&'static str, Shape)],
}

/// The count depends on the application, so a placement asks it.
const LATER: &str = "role count";

macro_rules! stored {
    (Call $($type:ty)?) => { Option<Call> };
    (Flag $($type:ty)?) => { bool };
    ($shape:ident $type:ty) => { Option<Field<$type>> };
}

macro_rules! setter {
    ($(#[$doc:meta])* Call $field:ident) => {
        $(#[$doc])*
        #[must_use]
        pub fn $field(mut self, function: Call) -> Self {
            self.$field = Some(function);
            self
        }
    };
    ($(#[$doc:meta])* Flag $field:ident) => {
        $(#[$doc])*
        #[must_use]
        pub fn $field(mut self) -> Self {
            self.$field = true;
            self
        }
    };
    ($(#[$doc:meta])* $shape:ident $field:ident $type:ty) => {
        $(#[$doc])*
        #[must_use]
        pub fn $field(mut self, value: impl Into<Field<$type>>) -> Self {
            self.$field = Some(value.into());
            self
        }
    };
}

macro_rules! items {
    ($(
        $(#[$doc:meta])*
        $item:ident $word:literal ($($(#[$kdoc:meta])* $key:ident: $ktype:ty = $kname:literal),+) {
            $($(#[$fdoc:meta])* $field:ident: $shape:ident $(<$type:ty>)? = $option:literal,)*
        }
    )+) => {
        $(
            $(#[$doc])*
            #[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
            #[serde(deny_unknown_fields)]
            #[non_exhaustive]
            pub struct $item {
                $($(#[$kdoc])* #[serde(rename = $kname)] pub $key: $ktype,)+
                $(
                    $(#[$fdoc])*
                    #[serde(default, rename = $option, skip_serializing_if = "is_unset")]
                    pub $field: stored!($shape $($type)?),
                )*
                /// Where the item is in the definition, such as `estate.py:42`.
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub origin: Option<String>,
            }

            impl $item {
                #[must_use]
                #[track_caller]
                pub fn new($($key: impl Into<$ktype>),+) -> Self {
                    let origin = Location::caller();
                    Self {
                        $($key: $key.into(),)+
                        $($field: Default::default(),)*
                        origin: Some(format!("{}:{}", origin.file(), origin.line())),
                    }
                }

                $(setter!($(#[$fdoc])* $shape $field $($type)?);)*

                fn calls(&self) -> impl Iterator<Item = &Call> {
                    [$(self.$field.call()),*].into_iter().flatten()
                }

                /// The item as a function gets it: without its functions and
                /// its origin.
                pub(crate) fn view(&self) -> Result<Value, Error> {
                    let mut view = serde_json::to_value(self)
                        .map_err(|error| Error::Invalid(error.to_string()))?;
                    if let Some(view) = view.as_object_mut() {
                        view.retain(|key, value| key != "origin" && value.get("$call").is_none());
                    }
                    Ok(view)
                }

                fn settle(&mut self, answers: &Answers) -> Result<(), Error> {
                    if self.calls().next().is_none() {
                        return Ok(());
                    }
                    // The other functions of the item can use its labels.
                    for labels in [true, false] {
                        let view = self.view()?;
                        $(
                            let point = concat!($word, " ", $option);
                            if labels == ($option == "labels") && point != LATER {
                                self.$field.settle(answers, point, &view)?;
                            }
                        )*
                    }
                    Ok(())
                }

                pub(crate) const GRAMMAR: Grammar = Grammar {
                    word: $word,
                    keys: &[$($kname),+],
                    options: &[$(($option, Shape::$shape)),*],
                };
            }

            impl From<$item> for Item {
                fn from(item: $item) -> Self {
                    Self::$item(item.into())
                }
            }
        )+

        /// One statement of a definition.
        #[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
        #[non_exhaustive]
        pub enum Item {
            $(#[serde(rename = $word)] $item(Box<$item>),)+
            /// A statement of the user. Its function returns more items.
            #[serde(rename = "use")]
            Use(Use),
        }

        pub(crate) const GRAMMARS: &[Grammar] = &[$($item::GRAMMAR),+];

        impl Item {
            pub(crate) fn set_origin(&mut self, origin: String) {
                match self {
                    $(Self::$item(item) => item.origin = Some(origin),)+
                    Self::Use(item) => item.origin = Some(origin),
                }
            }

            pub(crate) fn bind(&mut self, functions: &Functions) {
                match self {
                    $(Self::$item(item) => { $(item.$field.bind(functions);)* })+
                    Self::Use(item) => item.function.bind(functions),
                }
            }

            pub(crate) fn calls(&self) -> Vec<&Call> {
                match self {
                    $(Self::$item(item) => item.calls().collect(),)+
                    Self::Use(item) => vec![&item.function],
                }
            }

            /// Puts the answers in the place of the functions that give a value.
            pub(crate) fn settle(&mut self, answers: &Answers) -> Result<(), Error> {
                match self {
                    $(Self::$item(item) => item.settle(answers),)+
                    Self::Use(_) => Ok(()),
                }
            }
        }
    };
}

items! {
    /// A range in which each address has one meaning: a VRF, a VPC, a tenant or
    /// the internet.
    Space "space" (name: String = "name") {
        /// The route domain of the space on each device that does not give
        /// another one.
        route_domain: Number<u32> = "route-domain",
    }

    /// A location: a data centre, a cloud region or a shop.
    Site "site" (name: String = "name") {
        /// Each device of the site also gets these labels.
        labels: Labels<Labels> = "labels",
        /// The worker that is near the devices of this site.
        worker: Text<String> = "worker",
    }

    /// A security zone.
    Zone "zone" (name: String = "name") {
        labels: Labels<Labels> = "labels",
    }

    /// A range of addresses with one use.
    Network "network" (prefix: IpNet = "prefix") {
        name: Text<String> = "name",
        space: Text<String> = "space",
        vlan: Number<u16> = "vlan",
        site: Text<String> = "site",
        zone: Text<String> = "zone",
        labels: Labels<Labels> = "labels",
    }

    /// Equipment that traffic goes through. Only a BIG-IP has configuration
    /// that a plan can change.
    Device "device" (name: String = "name") {
        site: Text<String> = "site",
        /// The space of the addresses without a route domain.
        space: Text<String> = "space",
        /// `bigip` if not set. Other words are free, such as `firewall`.
        kind: Text<String> = "kind",
        /// The management address or host name.
        address: Text<String> = "address",
        /// The identity that the device reports, such as its chassis ID.
        identity: Text<String> = "identity",
        version: Text<String> = "version",
        modules: List<Vec<String>> = "modules",
        labels: Labels<Labels> = "labels",
        capacity: Amounts<Amounts> = "capacity",
        used: Amounts<Amounts> = "used",
        /// The space of each route domain on this device.
        route_domains: Labels<Labels> = "route-domains",
        tier: Number<i32> = "tier",
        title: Text<String> = "title",
    }

    /// Devices that share configuration or that replace each other.
    Group "group" (name: String = "name") {
        members: List<Vec<String>> = "members",
        configures: Text<Configures> = "configures",
        sync: Text<SyncMode> = "sync",
        /// The member that gets the changes of a synchronised group. The first
        /// member if not set.
        writer: Text<String> = "writer",
        /// `active-standby`, `active-active` or a word of the user.
        serving: Text<String> = "serving",
        /// The address that the active member has. Devices that use the group as
        /// their next hop send traffic there.
        floating: Text<IpAddr> = "floating",
    }

    /// A job that devices do. A device can have more than one role.
    Role "role" (name: String = "name") {
        devices: List<Vec<String>> = "devices",
        labels: Labels<Labels> = "labels",
        /// Gets a device, and says if it has the role.
        matching: Call = "where",
        /// The modules that a device must have.
        modules: List<Vec<String>> = "modules",
        configures: Text<Configures> = "configures",
        by: Text<RoleBy> = "by",
        /// How many units an application gets, in each `per`. All if not set.
        count: Number<u32> = "count",
        /// The label that divides the units, such as `site`.
        per: Text<String> = "per",
        /// A label whose values must be different, such as `rack`.
        spread: Text<String> = "spread",
        /// Gets a unit, and returns its score. The highest score is first.
        prefer: Call = "prefer",
        /// Gets all possible units of one part, and returns the names to use.
        choose: Call = "choose",
        /// Gets a unit, and returns the address that the application has there.
        /// It is for roles in which each unit has its own address.
        address: Call = "address",
        tls: Text<Tls> = "tls",
        /// The folder for the objects of an application, such as `/uat`.
        folder: Text<String> = "folder",
        /// The space of those objects.
        space: Text<String> = "space",
        management: Text<Management> = "management",
        tier: Number<i32> = "tier",
    }

    /// Traffic that goes from some devices to others.
    Link "link" (from: String = "from", to: String = "to") {
        /// A label that both ends must share, such as `site`.
        within: Text<String> = "within",
        /// Gets a device at the start, and returns the devices that it reaches.
        targets: Call = "targets",
        by: Text<LinkBy> = "by",
        over: Text<Over> = "over",
        /// The space at the far end, if it is different.
        into_space: Text<String> = "into",
        /// The far end gets the traffic with the same destination address.
        same_address: Flag = "same-address",
        carries: Text<Carries> = "carries",
        title: Text<String> = "title",
    }

    /// The next hop for a range of addresses.
    Route "route" (to: IpNet = "to") {
        /// Devices, groups or roles. More than one means that each can get the
        /// traffic, as with anycast.
        via: List<Vec<String>> = "via",
        /// Gets a flow, and returns the names of the next devices.
        next: Call = "next",
        space: Text<String> = "space",
        /// The space after the next hop, if it is different.
        into_space: Text<String> = "into",
        /// The devices that have the route. All if not set.
        on: List<Vec<String>> = "on",
        /// The route is only in places with these labels. Half of the sites can
        /// announce one anycast address, and the other half a different one.
        within: Labels<Labels> = "within",
        metric: Number<u32> = "metric",
        /// `static`, `bgp` or a word of the user.
        source: Text<String> = "source",
        advertise: Text<Advertise> = "advertise",
    }

    /// A translation of destination addresses.
    Nat "nat" (name: String = "name") {
        at: Text<String> = "at",
        outside: Text<Prefix> = "outside",
        /// A range of the same size as `outside`.
        inside: Text<Prefix> = "inside",
        outside_port: Number<u16> = "outside-port",
        inside_port: Number<u16> = "inside-port",
        outside_space: Text<String> = "outside-space",
        inside_space: Text<String> = "inside-space",
        /// Gets a flow from the outside, and returns its destination on the
        /// inside.
        translate: Call = "translate",
        /// Gets an inside endpoint, and returns the outside endpoints.
        publish: Call = "publish",
    }

    /// A translation of source addresses.
    Snat "snat" (name: String = "name") {
        at: Text<String> = "at",
        /// The sources that it changes. All if not set.
        sources: List<Vec<IpNet>> = "sources",
        to: List<Vec<IpNet>> = "to",
        /// Gets a flow, and returns the new source address.
        choose: Call = "choose",
    }

    /// An IP address management or authentication service.
    Provider "provider" (name: String = "name") {
        kind: Text<ProviderKind> = "kind",
        /// Where the service runs. The site can contain external services.
        site: Text<String> = "site",
        /// Devices, groups or roles that host the service.
        on: List<Vec<String>> = "on",
        /// The service address, issuer or metadata URL. Do not include credentials.
        endpoint: Text<String> = "endpoint",
        /// Devices, groups or roles that consume the service.
        used_by: List<Vec<String>> = "used-by",
        labels: Labels<Labels> = "labels",
    }

    /// A DNS zone, and who answers for it.
    DnsZone "dns-zone" (name: String = "name") {
        by: Text<String> = "by",
        /// The space in which clients use the addresses of the zone.
        space: Text<String> = "space",
        /// Gets a host name, and returns its addresses.
        records: Call = "records",
    }

    /// An address on a device.
    Interface "interface" (device: String = "device", name: String = "name") {
        address: Text<IpNet> = "address",
        space: Text<String> = "space",
        zone: Text<String> = "zone",
        /// The address moves with its traffic group.
        floating: Flag = "floating",
    }

    /// Something on a device that gets traffic, and where the traffic goes.
    Listener "listener" (device: String = "device", object: String = "object") {
        /// A listener without an address gets traffic only from another virtual
        /// server.
        address: Text<Endpoint> = "address",
        /// The space of the address, if it is not the space of the device.
        space: Text<String> = "space",
        /// The host names that it accepts. All if not set.
        names: List<Vec<String>> = "names",
        targets: List<Vec<Endpoint>> = "targets",
        /// The device does not advertise the address now.
        withdrawn: Flag = "withdrawn",
    }

    /// Configuration that another tool or team owns.
    Folder "folder" (path: String = "path") {
        /// Devices, groups or roles. All if not set.
        on: List<Vec<String>> = "on",
        owner: Text<String> = "owner",
        management: Text<Management> = "management",
    }

    /// A thing whose meaning only the user knows, such as a range of addresses
    /// for virtual servers. The functions that get a unit see those on it.
    Custom "custom" (kind: String = "kind", name: String = "name") {
        /// The version of the kind.
        version: Number<u32> = "version",
        labels: Labels<Labels> = "labels",
        /// Devices, groups or roles. No unit has it if not set.
        on: List<Vec<String>> = "on",
    }

    /// A limit that devices share.
    Limit "limit" (name: String = "name") {
        /// Devices, groups or roles. All if not set.
        on: List<Vec<String>> = "on",
        /// The label whose devices share the limit, such as `chassis`. All
        /// devices share it if not set.
        per: Text<String> = "per",
        /// The amount `changes` is how many units can change together. Each
        /// other amount is capacity.
        amounts: Amounts<Amounts> = "amounts",
    }

    /// A rule of the user. Each function returns a message for each fault, and
    /// nothing if there is none.
    Rule "rule" (name: String = "name") {
        /// Gets each device, when the snapshot is made.
        device: Call = "device",
        /// Gets each placement.
        placement: Call = "placement",
        /// Gets each change to an object, before a plan writes.
        change: Call = "change",
    }

    /// A function that answers one sort of question for the full estate.
    Lookup "lookup" (question: String = "question") {
        with: Call = "with",
    }
}

impl Custom {
    /// The value of a label, or `None` while a function must still give it.
    #[must_use]
    pub fn label(&self, name: &str) -> Option<&str> {
        self.labels.known()?.get(name).map(String::as_str)
    }
}

/// A statement of the user, such as `shop leeds -region eu`.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Use {
    pub function: Call,
    #[serde(default, skip_serializing_if = "Labels::is_empty")]
    pub options: Labels,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

impl From<Use> for Item {
    fn from(item: Use) -> Self {
        Self::Use(item)
    }
}

macro_rules! references {
    ($($item:ident),*) => {$(
        impl From<&$item> for String {
            fn from(item: &$item) -> Self {
                item.name.clone()
            }
        }

        impl From<&$item> for Field<String> {
            fn from(item: &$item) -> Self {
                Self::Value(item.name.clone())
            }
        }
    )*};
}
references!(Space, Site, Zone, Device, Group, Role);

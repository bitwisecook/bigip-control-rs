// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Defines an estate of BIG-IP devices, and places applications on it.
//!
//! - An [`Estate`] is a list of items: devices, groups, roles, links,
//!   networks, translations and more. A program makes it, or
//!   [`Estate::from_text`] reads it.
//! - A [`Snapshot`] is the estate after all its functions gave an answer. It
//!   has the indexes for the questions of a planner.
//! - [`Snapshot::place`] selects the units for one application, and
//!   [`Snapshot::check`] compares changes with the rules.
//!
//! The functions of the user run only in the program of the user. If the
//! snapshot does not have the function, it returns [`Error::Asks`] with all the
//! questions that it has. The host answers them and tries again.
//!
//! ```
//! use bigip_estate::{Demand, Device, Estate, Group, SyncMode};
//!
//! let mut estate = Estate::new("office");
//! estate
//!     .add(Device::new("lb-a").address("10.20.0.2"))
//!     .add(Device::new("lb-b").address("10.20.0.3"))
//!     .add(Group::new("lb").members(["lb-a", "lb-b"]).sync(SyncMode::Automatic));
//!
//! let snapshot = estate.snapshot([])?;
//! let wiki = snapshot.place(&Demand::new("wiki", ["lb"]).addresses(["10.20.1.15".parse()?]))?;
//! assert_eq!(wiki.units("lb")[0].devices, ["lb-a", "lb-b"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod address;
mod call;
mod change;
pub mod composition;
pub mod contracts;
pub mod definitions;
pub mod endpoints;
mod error;
mod field;
pub mod inventory;
mod item;
pub mod placement;
mod snapshot;
mod text;
mod traffic;
pub mod vendor;

pub use address::{Endpoint, Prefix};
/// The address value of `bigip-object`, which an [`Endpoint`] holds.
pub use bigip_object::Address;
pub use call::{Answer, Call, Functions, Question};
pub use change::{Action, Change, Member, Violation};
pub use error::Error;
pub use field::{Amounts, Field, Labels};
pub use item::{
    Advertise, Carries, Configures, Custom, Device, DnsZone, Folder, Group, Interface, Item, Limit,
    Link, LinkBy, Listener, Lookup, Management, Nat, Network, Over, Provider, ProviderKind, Role,
    RoleBy, Route, Rule, Site, Snat, Space, SyncMode, Tls, Use, Zone,
};
pub use placement::{
    Authority, AuthorityKind, Correction, Demand, DnsAnswer, Part, Placement, Unit,
};
pub use snapshot::{Architecture, Edge, Snapshot};
pub use traffic::{Flow, Hop, Step};

use serde::{Deserialize, Serialize};

/// A definition: a name, and items in the order in which the user gave them.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Estate {
    pub name: String,
    #[serde(default)]
    pub items: Vec<Item>,
}

impl Estate {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            items: Vec::new(),
        }
    }

    pub fn add(&mut self, item: impl Into<Item>) -> &mut Self {
        self.items.push(item.into());
        self
    }

    /// Gives the code to each name of a function in the definition.
    pub fn bind(&mut self, functions: &Functions) {
        for item in &mut self.items {
            item.bind(functions);
        }
    }
}

impl<T: Into<Item>> Extend<T> for Estate {
    fn extend<I: IntoIterator<Item = T>>(&mut self, items: I) {
        self.items.extend(items.into_iter().map(Into::into));
    }
}

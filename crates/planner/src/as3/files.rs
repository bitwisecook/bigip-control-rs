// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The temporary files of a deployment, and which of them are its own.
//!
//! AS3 writes the content of some items to a folder of the device before it
//! changes the configuration. The name of most files is the path of the item, so
//! it has the tenant. AS3 names the others only by the item, and a different
//! tenant can have the same name. Those files are never removed.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

/// The folder that AS3 writes to.
pub const FOLDER: &str = "/var/config/rest/downloads";
/// The endings of a file whose name has only the item.
const ITEM_ENDINGS: [&str; 4] = ["", ".xml", ".tar", ".tar.gz"];

/// Why a file stays on the device.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// The file was there before the request.
    WasThereBefore,
    /// Another AS3 request ran in the same time, so the file can be its own.
    OtherRequest,
    /// AS3 names the file without the tenant, so it can be of another tenant.
    NoTenantInName,
    /// AS3 does not show the task of the request, so it can still need the file.
    InDoubt,
    /// The account cannot look in the folder.
    NoAccess,
    /// The device did not remove it.
    Failed,
}

/// What happened to a temporary file.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileState {
    Removed,
    Left(Reason),
}

/// One temporary file of a deployment.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub struct TemporaryFile {
    /// The full path. Without access to the folder, the name can have an ending
    /// that is not here, and the file is possibly not there.
    pub path: String,
    pub state: FileState,
}

impl TemporaryFile {
    #[must_use]
    pub fn new(name: &str, state: FileState) -> Self {
        Self {
            path: format!("{FOLDER}/{name}"),
            state,
        }
    }
}

/// What the device had immediately before the request.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct FilesBefore {
    /// The files with a name of the deployment. `None` if the look failed.
    pub names: Option<BTreeSet<String>>,
    /// The AS3 tasks of that time.
    pub tasks: BTreeSet<String>,
}

/// The names that AS3 gives to the files of one tenant.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FileNames {
    /// The start of each name that has the tenant.
    own: BTreeSet<String>,
    /// The item of each file that has no tenant in its name.
    shared: BTreeSet<String>,
}

impl FileNames {
    /// The names for the tenant of a declaration.
    #[must_use]
    pub fn of(tenant: &str, declaration: &Json) -> Self {
        let mut names = Self::default();
        names.collect(&format!("_{tenant}"), &declaration[tenant]);
        names
    }

    fn collect(&mut self, path: &str, block: &Json) {
        for (name, item) in block.as_object().into_iter().flatten() {
            let path = format!("{path}_{name}");
            let has = |property: &str| item.get(property).is_some();
            match item["class"].as_str() {
                Some("Certificate" | "CA_Bundle") => _ = self.own.insert(path),
                Some("Monitor") if has("script") => _ = self.own.insert(path),
                Some("iFile") if has("iFile") => _ = self.own.insert(path),
                Some("Data_Group") if has("externalFilePath") => _ = self.own.insert(path),
                Some(
                    "WAF_Policy"
                    | "Access_Profile"
                    | "Per_Request_Access_Policy"
                    | "Ping_Access_Agent_Properties",
                ) => _ = self.shared.insert(name.clone()),
                Some("Application") | None => self.collect(&path, item),
                Some(_) => {}
            }
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.own.is_empty() && self.shared.is_empty()
    }

    /// The start of each name that has the tenant.
    pub fn own(&self) -> impl Iterator<Item = &str> {
        self.own.iter().map(String::as_str)
    }

    /// The items whose files have no tenant in the name.
    pub fn shared(&self) -> impl Iterator<Item = &str> {
        self.shared.iter().map(String::as_str)
    }

    /// Whether the tenant is in the name of this file. The name is one that a
    /// command can have.
    #[must_use]
    pub fn is_own(&self, name: &str) -> bool {
        is_plain(name)
            && self.own.iter().any(|start| {
                let rest = name.strip_prefix(start.as_str());
                rest.is_some_and(is_ending)
            })
    }

    /// Whether AS3 gives this name to an item, without the tenant.
    #[must_use]
    pub fn is_shared(&self, name: &str) -> bool {
        self.shared.iter().any(|item| {
            let rest = name.strip_prefix(item.as_str());
            rest.is_some_and(|rest| ITEM_ENDINGS.contains(&rest))
        })
    }
}

/// Nothing, or `.ending`, or `-bundle.ending`.
fn is_ending(rest: &str) -> bool {
    let rest = rest.strip_prefix("-bundle").unwrap_or(rest);
    rest.strip_prefix('.').map_or(rest.is_empty(), |ending| {
        !ending.is_empty() && ending.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

/// Whether a name has only characters without a meaning for a shell or a path.
#[must_use]
pub fn is_plain(name: &str) -> bool {
    let is_permitted = |byte: u8| byte.is_ascii_alphanumeric() || b"_-.".contains(&byte);
    name.bytes().all(is_permitted) && name.bytes().any(|byte| byte != b'.')
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn names() -> FileNames {
        let declaration = json!({"class": "ADC", "Shop": {"class": "Tenant", "A1": {
            "class": "Application",
            "web": {"class": "Certificate"},
            "probe": {"class": "Monitor", "script": "x"},
            "http": {"class": "Monitor", "monitorType": "http"},
            "waf": {"class": "WAF_Policy"},
            "odd$(id)": {"class": "iFile", "iFile": "x"},
            "folder": {"list": {"class": "Data_Group", "externalFilePath": "x"}},
        }}, "Other": {"class": "Tenant", "A1": {
            "class": "Application", "web": {"class": "Certificate"},
        }}});
        FileNames::of("Shop", &declaration)
    }

    #[test]
    fn only_a_plain_name_with_the_tenant_is_own() {
        let names = names();
        for name in [
            "_Shop_A1_web",
            "_Shop_A1_web.crt",
            "_Shop_A1_web-bundle.crt",
            "_Shop_A1_probe",
            "_Shop_A1_folder_list",
        ] {
            assert!(names.is_own(name), "{name}");
        }
        for name in [
            "_Other_A1_web.crt",
            "_Shop_A1_website",
            "_Shop_A1_web.",
            "_Shop_A1_web.crt/../../x",
            "_Shop_A1_web.c'rt",
            "_Shop_A1_http",
            "_Shop_A1_odd$(id)",
            "waf.xml",
            "appsvcs_update.cli",
        ] {
            assert!(!names.is_own(name), "{name}");
        }
        assert!(names.is_shared("waf.xml") && !names.is_shared("waf.txt"));
    }

    #[test]
    fn a_name_for_a_command_has_no_other_meaning() {
        for name in ["", ".", "..", "a b", "a/b", "a;b", "a\nb", "é"] {
            assert!(!is_plain(name), "{name:?}");
        }
        assert!(is_plain("_Shop_A1_web.crt"));
    }
}

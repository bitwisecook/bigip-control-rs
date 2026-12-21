// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

/// The name of a tmsh component, such as `ltm virtual` or `sys crypto cert`.
///
/// The name of a module, such as `ltm`, selects the components in it, and `/`
/// selects all modules. The manual also has pages such as `glob`.
///
/// The driver has no list of the components. A component depends on the version
/// and the modules of the device, so the device decides if it exists.
///
/// ```
/// use bigip_driver_tmsh::query::Component;
///
/// let component: Component = "ltm profile client-ssl".parse()?;
/// assert_eq!(component.as_str(), "ltm profile client-ssl");
/// assert!("ltm virtual; reboot".parse::<Component>().is_err());
/// # Ok::<(), bigip_driver_tmsh::query::ComponentError>(())
/// ```
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct Component(String);

const ROOT: &str = "/";

/// The text is not the name of a component.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("{0:?} is not a tmsh component, for example \"ltm virtual\"")]
pub struct ComponentError(String);

impl Component {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns all modules.
    #[must_use]
    pub fn root() -> Self {
        Self(ROOT.into())
    }

    /// Returns true for all modules together.
    #[doc(hidden)]
    #[must_use]
    pub fn is_root(&self) -> bool {
        self.0 == ROOT
    }

    #[doc(hidden)]
    pub fn words(&self) -> impl Iterator<Item = String> {
        self.0
            .split(' ')
            .filter(|word| *word != ROOT)
            .map(str::to_owned)
    }
}

impl FromStr for Component {
    type Err = ComponentError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text == ROOT || text.split(' ').all(is_component_word) {
            Ok(Self(text.into()))
        } else {
            Err(ComponentError(text.into()))
        }
    }
}

/// A word has small letters, digits, `-` and `_`, and starts with a letter or a
/// digit.
fn is_component_word(word: &str) -> bool {
    word.starts_with(|first: char| first.is_ascii_alphanumeric())
        && word
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_".contains(&byte))
        && !super::write::writes_a_file(word)
}

impl TryFrom<String> for Component {
    type Error = ComponentError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<Component> for String {
    fn from(component: Component) -> Self {
        component.0
    }
}

impl fmt::Display for Component {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_component_has_plain_words() {
        for text in [
            "ltm virtual",
            "sys crypto cert-validator ocsp",
            "ltm message-routing sip profile session",
            "net dns64",
            "ltm",
            "/",
        ] {
            assert_eq!(text.parse::<Component>().unwrap().to_string(), text);
        }
        for text in [
            "",
            "/ ltm",
            "ltm  virtual",
            " ltm virtual",
            "ltm virtual ",
            "ltm Virtual",
            "ltm virtual;reboot",
            "ltm virtual /Common/web",
            "ltm virtual\nreboot",
            "ltm virtual *",
            "sys connection save-to-file",
        ] {
            assert_eq!(text.parse::<Component>(), Err(ComponentError(text.into())));
        }
    }
}

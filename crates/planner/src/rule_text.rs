// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Text that has the same meaning in more than one form: an iRule and the
//! monitors of a pool. A device does not keep the whitespace at its ends
//! (LAB-36), so an exact comparison can stay different after each write.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use bigip_conf_tree::objects::port_number;
use bigip_object::{Address, Endpoint, Field, FieldState, Form, Kind, Value};

use crate::baseline::network_objects::{canonical_address, canonical_prefix};
use crate::policy_text;

/// True when both values are the same text of an iRule or a tmsh script, apart
/// from the whitespace before the first word and after the last one. The text
/// between them compares exactly, with its line ends. Also true for two monitor rules
/// that need the same monitors, and for text that is the written form of the
/// other value. For another field, true when the values are equal.
#[must_use]
pub fn same(kind: &Kind, field: &str, one: &Value, other: &Value) -> bool {
    match (one, other) {
        // REST gives a time as text in UTC, and the view has its seconds.
        (Value::Integer(at), Value::Text(text)) | (Value::Text(text), Value::Integer(at))
            if Form::Time.read(text) == Value::Integer(*at) =>
        {
            true
        }
        (Value::Text(one), Value::Text(other))
            if matches!(kind.path().as_str(), "ltm/rule" | "cli/script")
                && matches!(field, "code" | "definition") =>
        {
            one.trim_ascii() == other.trim_ascii()
        }
        (Value::Text(one), Value::Text(other)) if policy_text::is_policy_text(kind, field) => {
            policy_text::same(field, one, other)
        }
        (Value::Text(one), Value::Text(other)) if crate::waf::is_set(kind, field) => {
            crate::waf::same_lines(one, other)
        }
        // The device gives the first for the second when a monitor tests the
        // member (LAB-86).
        (Value::Text(one), Value::Text(other))
            if field == "session"
                && matches!(kind.path().as_str(), "ltm/pool/members" | "ltm/node") =>
        {
            let set = |text: &str| match text {
                "monitor-enabled" => "user-enabled".to_owned(),
                text => text.to_owned(),
            };
            set(one) == set(other)
        }
        (Value::Text(one), Value::Text(other)) if field == "monitor" => {
            one == other || all_of(one).is_some_and(|names| Some(names) == all_of(other))
        }
        (Value::Text(one), Value::Text(other))
            if field == "addresses" && kind.path() == "gtm/server/devices" =>
        {
            one == other || addresses(one).is_some_and(|all| Some(all) == addresses(other))
        }
        // The device writes the service of a destination as its number, and tmsh
        // prints its name again.
        (Value::Text(one), Value::Text(other)) if field == "destination" => {
            let endpoint = |text: &str| text.parse::<Endpoint>().ok();
            let (one, other) = (port_number(one), port_number(other));
            one == other || endpoint(&one).is_some_and(|it| Some(it) == endpoint(&other))
        }
        (Value::Text(one), Value::Text(other))
            if field == "source" && kind.path() == "ltm/virtual" =>
        {
            one == other || prefix(one).is_some_and(|it| Some(it) == prefix(other))
        }
        (Value::List(one), Value::List(other)) if is_set(kind, field) => {
            let names = |all: &[Value]| {
                all.iter()
                    .map(|name| short(&name.to_string()))
                    .collect::<BTreeSet<_>>()
            };
            names(one) == names(other)
        }
        // The device writes the mask of all addresses as a word.
        (Value::Text(one), Value::Text(other))
            if field == "mask" && kind.path() == "ltm/virtual" =>
        {
            let mask = |text: &str| match text {
                "any" => Some(Ipv4Addr::UNSPECIFIED.into()),
                "any6" => Some(Ipv6Addr::UNSPECIFIED.into()),
                text => text.parse::<IpAddr>().ok(),
            };
            one == other || mask(one).is_some_and(|it| Some(it) == mask(other))
        }
        _ if field == "rate-limit" && kind.path() == "ltm/virtual" => {
            let limit = |value: &Value| match value.to_string() {
                zero if zero == "0" => "disabled".to_owned(),
                other => other,
            };
            limit(one) == limit(other)
        }
        // The device gives 09:00 back as 9:00.
        (Value::Text(one), Value::Text(other)) if is_time_of_day(kind, field) => {
            one == other || minutes(one).is_some_and(|it| Some(it) == minutes(other))
        }
        (Value::Text(text), typed) | (typed, Value::Text(text)) => reads_as(text, typed),
        _ => one == other,
    }
}

/// The fields that hold an hour and a minute.
fn is_time_of_day(kind: &Kind, field: &str) -> bool {
    match kind.path().as_str() {
        "security/firewall/schedule" => matches!(field, "daily-hour-start" | "daily-hour-end"),
        "sys/url-db/download-schedule" => matches!(field, "start-time" | "end-time"),
        "apm/oauth/db-instance" => field == "purge-time",
        _ => false,
    }
}

/// The minutes since midnight, up to 24:00.
fn minutes(text: &str) -> Option<u16> {
    let (hour, minute) = text.split_once(':')?;
    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    if !(1..=2).contains(&hour.len()) || minute.len() != 2 || !digits(hour) || !digits(minute) {
        return None;
    }
    let (hour, minute): (u16, u16) = (hour.parse().ok()?, minute.parse().ok()?);
    let all = hour * 60 + minute;
    (minute < 60 && all <= 24 * 60).then_some(all)
}

/// Whether the state of a field shows this value. A list that the device leaves
/// out is an empty list: tmsh shows no VLANs where REST gives none. The word
/// `none` is a reference that the device leaves out.
#[must_use]
pub fn shows(kind: &Kind, field: &str, state: &FieldState, want: &Value) -> bool {
    if let Some(same) = crate::parts::same_list(kind, field, state, want) {
        return same;
    }
    match (state.value(), want) {
        (Some(now), want) => same(kind, field, now, want),
        (None, Value::List(all)) => all.is_empty() && *state == FieldState::Unset,
        (None, Value::Text(text)) if policy_text::is_policy_text(kind, field) => {
            *state == FieldState::Unset && text.trim().is_empty()
        }
        (None, Value::Text(word)) => {
            &**word == "none"
                && *state == FieldState::Unset
                && (takes_none(kind, field) || crate::parents::takes_none(kind, field))
        }
        _ => false,
    }
}

/// Whether the state is what a clear of the field leaves. A device can show the
/// default as an ordinary value, and a field without a default as `none` or as
/// an empty text.
#[must_use]
pub fn is_cleared(field: &Field, state: &FieldState) -> bool {
    let default = field.omitted.as_deref();
    let none = default.is_none_or(|text| text == "none");
    let takes_none = none && field.keywords.iter().any(|word| &**word == "none");
    match (state, state.value()) {
        (FieldState::ExplicitNull, _) => takes_none,
        (FieldState::Opaque(text), _) => default == Some(&**text) || none && text.is_empty(),
        (_, Some(value @ Value::List(items))) => match default {
            Some(default) if matches!(field.form, Form::List(_)) => {
                field.form.read(default) == *value
            }
            _ => items.is_empty(),
        },
        (_, Some(value)) => {
            let text = value.to_string();
            default.is_some_and(|default| default == text || field.form.read(default) == *value)
                || takes_none && text == "none"
                || none && text.is_empty()
        }
        _ => false,
    }
}

/// Whether an option of a virtual server or a pool takes the word `none`, and the
/// device then leaves it out.
#[must_use]
pub fn takes_none(kind: &Kind, field: &str) -> bool {
    match kind.path().as_str() {
        "ltm/pool" => matches!(field, "autoscale-group-id" | "gateway-failsafe-device"),
        "ltm/virtual" => matches!(
            field,
            "default-pool"
                | "fallback-persistence"
                | "flow-eviction-policy"
                | "fw-enforced-policy"
                | "fw-staged-policy"
                | "last-hop-pool"
                | "per-flow-request-access-policy"
                | "rate-class"
                | "service-policy"
                | "transparent-nexthop"
        ),
        _ => false,
    }
}

/// An address and its prefix length. Without one, it is the prefix of one address.
pub(crate) fn prefix(text: &str) -> Option<String> {
    if text.contains('/') {
        return canonical_prefix(text);
    }
    let address = canonical_address(text)?;
    let length = if address.contains(':') { 128 } else { 32 };
    Some(format!("{address}/{length}"))
}

/// A name whose last word is an address, with the short form of that address.
fn short(name: &str) -> String {
    let (folder, leaf) = name.split_at(name.rfind('/').map_or(0, |at| at + 1));
    canonical_address(leaf).map_or_else(|| name.to_owned(), |leaf| format!("{folder}{leaf}"))
}

/// Whether the order of a list has no meaning. The device sorts these names.
/// The order of the rules of a virtual server has a meaning.
fn is_set(kind: &Kind, field: &str) -> bool {
    matches!(
        (kind.path().as_str(), field),
        ("ltm/virtual", "vlans")
            | ("ltm/snatpool", "members")
            | ("ltm/profile/client-ssl", "cert-extension-includes")
    )
}

/// Whether text is the written form of a typed value. A program can give the
/// address or the destination of an object as text, and the text can have the
/// folder of the address in front.
fn reads_as(text: &str, typed: &Value) -> bool {
    let leaf = text.rsplit('/').next().unwrap_or(text);
    match typed {
        Value::Text(other) => text == &**other,
        Value::Integer(number) => text.parse() == Ok(*number),
        Value::Address(address) => leaf.parse().as_ref() == Ok(address),
        Value::Endpoint(endpoint) => port_number(text).parse().as_ref() == Ok(endpoint),
        Value::Flag(_) | Value::List(_) => false,
    }
}

/// The addresses of a device of a DNS server. Their order has no meaning.
fn addresses(text: &str) -> Option<BTreeSet<String>> {
    text.split_whitespace()
        .map(|word| Some(word.parse::<Address>().ok()?.to_string()))
        .collect()
}

/// The monitors of a rule that needs all of them. Their order has no meaning.
fn all_of(text: &str) -> Option<BTreeSet<&str>> {
    let names: Vec<_> = text.split(" and ").map(str::trim).collect();
    names
        .iter()
        .all(|name| name.starts_with('/') && !name.contains(char::is_whitespace))
        .then(|| names.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BIG-IP gives these extensions in one order, whatever order was written.
    #[test]
    fn the_order_of_the_extensions_of_a_certificate_has_no_meaning() {
        let list = |words: &[&str]| Value::List(words.iter().map(|w| (*w).into()).collect());
        let kind = Kind::new("ltm/profile/client-ssl");
        let written = list(&["key-usage", "basic-constraints"]);
        let state = FieldState::explicit(list(&["basic-constraints", "key-usage"]));
        assert!(shows(&kind, "cert-extension-includes", &state, &written));
        let fewer = list(&["key-usage"]);
        assert!(!shows(&kind, "cert-extension-includes", &state, &fewer));
        assert!(!shows(&kind, "hello-extension-includes", &state, &written));
    }

    #[test]
    fn a_time_as_text_is_the_same_as_its_seconds() {
        let handler = Kind::new("sys/icall/handler/periodic");
        let text = Value::from("2027-03-01T10:00:00Z");
        for (at, equal) in [(1_803_895_200, true), (1_803_895_201, false)] {
            let at = Value::Integer(at);
            assert_eq!(same(&handler, "first-occurrence", &text, &at), equal);
            assert_eq!(same(&handler, "first-occurrence", &at, &text), equal);
        }
        // A number as text is still the number.
        assert!(same(
            &handler,
            "interval",
            &"60".into(),
            &Value::Integer(60)
        ));
    }

    #[test]
    fn a_destination_and_a_source_compare_by_value() {
        let server = Kind::new("ltm/virtual");
        let seen = Value::Endpoint("192.0.2.1:443".parse().unwrap());
        for (text, equal) in [
            ("/P/192.0.2.1:https", true),
            ("192.0.2.1:443", true),
            ("192.0.2.1:http", false),
        ] {
            let found = same(&server, "destination", &text.into(), &seen);
            assert_eq!(found, equal, "{text}");
        }
        let monitor = Kind::new("ltm/monitor/http");
        for (port, equal) in [("*:80", true), ("*:81", false)] {
            let found = same(&monitor, "destination", &"*:http".into(), &port.into());
            assert_eq!(found, equal, "{port}");
        }
        for (one, other, equal) in [
            ("192.0.2.1", "192.0.2.1/32", true),
            ("2001:0DB8::/32", "2001:db8::/32", true),
            ("192.0.2.0/24", "192.0.2.0/25", false),
        ] {
            let found = same(&server, "source", &one.into(), &other.into());
            assert_eq!(found, equal, "{one}");
        }
    }

    #[test]
    fn the_form_of_an_address_in_a_snat_pool_has_no_meaning() {
        let list = |name: &str| Value::List(vec![name.into()]);
        let eq = |one: &str, other: &str| {
            let pool = Kind::new("ltm/snatpool");
            same(&pool, "members", &list(one), &list(other))
        };
        assert!(eq("/P/2001:db8::1", "/P/2001:0DB8:0::1"));
        assert!(!eq("/P/2001:db8::1", "/Q/2001:db8::1"));
    }

    #[test]
    fn the_order_of_required_monitors_has_no_meaning() {
        let pool = Kind::new("ltm/pool");
        let now = Value::from("/P/a and /P/b");
        let eq = |text: &str| same(&pool, "monitor", &now, &text.into());
        assert!(eq("/P/b and /P/a"));
        for other in ["/P/a", "min 1 of { /P/a /P/b }", "/P/a and /P/b and /P/c"] {
            assert!(!eq(other), "{other}");
        }
    }

    #[test]
    fn the_order_and_the_form_of_addresses_have_no_meaning() {
        let device = Kind::new("gtm/server/devices");
        let now = Value::from("192.0.2.1 2001:db8::1");
        let eq = |text: &str| same(&device, "addresses", &now, &text.into());
        assert!(eq("2001:DB8:0::1  192.0.2.1"));
        assert!(!eq("192.0.2.1"));
        assert!(!eq("192.0.2.1 name"));
    }

    #[test]
    fn a_destination_of_a_dns_entry_compares_as_an_endpoint() {
        let entry = Kind::new("gtm/server/virtual-servers");
        let eq = |one: &str, other: &str| same(&entry, "destination", &one.into(), &other.into());
        assert!(eq("2001:db8::1.80", "2001:DB8:0::1.80"));
        assert!(eq("192.0.2.1:any", "192.0.2.1:0"));
        assert!(!eq("192.0.2.1:80", "192.0.2.1:81"));
    }

    #[test]
    fn only_the_ends_of_a_rule_can_differ() {
        let rule = Kind::new("ltm/rule");
        let kept: Value = "when RULE_INIT {\r\n  set a 1\r\n}\r".into();
        for sent in [
            "\n\n  when RULE_INIT {\r\n  set a 1\r\n}\r\n",
            "when RULE_INIT {\r\n  set a 1\r\n}  \n\n",
        ] {
            assert!(same(&rule, "code", &sent.into(), &kept), "{sent:?}");
        }
        for sent in [
            "when RULE_INIT {\n  set a 1\n}",
            "when RULE_INIT {\r\n set a 1\r\n}",
            "when RULE_INIT {\r\n  set a 1 \r\n}",
        ] {
            assert!(!same(&rule, "code", &sent.into(), &kept), "{sent:?}");
        }
        let (one, other) = (Value::from("x"), Value::from("x\n"));
        assert!(!same(&rule, "description", &one, &other));
        assert!(!same(
            &Kind::new("sys/icall/script"),
            "definition",
            &one,
            &other
        ));
    }

    #[test]
    fn a_time_of_day_is_the_same_without_its_leading_zero() {
        let schedule = Kind::new("security/firewall/schedule");
        let eq = |field: &str, one: &str, other: &str| {
            same(&schedule, field, &one.into(), &other.into())
        };
        for field in ["daily-hour-start", "daily-hour-end"] {
            assert!(eq(field, "09:00", "9:00"));
            assert!(eq(field, "00:00", "0:00"));
            assert!(eq(field, "24:00", "24:00"));
            for other in [
                "9:01", "19:00", "9:0", "009:00", "9", "+9:00", "9:00:00", "none",
            ] {
                assert!(!eq(field, "09:00", other), "{other}");
            }
            assert!(!eq(field, "00:00", "24:00"));
        }
        assert!(!eq("description", "09:00", "9:00"));
    }
}

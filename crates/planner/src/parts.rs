// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Entries of an object, such as the members of a pool: their place among
//! the others, and the facts that a create of an entry restores.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Problem};
use bigip_object::{
    FieldState, Form, Kind, ObjectRef, Observation, Presence, Schema, UnreadReason, Value,
};

use crate::{Change, Edit, Operation, Plan, blocker, root};

/// The field that gives an entry its place, for a kind whose entries have an
/// order with a meaning.
#[must_use]
pub fn order_field(kind: &Kind) -> Option<&'static str> {
    match kind.path().split('/').collect::<Vec<_>>()[..] {
        ["gtm", "pool", _, "members"] => Some("member-order"),
        ["gtm", "wideip", _, "pools"] => Some("order"),
        ["ltm", "policy", "rules"] => Some("ordinal"),
        _ => None,
    }
}

/// Whether an edit makes its object when it is absent.
pub(crate) fn makes(edit: &Edit) -> bool {
    matches!(
        edit,
        Edit::Add { .. } | Edit::Restore { .. } | Edit::Converge { .. } | Edit::Ensure { .. }
    )
}

/// The objects that the edits can make.
pub(crate) fn made(edits: &[Edit]) -> BTreeSet<&ObjectRef> {
    edits
        .iter()
        .filter(|edit| makes(edit))
        .map(Edit::key)
        .collect()
}

/// The new object that gets the secret of an edit, if the edits make it.
pub(crate) fn made_owner<'e>(
    baselines: &BTreeMap<ObjectRef, Observation>,
    made: &BTreeSet<&'e ObjectRef>,
    edit: &Edit,
) -> Option<&'e ObjectRef> {
    let Edit::Secret { key, path, .. } = edit else {
        return None;
    };
    let target = match path.0.as_slice() {
        [_] => made.get(key),
        [parts, part, _] => made.iter().find(|one| {
            one.parent.as_deref() == Some(key)
                && one.name.as_ref() == Some(part)
                && one.kind.path().rsplit('/').next() == Some(&**parts)
        }),
        _ => None,
    }?;
    let owner = baselines
        .get(*target)
        .or_else(|| baselines.get(root(target)))?;
    let exists = if owner.key == **target {
        owner.presence != Presence::Absent
    } else {
        owner.presence != Presence::Absent && owner.parts.values().any(|part| part.key == **target)
    };
    (!exists).then_some(*target)
}

/// The entries of `owner` of one kind with their places, after the
/// operations. The place is `None` when no source shows it.
fn places(
    owner: Option<&Observation>,
    key: &ObjectRef,
    kind: &Kind,
    field: &str,
    operations: &[Operation],
) -> BTreeMap<ObjectRef, Option<i64>> {
    let place = |value: Option<&Value>| match value {
        Some(Value::Integer(place)) => Some(*place),
        _ => None,
    };
    let mut out: BTreeMap<_, _> = owner
        .filter(|owner| owner.presence == Presence::Present)
        .into_iter()
        .flat_map(|owner| owner.parts.values())
        .filter(|part| part.key.kind == *kind)
        .map(|part| (part.key.clone(), place(part.field(field).value())))
        .collect();
    for op in operations
        .iter()
        .filter(|op| op.target.parent.as_deref() == Some(key) && op.target.kind == *kind)
    {
        match (&op.change, op.field.as_deref()) {
            (Change::Create(fields), _) => {
                out.insert(op.target.clone(), place(fields.get(field)));
            }
            (Change::Delete, _) => {
                out.remove(&op.target);
            }
            (Change::Set(value), Some(name)) if name == field => {
                out.insert(op.target.clone(), place(Some(value)));
            }
            _ => {}
        }
    }
    out
}

/// Gives a new entry the place after the last one, if the program gives none.
pub(crate) fn append(
    baselines: &BTreeMap<ObjectRef, Observation>,
    operations: &[Operation],
    key: &ObjectRef,
    fields: &mut BTreeMap<Box<str>, Value>,
) -> Result<(), Problem> {
    let (Some(field), Some(owner)) = (order_field(&key.kind), key.parent.as_deref()) else {
        return Ok(());
    };
    if fields.contains_key(field) {
        return Ok(());
    }
    let mut next = 0;
    for (other, place) in places(baselines.get(owner), owner, &key.kind, field, operations) {
        let place = place.ok_or_else(|| {
            blocker(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                format!("the read did not show the {field} of {other}, so {key} has no place"),
                key,
            )
        })?;
        next = next.max(place.saturating_add(1));
    }
    fields.insert(field.into(), Value::Integer(next));
    Ok(())
}

/// The operations with the new entries of an ordered list from the first place to
/// the last. Each new entry moves the ones after it, so another order gives other
/// places.
#[must_use]
pub fn by_place<'o>(operations: &[&'o Operation]) -> Vec<&'o Operation> {
    let place = |op: &Operation| match (&op.change, order_field(&op.target.kind)) {
        (Change::Create(fields), Some(field)) => match fields.get(field) {
            Some(Value::Integer(place)) => *place,
            _ => i64::MAX,
        },
        _ => i64::MIN,
    };
    let mut all = operations.to_vec();
    all.sort_by_key(|op| place(op));
    all
}

/// A blocker for each entry that the plan puts in the place of another one, if
/// the device does not say which of the two comes first.
pub(crate) fn check_places(baselines: &BTreeMap<ObjectRef, Observation>, plan: &mut Plan) {
    let mut checked = BTreeSet::new();
    let mut blockers = Vec::new();
    for op in &plan.operations {
        let (Some(field), Some(owner)) =
            (order_field(&op.target.kind), op.target.parent.as_deref())
        else {
            continue;
        };
        if !checked.insert((owner, &op.target.kind)) {
            continue;
        }
        let entries = places(
            baselines.get(owner),
            owner,
            &op.target.kind,
            field,
            &plan.operations,
        );
        let moved = |key: &ObjectRef| {
            plan.operations.iter().any(|op| {
                op.target == *key
                    && (matches!(op.change, Change::Create(_))
                        || op.field.as_deref() == Some(field))
            })
        };
        // A new entry gets a taken place, and the others move up (LAB-96). No lab
        // run shows that for the rules of an LTM policy.
        let new = |key: &ObjectRef| {
            if key.kind.path() == crate::policy_text::RULE {
                return false;
            }
            let mut own = plan.operations.iter().filter(|op| op.target == *key);
            own.any(|op| matches!(op.change, Change::Create(_)))
        };
        let mut taken: BTreeMap<i64, &ObjectRef> = BTreeMap::new();
        for (key, place) in &entries {
            let Some(place) = place else { continue };
            if let Some(other) = taken.insert(*place, key)
                && (moved(key) && moved(other)
                    || (moved(key) || moved(other)) && !(new(key) || new(other)))
            {
                blockers.push(blocker(
                    Class::Conflict,
                    "bigip.preview.exists",
                    format!("{key} and {other} both have {field} {place}"),
                    owner,
                ));
            }
        }
    }
    plan.blockers.extend(blockers);
}

/// A blocker for each LTM policy that enables or disables a WAF policy and that
/// BIG-IP would not publish: each rule needs an `asm` action, and one rule must
/// have no conditions.
pub(crate) fn check_waf_rules(baselines: &BTreeMap<ObjectRef, Observation>, plan: &mut Plan) {
    use crate::policy_text::{ACTIONS, CONDITIONS, RULE, parse};
    let changed: BTreeSet<&ObjectRef> = plan
        .operations
        .iter()
        .filter(|op| op.target.kind.path() == RULE)
        .filter_map(|op| op.target.parent.as_deref())
        .collect();
    let mut blockers = Vec::new();
    for policy in changed {
        let texts = |field| texts(baselines.get(policy), policy, field, &plan.operations);
        let (Some(actions), Some(conditions)) = (texts(ACTIONS), texts(CONDITIONS)) else {
            continue;
        };
        let without: Vec<_> = actions
            .iter()
            .filter(|(_, text)| {
                let terms = parse(ACTIONS, text).unwrap_or_default();
                !terms
                    .iter()
                    .any(|term| term.flags().contains(&"asm".into()))
            })
            .map(|(rule, _)| rule)
            .collect();
        if without.len() == actions.len() {
            continue;
        }
        let mut refuse = |text: String| {
            blockers.push(blocker(
                Class::Invalid,
                "bigip.preview.path",
                format!(
                    "{policy} has a rule for a WAF policy, so BIG-IP publishes it only if {text}"
                ),
                policy,
            ));
        };
        if let Some(rule) = without.first() {
            refuse(format!(
                "each rule has an asm action, and {rule} has none: add `asm disable` or `asm enable`"
            ));
        }
        if !conditions.values().any(|text| text.trim().is_empty()) {
            refuse("one rule has no conditions".into());
        }
    }
    plan.blockers.extend(blockers);
}

/// The profiles of BIG-IP that a virtual server often has and that are not an HTTP
/// profile.
const NOT_HTTP: [&str; 17] = [
    "clientssl",
    "f5-tcp-lan",
    "f5-tcp-mobile",
    "f5-tcp-progressive",
    "f5-tcp-wan",
    "fastL4",
    "http2",
    "httpcompression",
    "oneconnect",
    "serverssl",
    "stream",
    "tcp",
    "tcp-lan-optimized",
    "tcp-mobile-optimized",
    "tcp-wan-optimized",
    "udp",
    "webacceleration",
];

/// A blocker for each virtual server that gets the web security profile without an
/// HTTP profile, which BIG-IP refuses (LAB-123). The name of a profile does not say
/// its type, so a profile that nothing here knows counts as an HTTP profile.
pub(crate) fn check_web_security(baselines: &BTreeMap<ObjectRef, Observation>, plan: &mut Plan) {
    const PROFILES: &str = "ltm/virtual/profiles";
    const HTTP: &str = "ltm/profile/http";
    let is_profile = |key: &ObjectRef| key.kind.path() == PROFILES;
    let changed: BTreeSet<&ObjectRef> = plan
        .operations
        .iter()
        .filter(|op| is_profile(&op.target))
        .filter_map(|op| op.target.parent.as_deref())
        .collect();
    let written = plan.operations.iter().map(|op| &op.target);
    let known: BTreeSet<&ObjectRef> = baselines
        .iter()
        .filter(|(_, seen)| seen.presence == Presence::Present)
        .map(|(key, _)| key)
        .chain(written)
        .filter(|key| key.parent.is_none() && key.kind.path().starts_with("ltm/profile/"))
        .collect();
    let can_be_http = |name: &str| {
        let mut kinds = known
            .iter()
            .filter(|key| key.name.as_deref() == Some(name))
            .map(|key| key.kind.path())
            .peekable();
        if kinds.peek().is_some() {
            return kinds.any(|kind| kind == HTTP);
        }
        let supplied = name.strip_prefix("/Common/");
        !supplied.is_some_and(|name| NOT_HTTP.contains(&name))
    };
    let mut blockers = Vec::new();
    for server in changed {
        let mut names: BTreeSet<&str> = baselines
            .get(server)
            .filter(|seen| seen.presence == Presence::Present)
            .into_iter()
            .flat_map(|seen| seen.parts.values())
            .filter(|part| is_profile(&part.key) && !is_made(part))
            .filter_map(|part| part.key.name.as_deref())
            .collect();
        for op in &plan.operations {
            if !is_profile(&op.target) || op.target.parent.as_deref() != Some(server) {
                continue;
            }
            let name = op.target.name.as_deref().unwrap_or_default();
            match op.change {
                Change::Create(_) => names.insert(name),
                Change::Delete => names.remove(name),
                _ => continue,
            };
        }
        let secured = names.remove("/Common/websecurity");
        // `ASM_<policy>` comes with the WAF policy.
        let of_waf = |name: &str| {
            name.rsplit('/')
                .next()
                .is_some_and(|n| n.starts_with("ASM_"))
        };
        if secured && !names.iter().any(|name| !of_waf(name) && can_be_http(name)) {
            blockers.push(blocker(
                Class::Invalid,
                "bigip.preview.path",
                format!(
                    "{server} gets the profile /Common/websecurity, which needs an HTTP profile: add one, such as /Common/http"
                ),
                server,
            ));
        }
    }
    plan.blockers.extend(blockers);
}

/// One text field of each rule of a policy after the operations, or `None` if the
/// read did not show one of them.
fn texts(
    policy: Option<&Observation>,
    key: &ObjectRef,
    field: &str,
    operations: &[Operation],
) -> Option<BTreeMap<ObjectRef, String>> {
    let text = |value: Option<&Value>| match value {
        Some(Value::Text(text)) => text.to_string(),
        _ => String::new(),
    };
    let mut out = BTreeMap::new();
    let parts = policy
        .filter(|policy| policy.presence == Presence::Present)
        .into_iter()
        .flat_map(|policy| policy.parts.values())
        .filter(|part| part.key.kind.path() == crate::policy_text::RULE);
    for part in parts {
        let state = part.field(field);
        out.insert(
            part.key.clone(),
            (!matches!(state, FieldState::Unread(_) | FieldState::Opaque(_)))
                .then(|| text(state.value())),
        );
    }
    for op in operations.iter().filter(|op| {
        op.target.parent.as_deref() == Some(key)
            && op.target.kind.path() == crate::policy_text::RULE
    }) {
        let own = op.field.as_deref() == Some(field);
        match &op.change {
            Change::Create(fields) => {
                out.insert(op.target.clone(), Some(text(fields.get(field))));
            }
            Change::Delete => {
                out.remove(&op.target);
            }
            Change::Set(value) if own => {
                out.insert(op.target.clone(), Some(text(Some(value))));
            }
            Change::Clear if own => {
                out.insert(op.target.clone(), Some(String::new()));
            }
            _ => {}
        }
    }
    out.into_iter()
        .map(|(rule, text)| Some((rule, text?)))
        .collect()
}

/// The entries of each listed collection that no edit names.
pub(crate) fn preserved(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
) -> Vec<ObjectRef> {
    let edited: BTreeSet<&ObjectRef> = edits.iter().map(Edit::key).collect();
    let tables: BTreeSet<(&ObjectRef, &Kind)> = edits
        .iter()
        .filter(|edit| matches!(edit, Edit::Converge { .. }))
        .filter_map(|edit| Some((edit.key().parent.as_deref()?, &edit.key().kind)))
        .collect();
    tables
        .into_iter()
        .filter_map(|(owner, kind)| Some((baselines.get(owner)?, kind)))
        .flat_map(|(owner, kind)| {
            owner
                .parts
                .values()
                .filter(move |part| part.key.kind == *kind)
        })
        .filter(|part| !edited.contains(&part.key) && !is_made(part))
        .map(|part| part.key.clone())
        .collect()
}

/// The field that has the entries of this kind only as tmsh text, when the read
/// gave none of them as a part. Then a missing part does not prove an absent entry.
pub(crate) fn hidden<'k>(
    baselines: &BTreeMap<ObjectRef, Observation>,
    key: &'k ObjectRef,
) -> Option<&'k str> {
    let owner = baselines.get(key.parent.as_deref()?)?;
    let field = key.kind.as_str().rsplit([' ', '/']).next()?;
    let text = matches!(owner.field(field), FieldState::Opaque(text)
        if text.trim_start().starts_with('{') && text.contains(|c: char| c.is_alphanumeric()));
    let shown = owner.parts.values().any(|part| part.key.kind == key.kind);
    (text && !shown).then_some(field)
}

/// The blocker for an entry that the read does not show, when the read did not
/// give the list of these entries. Then a missing entry is not an absent one.
pub(crate) fn unlisted(owner: &Observation, schema: &Schema, key: &ObjectRef) -> Option<Problem> {
    let mut fields = schema.get(&owner.key.kind)?.fields.iter();
    let field =
        fields.find(|field| matches!(&field.form, Form::Parts(kind) if *kind == key.kind))?;
    let Some(FieldState::Unread(reason)) = owner.fields.get(&*field.name) else {
        return None;
    };
    if owner.presence != Presence::Present || owner.parts.values().any(|part| part.key == *key) {
        return None;
    }
    let why = match reason {
        UnreadReason::Unsupported => "no driver of the read gives it".into(),
        reason => reason.to_string(),
    };
    Some(blocker(
        Class::Stale,
        "bigip.preview.incomplete-baseline",
        format!(
            "the read did not prove if {key} is present or absent, because {} {} was not read: {why}",
            owner.key, field.name
        ),
        key,
    ))
}

/// The blocker for an entry of an object that is absent and that no edit
/// makes.
pub(crate) fn no_owner(key: &ObjectRef) -> Problem {
    let owner = root(key);
    blocker(
        Class::NotFound,
        "bigip.preview.absent",
        format!("{owner} is not present, so {key} has no place"),
        owner,
    )
}

/// Whether a field is the native REST name of a subcollection. Its entries come
/// back with their own creates, and an empty one gives only its marker.
pub(crate) fn is_subcollection(
    collections: &BTreeSet<String>,
    name: &str,
    state: &FieldState,
) -> bool {
    let Some(word) = name.strip_suffix("Reference") else {
        return false;
    };
    let word: String = word
        .chars()
        .flat_map(|c| {
            let dash = c.is_ascii_uppercase().then_some('-');
            dash.into_iter().chain([c.to_ascii_lowercase()])
        })
        .collect();
    collections.contains(&word) || matches!(state, FieldState::Opaque(text) if **text == *"true")
}

/// A blocker for each new DNS server that the device cannot take.
pub(crate) fn check_servers(plan: &mut Plan) {
    let mut blockers = Vec::new();
    for op in &plan.operations {
        let key = &op.target;
        if key.kind.path() != "gtm/server" || !matches!(op.change, Change::Create(_)) {
            continue;
        }
        let mut refuse = |code: &str, text: String| {
            blockers.push(blocker(Class::Invalid, code, text, key));
        };
        if !key
            .name
            .as_deref()
            .unwrap_or_default()
            .starts_with("/Common/")
        {
            refuse(
                "bigip.preview.path",
                format!("{key} is not in /Common, and BIG-IP keeps a DNS server only there"),
            );
        }
        let has_address = plan.operations.iter().any(|part| {
            part.target.parent.as_deref() == Some(key)
                && part.target.kind.path() == "gtm/server/devices"
                && matches!(&part.change, Change::Create(fields) if fields.contains_key("addresses"))
        });
        if !has_address {
            refuse(
                "bigip.preview.path",
                format!("{key} is new, so it needs an entry in devices with its addresses"),
            );
        }
    }
    plan.blockers.extend(blockers);
}

/// Whether a field says what the device reports, and a create cannot set it: an
/// owner marker with no owner (LAB-86), the session of a member that is enabled
/// and has a monitor, another form of the translation of a virtual server, or a
/// property that is read only in tmsh (WB-085). A create gives each again.
#[must_use]
pub fn is_reported(kind: &Kind, name: &str, state: &FieldState) -> bool {
    if is_read_only(kind, name) {
        return true;
    }
    let text = match state {
        FieldState::Opaque(text)
        | FieldState::Known {
            value: Value::Text(text),
            ..
        } => &**text,
        _ => return false,
    };
    match name {
        crate::iapps::OWNER | "appService" => text == "none",
        // tmsh lists this word and refuses it in a create.
        "compatibility" => kind.path() == "ltm/monitor/https" && text == "none",
        "hints" => kind.path() == "ltm/policy" && text == "none",
        "session" => kind.path() == "ltm/pool/members" && text == "monitor-enabled",
        // The field `snat` has the whole translation.
        "snatpool" | "source-address-translation" | "sourceAddressTranslation" => {
            kind.path() == "ltm/virtual"
        }
        _ => false,
    }
}

/// The names in a list, from tmsh, or from REST as JSON or one on each line.
fn names(text: &str) -> Vec<Value> {
    if let Ok(names) = serde_json::from_str::<Vec<String>>(text) {
        return names.iter().map(|name| Value::from(&**name)).collect();
    }
    let words = text.split_whitespace();
    let names = words.filter(|word| !matches!(*word, "{" | "}"));
    names.map(Value::from).collect()
}

/// Whether the field of a profile is a list of names, which a read gives as one
/// text or which the catalogue does not understand.
fn is_list(kind: &Kind, name: &str) -> bool {
    match kind.path().as_str() {
        "ltm/profile/client-ssl" | "ltm/profile/server-ssl" => name == "options",
        "ltm/profile/http" => matches!(
            name,
            "encrypt-cookies"
                | "fallback-status-codes"
                | "response-headers-permitted"
                | "xff-alternative-names"
        ),
        _ => false,
    }
}

/// Whether the field is a list of the certificate extensions that a made
/// certificate includes.
fn is_extension_list(kind: &Kind, name: &str) -> bool {
    matches!(
        (kind.path().as_str(), name),
        ("ltm/profile/client-ssl", "cert-extension-includes")
            | ("ltm/profile/server-ssl", "c3d-cert-extension-includes")
    )
}

/// Whether the state of such a list has the same names as the value. BIG-IP sorts
/// them. `None` for another field, and for a list that the read did not give.
pub(crate) fn same_list(kind: &Kind, name: &str, state: &FieldState, want: &Value) -> Option<bool> {
    let set = |value: &Value| -> BTreeSet<String> {
        let all = match value {
            Value::List(all) => all.clone(),
            other => names(&other.to_string()),
        };
        let all = all.iter().map(ToString::to_string);
        all.filter(|name| name != "none").collect()
    };
    let now = match state {
        FieldState::Known { value, .. } => set(value),
        FieldState::Opaque(text) => set(&Value::Text(text.clone())),
        _ => return None,
    };
    is_list(kind, name).then(|| now == set(want))
}

/// The value in the form that a write takes: BIG-IP refuses the text that it
/// gives for the options of an SSL profile.
pub(crate) fn writable(kind: &Kind, name: &str, value: Value) -> Value {
    match &value {
        Value::Text(text) if is_list(kind, name) && text.starts_with('{') => {
            Value::List(names(text))
        }
        _ => value,
    }
}

/// The value of a list or of a block that the catalogue does not describe, if a
/// create takes it back. The lab has tested each one.
pub(crate) fn block(kind: &Kind, name: &str, text: &str) -> Option<Value> {
    let one_line = || {
        let words: Vec<_> = text.split_whitespace().collect();
        Some(Value::Text(words.join(" ").into()))
    };
    let is_json = || serde_json::from_str::<serde_json::Value>(text).is_ok();
    match (kind.path().as_str(), name) {
        _ if text == "none" => None,
        // An empty list is not the list of the parent.
        (path, _) if text == "[]" && path.starts_with("ltm/profile/") => {
            Some(Value::List(Vec::new()))
        }
        ("ltm/profile/client-ssl" | "ltm/profile/server-ssl", "options") => {
            Some(Value::List(names(text)))
        }
        // Status codes with spaces between them, which tmsh shows in quotes.
        ("ltm/profile/http", "oneconnect-status-reuse" | "oneconnectStatusReuse") => {
            Some(Value::Text(text.trim_matches('"').into()))
        }
        ("ltm/profile/http", "explicitProxy" | "hsts" | "sflow" | "enforcement")
        | ("ltm/virtual", "persist")
            if is_json() =>
        {
            Some(Value::Text(text.into()))
        }
        ("ltm/profile/http", "explicit-proxy" | "hsts" | "sflow" | "enforcement")
        | ("ltm/virtual", "persist")
            if text.starts_with('{') && !text.contains('"') =>
        {
            one_line()
        }
        _ => None,
    }
}

/// Whether the text is a name in `/Common` or in the partition of the object,
/// without its first slash. tmsh shows names so, and does not find them in a
/// create.
pub(crate) fn is_short_name(key: &ObjectRef, text: &str) -> bool {
    let name = root(key).name.as_deref();
    let own = name.and_then(|name| name.strip_prefix('/')?.split_once('/'));
    let Some((partition, rest)) = text.split_once('/') else {
        return false;
    };
    !rest.is_empty()
        && !rest.contains(char::is_whitespace)
        && (partition == "Common" || own.is_some_and(|(own, _)| own == partition))
}

/// Whether the option of a profile has a list or a block. A create could need
/// another form.
pub(crate) fn is_unknown_list(kind: &Kind, text: &str) -> bool {
    kind.path().starts_with("ltm/profile/") && text.starts_with("{ ") && text.ends_with('}')
}

/// Whether the option of a profile is a list with words that no lab run gave to a
/// create. tmsh takes some lists only with a verb.
pub(crate) fn is_untested_list(kind: &Kind, name: &str, value: &Value) -> bool {
    let is_filled = matches!(value, Value::List(words) if !words.is_empty());
    is_filled
        && kind.path().starts_with("ltm/profile/")
        && !is_extension_list(kind, name)
        && (!is_list(kind, name) || name == "xff-alternative-names")
}

/// Whether tmsh refuses the property in a create of this kind as read only, or
/// the reference says that the system sets it.
fn is_read_only(kind: &Kind, name: &str) -> bool {
    // The name of the object has its partition.
    if matches!(name, "partition" | "tm-partition") {
        return true;
    }
    let names: &[&str] = match kind.path().as_str() {
        "ltm/profile/client-ssl" => &["inherit-ca-certkeychain", "inherit-certkeychain"],
        "ltm/policy" => &[
            "status",
            "last-modified",
            "lastModified",
            "references",
            "draft-copy",
            "published-copy",
        ],
        "ltm/rule" => &["app-project", "appProject"],
        "ltm/virtual" => &[
            "creation-time",
            "creationTime",
            "last-modified-time",
            "lastModifiedTime",
            "syn-cookie-status",
            "synCookieStatus",
            "traffic-acceleration-status",
            "vs-index",
            "vsIndex",
        ],
        "net/self" => &["floating", "inherited-traffic-group", "unit"],
        "net/vlan" => &["fwd-mode", "fwdMode", "if-index"],
        _ => &[],
    };
    names.contains(&name)
}

/// Whether an entry is also in a text field of its owner, so that the owner gives
/// it back: the conditions and the actions of a rule of an LTM policy.
#[must_use]
pub fn is_in_text(kind: &Kind) -> bool {
    matches!(
        kind.path().as_str(),
        "ltm/policy/rules/actions" | "ltm/policy/rules/conditions"
    )
}

/// Whether the rules of an LTM policy explain each word of its `controls` or its
/// `requires`. The device adds the words that the rules need, so a create gives
/// them again. `None` for another field.
pub(crate) fn needed_by_rules(
    policy: &Observation,
    name: &str,
    state: &FieldState,
) -> Option<bool> {
    use crate::policy_text::{ACTIONS, CONDITIONS, RULE, Term, parse};
    if policy.key.kind.path() != "ltm/policy" || !matches!(name, "controls" | "requires") {
        return None;
    }
    let text = match state {
        FieldState::Opaque(text)
        | FieldState::Known {
            value: Value::Text(text),
            ..
        } => text.to_string(),
        FieldState::Known {
            value: Value::List(words),
            ..
        } => {
            let words: Vec<_> = words.iter().map(ToString::to_string).collect();
            words.join(" ")
        }
        FieldState::Unset => return Some(true),
        _ => return Some(false),
    };
    let terms = |field: &str| -> Vec<Term> {
        let rules = policy.parts.values().filter(|p| p.key.kind.path() == RULE);
        rules
            .filter_map(|rule| match rule.field(field) {
                FieldState::Known {
                    value: Value::Text(text),
                    ..
                } => parse(field, &text).ok(),
                _ => None,
            })
            .flatten()
            .collect()
    };
    let has = |terms: &[Term], test: &dyn Fn(&str) -> bool| {
        let mut words = terms.iter().flat_map(Term::flags);
        words.any(|word| test(word))
    };
    let (conditions, actions) = (terms(CONDITIONS), terms(ACTIONS));
    let http = |word: &str| word.starts_with("http-");
    let known = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|word| !word.is_empty() && *word != "none")
        .all(|word| match (name, word) {
            ("controls", "asm") => has(&actions, &|word| word == "asm"),
            ("controls", "forwarding") => has(&actions, &|word| word == "forward"),
            // A `tcp` condition gives both words.
            ("requires", "http") => {
                has(&conditions, &|word| http(word) || word == "tcp")
                    || has(&actions, &|word| http(word) || word == "forward")
            }
            ("requires", "tcp") => has(&conditions, &|word| word == "tcp"),
            _ => false,
        });
    Some(known)
}

/// Whether a profile of a virtual server is the `ASM_<policy>` that BIG-IP adds for
/// the WAF policy of an attached LTM policy. It comes back with the LTM policy. Only
/// a read of that LTM policy proves it, because a user can give a profile this name.
pub(crate) fn is_waf_profile(
    baselines: &BTreeMap<ObjectRef, Observation>,
    server: &Observation,
    part: &Observation,
) -> bool {
    use crate::policy_text::{ACTIONS, RULE, parse};
    let Some((folder, waf)) = (part.key.kind.path() == "ltm/virtual/profiles")
        .then_some(part.key.name.as_deref())
        .flatten()
        .and_then(|name| name.rsplit_once("/ASM_"))
    else {
        return false;
    };
    let waf = format!("{folder}/{waf}");
    server
        .parts
        .values()
        .filter(|entry| entry.key.kind.path() == "ltm/virtual/policies")
        .filter_map(|entry| {
            let name = entry.key.name.as_deref()?;
            baselines.get(&ObjectRef::new("ltm/policy", name))
        })
        .flat_map(|policy| policy.parts.values())
        .filter(|rule| rule.key.kind.path() == RULE)
        .filter_map(|rule| match rule.field(ACTIONS).value() {
            Some(Value::Text(text)) => parse(ACTIONS, text).ok(),
            _ => None,
        })
        .flatten()
        .any(|action| {
            action.flags().contains(&"asm".into())
                && action
                    .settings()
                    .get("policy")
                    .is_some_and(|names| names.contains(&waf))
        })
}

/// Whether BIG-IP made the node or the pool member from the answer of DNS for a
/// domain name. It belongs to the device, and no write can change, delete or
/// create it.
#[must_use]
pub fn is_made(object: &Observation) -> bool {
    matches!(
        object.key.kind.path().as_str(),
        "ltm/node" | "ltm/pool/members"
    ) && matches!(
        object.fields.get("ephemeral"),
        Some(FieldState::Opaque(text) | FieldState::Known { value: Value::Text(text), .. })
            if &**text == "true"
    )
}

/// Whether the defense attributes of an XML profile are those that the WAF
/// service gives to a new one (lab reads of 21.1.0.4).
fn is_new_defense(text: &str) -> bool {
    let new = serde_json::json!({
        "allowCDATA": false,
        "allowDTDs": false,
        "allowExternalReferences": false,
        "allowProcessingInstructions": true,
        "maximumAttributeValueLength": 1024,
        "maximumAttributesPerElement": 16,
        "maximumChildrenPerElement": 1024,
        "maximumDocumentDepth": 32,
        "maximumDocumentSize": 1_024_000,
        "maximumElements": 65536,
        "maximumNSDeclarations": 64,
        "maximumNameLength": 256,
        "maximumNamespaceLength": 256,
        "tolerateCloseTagShorthand": false,
        "tolerateLeadingWhiteSpace": false,
        "tolerateNumericNames": false
    });
    serde_json::from_str::<serde_json::Value>(text).is_ok_and(|held| held == new)
}

/// Whether each word in a block is the one that BIG-IP gives to a new object.
/// tmsh gives a block, and REST gives an object. A setting that is not in the
/// list, or has another word, makes the block a real choice.
fn is_new_block(text: &str, new: &[(&str, &str)]) -> bool {
    let plain = |name: &str| name.replace('-', "").to_ascii_lowercase();
    let is_new = |name: &str, word: &str| {
        let name = plain(name);
        new.iter()
            .any(|(setting, default)| plain(setting) == name && *default == word)
    };
    if let Ok(serde_json::Value::Object(settings)) = serde_json::from_str(text) {
        return settings.iter().all(|(name, value)| {
            let word = value.as_str().map_or_else(|| value.to_string(), Into::into);
            is_new(name, &word)
        });
    }
    let Some(inside) = text
        .trim()
        .strip_prefix('{')
        .and_then(|text| text.strip_suffix('}'))
    else {
        return false;
    };
    let words: Vec<_> = inside.split_whitespace().collect();
    words
        .chunks(2)
        .all(|pair| matches!(pair, [name, word] if is_new(name, word)))
}

/// Whether a field that the catalogue does not describe has the value that
/// the device gives to each new object. A create gives it again.
pub(crate) fn implied(kind: &Kind, name: &str, text: &str) -> bool {
    let new: &[_] = match (kind.path().as_str(), name) {
        // BIG-IP with AFM gives this block to each virtual server.
        ("ltm/virtual", "security-nat-policy" | "securityNatPolicy") => &[
            ("policy", "none"),
            ("use-device-policy", "no"),
            ("use-route-domain-policy", "no"),
        ],
        ("net/vlan", "sflow") => &[
            ("poll-interval", "0"),
            ("poll-interval-global", "yes"),
            ("sampling-rate", "0"),
            ("sampling-rate-global", "yes"),
        ],
        _ => &[],
    };
    if !new.is_empty() {
        return is_new_block(text, new);
    }
    if kind.path() == "asm/policy/xml-profile" {
        return name == "defenseAttributes" && is_new_defense(text);
    }
    if kind.path() != "ltm/pool/members" {
        return false;
    }
    let name: String = name
        .chars()
        .filter(|c| *c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    match name.as_str() {
        "connectionlimit" => text == "0",
        "dynamicratio" => text == "1",
        "ephemeral" => text == "false",
        "logging" | "ratelimit" => text == "disabled",
        "metadata" | "profiles" => text == "none",
        "fqdn" => no_domain_name(text),
        "inheritprofile" => text == "enabled",
        // A status that the monitor gives, and not a setting.
        "state" => {
            matches!(text, "up" | "down" | "unchecked" | "checking") || text.starts_with("fqdn-")
        }
        _ => false,
    }
}

/// Whether the `fqdn` of a member says that a domain name does not make the
/// member. tmsh gives a block, and REST gives one value or an object.
fn no_domain_name(text: &str) -> bool {
    let words: Vec<_> = text
        .split(|c: char| c.is_whitespace() || "{}\",:".contains(c))
        .filter(|word| !word.is_empty())
        .collect();
    words == ["disabled"]
        || words.contains(&"autopopulate")
            && words.chunks(2).all(|pair| {
                matches!(
                    pair,
                    ["autopopulate", "disabled"]
                        | ["name", "none"]
                        | ["address-family" | "addressFamily", _]
                )
            })
}

#[cfg(test)]
mod tests {
    use bigip_object::Provenance;

    use super::*;
    use crate::plan;

    #[test]
    fn a_member_with_an_address_has_an_fqdn_that_a_create_gives_again() {
        let member = Kind::new("ltm/pool/members");
        for text in [
            "disabled",
            "{ autopopulate disabled }",
            "{\n address-family ipv4\n autopopulate disabled\n name none\n}",
            r#"{"autopopulate":"disabled"}"#,
        ] {
            assert!(implied(&member, "fqdn", text), "{text}");
        }
        for text in [
            "",
            "{ autopopulate enabled }",
            "{ autopopulate disabled name web.example.net }",
            "{ name none }",
            "{ autopopulate disabled interval 60 }",
        ] {
            assert!(!implied(&member, "fqdn", text), "{text}");
        }
    }

    #[test]
    fn a_block_with_the_words_of_a_new_object_comes_back_with_a_create() {
        let (listener, vlan) = (Kind::new("ltm/virtual"), Kind::new("net/vlan"));
        for (kind, name, text, expected) in [
            (
                &listener,
                "securityNatPolicy",
                r#"{"useDevicePolicy":"no","useRouteDomainPolicy":"no"}"#,
                true,
            ),
            (
                &listener,
                "security-nat-policy",
                "{\n policy none\n use-device-policy no\n use-route-domain-policy no\n}",
                true,
            ),
            (
                &listener,
                "securityNatPolicy",
                r#"{"policy":"/P/nat","useDevicePolicy":"no"}"#,
                false,
            ),
            (
                &listener,
                "securityNatPolicy",
                r#"{"useDevicePolicy":"yes","useRouteDomainPolicy":"no"}"#,
                false,
            ),
            (
                &listener,
                "security-nat-policy",
                "{ use-device-policy no new-setting no }",
                false,
            ),
            (&listener, "security-nat-policy", "no", false),
            (&listener, "other", "{ use-device-policy no }", false),
            (
                &vlan,
                "sflow",
                r#"{"pollInterval":0,"pollIntervalGlobal":"yes","samplingRate":0,"samplingRateGlobal":"yes"}"#,
                true,
            ),
            (&vlan, "sflow", r#"{"pollInterval":10}"#, false),
        ] {
            assert_eq!(implied(kind, name, text), expected, "{kind} {name} {text}");
        }
    }

    fn server(entries: &[(&str, &str)]) -> BTreeMap<ObjectRef, Observation> {
        let provenance = Provenance {
            source: "fixture".into(),
            revision: Some(1),
            complete: true,
        };
        let key = ObjectRef::new("gtm/server", "/P/edge");
        let mut owner = Observation::present("dns", key.clone(), provenance.clone());
        for (name, destination) in entries {
            let mut part = Observation::present("dns", entry(name), provenance.clone());
            let value = FieldState::explicit(*destination);
            part.fields.insert("destination".into(), value);
            owner.parts.insert((*name).into(), part);
        }
        BTreeMap::from([(key, owner)])
    }

    fn entry(name: &str) -> ObjectRef {
        ObjectRef::new("gtm/server", "/P/edge").part("gtm/server/virtual-servers", name)
    }

    fn ensure(name: &str, destination: &str) -> Edit {
        Edit::Ensure {
            key: entry(name),
            fields: BTreeMap::from([("destination".into(), destination.into())]),
        }
    }

    #[test]
    fn an_ensured_entry_is_made_one_time_and_never_changed() {
        let baselines = server(&[("/P/a", "192.0.2.1:80")]);
        let made = plan(&baselines, &[ensure("/P/b", "192.0.2.2:80")]);
        assert_eq!(made.blockers, []);
        assert_eq!(made.operations.len(), 1);
        assert_eq!(made.operations[0].inverse, Change::Delete);

        let same = plan(&baselines, &[ensure("/P/a", "192.0.2.1:80")]);
        assert_eq!((same.blockers.len(), same.operations.len()), (0, 0));

        let other = plan(&baselines, &[ensure("/P/a", "192.0.2.9:80")]);
        assert_eq!(other.operations, []);
        assert_eq!(other.blockers[0].code, "bigip.preview.exists");
        assert!(other.blockers[0].message.contains("destination"));
    }

    #[test]
    fn an_ensured_entry_needs_its_object() {
        let mut baselines = server(&[]);
        for owner in baselines.values_mut() {
            owner.presence = Presence::Absent;
        }
        let plan = plan(&baselines, &[ensure("/P/a", "192.0.2.1:80")]);
        assert_eq!(plan.operations, []);
        assert_eq!(plan.blockers[0].code, "bigip.preview.absent");
    }

    #[test]
    fn entries_that_a_read_gives_only_as_text_are_not_known() {
        let provenance = Provenance {
            source: "tmsh".into(),
            revision: None,
            complete: true,
        };
        let key = ObjectRef::new("ltm/policy", "/P/routing");
        let rule = key.clone().part("ltm/policy/rules", "waf");
        let edit = Edit::RequireLink {
            key: rule,
            field: "policy".into(),
            name: "/P/protection".into(),
        };
        let mut policy = Observation::present("east", key.clone(), provenance);
        let mut code = |text: &str| {
            let text = FieldState::Opaque(text.into());
            policy.fields.insert("rules".into(), text);
            let baselines = BTreeMap::from([(key.clone(), policy.clone())]);
            plan(&baselines, std::slice::from_ref(&edit)).blockers[0]
                .code
                .clone()
        };
        assert_eq!(code("{ waf { ordinal 1 } }"), "bigip.preview.opaque");
        assert_eq!(code("{ }"), "bigip.preview.absent");
    }
}

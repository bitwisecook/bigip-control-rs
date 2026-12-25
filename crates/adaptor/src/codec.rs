//! The codecs: one for each driver (rest, tmsh, tmui, archive) and one for
//! each service on a driver (asm, declared, zonerunner). A codec encodes the units of a
//! change for its driver and decodes what the driver reads.

pub mod archive;
#[cfg(feature = "document-types")]
pub(crate) mod as3;
pub mod asm;
pub(crate) mod blocks;
pub mod declared;
pub(crate) mod dns;
mod exact;
pub(crate) mod extensions;
#[cfg(feature = "document-types")]
mod fast;
pub mod firewall;
pub(crate) mod iapps;
pub(crate) mod iapps_lx;
pub(crate) mod listener;
pub(crate) mod ltm_policy;
pub(crate) mod node;
pub(crate) mod onboarding;
pub mod rest;
pub(crate) mod script;
pub(crate) mod snmp;
pub(crate) mod ssl;
pub mod tmsh;
pub mod tmui;
pub(crate) mod variables;
pub mod zonerunner;

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::{LazyLock, OnceLock};

use bigip_call::{Class, Problem};
use bigip_object::catalogue::Part;
use bigip_object::{Field, Form, Input, Kind, Value};

/// REST returns `monitor none` of a node, or of a member of a pool, as this
/// name, and tmsh as `Common/none` from the folder `/`. There is no monitor
/// with this name.
const NO_MONITOR: &str = "/Common/none";

/// The kinds whose objects are in no partition. A bare name of one, such as
/// `1.1`, is its full name. LAB-55 and LAB-59 show each one except the
/// signatures, the signature sets and the server technologies.
const NO_FOLDER: [&str; 14] = [
    "asm/server-technologies",
    "asm/signature-sets",
    "asm/signatures",
    "auth/partition",
    "auth/user",
    "net/interface",
    "net/trunk",
    "sys/db",
    "sys/disk/logical-disk",
    "sys/management-ip",
    bigip_planner::baseline::PROVISION,
    "sys/service",
    "sys/software/image",
    "sys/software/volume",
];

/// The route of one AS3 tenant.
pub(crate) const AS3_ROUTE: &str = "route:rest-as3-tenant:1";

/// Whether the document of a unit has a token in place of a secret.
pub(crate) fn is_protected(unit: &crate::port::Unit) -> bool {
    #[cfg(feature = "document-types")]
    if as3::is_protected(unit) {
        return true;
    }
    declared::is_protected(unit)
}

/// True for a kind that only a service of the REST interface has.
pub(crate) fn is_service_kind(kind: &bigip_object::Kind) -> bool {
    [
        declared::KIND,
        bigip_planner::as3::KIND,
        bigip_planner::iapps_lx::KIND,
        bigip_planner::baseline::extensions::KIND,
        bigip_planner::baseline::onboarding::KIND,
    ]
    .contains(&kind.path().as_str())
}

/// The problem of a kind that no configuration text has, so a text without
/// it proves nothing. `None` for a kind that a text can have.
pub(crate) fn not_in_text(kind: &bigip_object::Kind) -> Option<bigip_call::Problem> {
    let steps = [
        bigip_planner::baseline::network::KIND,
        bigip_planner::baseline::software::KIND,
        bigip_planner::baseline::software_boot::KIND,
    ];
    let path = kind.path();
    if zonerunner::is_zonerunner(kind) {
        return Some(zonerunner::unreached(kind));
    }
    let source = if is_service_kind(kind) {
        "REST"
    } else if bigip_planner::baseline::step::is_step(kind) || steps.contains(&path.as_str()) {
        "tmsh"
    } else {
        return None;
    };
    Some(bigip_call::Problem::new(
        bigip_call::Class::Unsupported,
        "bigip.connection.carrier",
        format!("only a {source} driver of the device gives {path}"),
    ))
}

/// The partition whose rights decide if the account sees the object. `None`
/// for a name in no partition, and for `/Common`, which each role reads.
pub(crate) fn hidden_by(key: &bigip_object::ObjectRef) -> Option<&str> {
    let (partition, _) = in_folder(key)?.strip_prefix('/')?.split_once('/')?;
    (partition != "Common").then_some(partition)
}

/// Each folder in the partition that holds the object, the nearest first. The
/// folder of an engine's own instance is not evidence of another owner.
pub(crate) fn folders_of(key: &bigip_object::ObjectRef) -> impl Iterator<Item = &str> {
    let engine = [bigip_planner::iapps::SERVICE, declared::KIND];
    in_folder(key)
        .filter(|_| !engine.contains(&&*bigip_planner::root(key).kind.path()))
        .into_iter()
        .flat_map(|name| std::iter::successors(parent_folder(name), |name| parent_folder(name)))
}

/// The folder of a full name, below the partition.
fn parent_folder(name: &str) -> Option<&str> {
    let (folder, _) = name.rsplit_once('/')?;
    folder.strip_prefix('/')?.contains('/').then_some(folder)
}

/// The name of an object of a kind that is in a folder.
fn in_folder(key: &bigip_object::ObjectRef) -> Option<&str> {
    let root = bigip_planner::root(key);
    if bigip_planner::baseline::step::is_step(&root.kind)
        || zonerunner::is_zonerunner(&root.kind)
        || root.kind.path() == bigip_planner::iapps_lx::KIND
        || root.kind.path() == bigip_planner::as3::KIND
        || in_no_folder(std::slice::from_ref(&root.kind))
    {
        return None;
    }
    root.name.as_deref()
}

/// Whether a kind has only records of the running system, such as the entries
/// of a cache. A read of the configuration leaves it out.
pub(crate) fn is_runtime(kind: &Kind) -> bool {
    static RUNTIME: OnceLock<BTreeSet<Kind>> = OnceLock::new();
    let kinds = RUNTIME.get_or_init(|| {
        crate::catalogue()
            .records_of(Part::Model, "runtime")
            .map(|record| Kind::new(&record.id))
            .collect()
    });
    kinds.contains(kind)
}

/// The refusal of a read or a change of such a kind.
pub(crate) fn no_configuration(kind: &Kind) -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.load.runtime",
        format!("{kind} has records of the running system, and no configuration"),
    )
}

pub(crate) fn in_no_folder(kinds: &[Kind]) -> bool {
    !kinds.is_empty() && kinds.iter().all(|kind| NO_FOLDER.contains(&&*kind.path()))
}

/// True for the text of a reference that has a name without its folder. A
/// device gives full paths, so nothing shows which folder completes the name.
pub(crate) fn is_short(field: &Field, text: &str) -> bool {
    let short = |name: &str| {
        !name.starts_with('/')
            && !matches!(name, "" | "none")
            && !field.keywords.iter().any(|word| **word == *name)
    };
    match &field.form {
        Form::Monitors(_) => text
            .split(|c: char| c.is_whitespace() || matches!(c, '{' | '}'))
            .filter(|word| !matches!(*word, "and" | "min" | "of" | "default"))
            .any(|word| short(word) && !word.bytes().all(|byte| byte.is_ascii_digit())),
        Form::Link(kinds) | Form::Links(kinds) => !in_no_folder(kinds) && short(text),
        _ => false,
    }
}

/// The catalogue names of these native names, of the kind of an object.
pub(crate) fn catalogue_names<'n>(
    kind: &Kind,
    names: impl Iterator<Item = &'n str>,
    native: impl Fn(&Field) -> &str,
) -> std::collections::BTreeSet<Box<str>> {
    let known = crate::schema().get(kind);
    names
        .map(|name| {
            let mut fields = known.into_iter().flat_map(|known| &known.fields);
            let field = fields.find(|field| native(field) == name);
            field.map_or(name, |field| &*field.name).into()
        })
        .collect()
}

/// Marks each field that the source of an object did not give.
pub(crate) fn leave_ungiven(input: &mut Input) {
    let known = crate::schema().get(&input.kind);
    for field in known.into_iter().flat_map(|known| &known.fields) {
        let name = &*field.name;
        let given = input.words.contains_key(name)
            || input.lists.contains_key(name)
            || input.collections.contains_key(name);
        if !given {
            input.not_given.insert(name.into());
        }
    }
}

/// Writes a serial number as the archive codec does, and marks the facts of a
/// certificate, of a key or of a database variable that only a file gives. No
/// reply of a device has them.
pub(crate) fn device_file(input: &mut Input) {
    let fields: &[&str] = match input.kind.path().as_str() {
        "sys/file/ssl-cert" | "sys/file/ssl-cert/bundle-certificates" => {
            &["not-before", "public-key"]
        }
        "sys/file/ssl-key" => &["public-key"],
        "sys/db" => &variables::FROM_FILE,
        _ => return,
    };
    // Only a reply with the facts of the certificate has its fingerprint. BIG-IP
    // leaves out a serial number of zero.
    if input.words.contains_key("fingerprint") {
        let given = input.words.remove("serial-number");
        let given = given.unwrap_or_else(|| "none".into());
        if let Some(serial) = serial_number(&given) {
            input.words.insert("serial-number".into(), serial.into());
        } else {
            let reason = format!("{given} is not a serial number");
            input.failed.insert("serial-number".into(), reason.into());
        }
    }
    input
        .not_given
        .extend(fields.iter().map(|field| (*field).into()));
    input.parts.iter_mut().for_each(device_file);
}

/// The bytes of a serial number as upper-case hexadecimal digits. BIG-IP writes
/// a number of up to 64 bits as a decimal number with a sign, and a longer one as
/// pairs with colons. Thus a negative number has its high bit set. The lab
/// compared 906 certificates with openssl (21.1.0.4). BIG-IP writes a certificate
/// with a real negative number, which RFC 5280 does not permit, in the same way.
fn serial_number(given: &str) -> Option<String> {
    let digits = if given == "none" {
        "0".to_owned()
    } else if let Ok(number) = given.parse::<i64>() {
        format!("{number:X}")
    } else if let Ok(number) = given.parse::<u64>() {
        format!("{number:X}")
    } else {
        let pairs = given.replace(':', "").to_uppercase();
        pairs.trim_start_matches('0').to_owned()
    };
    let known = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_hexdigit());
    let zero = if digits.len() % 2 == 1 { "0" } else { "" };
    known.then(|| format!("{zero}{digits}"))
}

/// Whether text can leave out a field that has no known default. A catalogue
/// record has `unstated = "unread"` for it.
pub(crate) fn is_unstated(kind: &Kind, name: &str) -> bool {
    static UNSTATED: LazyLock<BTreeSet<&str>> = LazyLock::new(|| {
        crate::catalogue()
            .records_of(Part::Model, "field")
            .filter(|field| field.get("unstated") == Some("unread"))
            .map(|field| &*field.id)
            .collect()
    });
    UNSTATED.contains(format!("{}#{name}", kind.path()).as_str())
}

/// Marks each field that text left out and that has no known default, in an
/// object and in its parts.
pub(crate) fn leave_unstated(input: &mut Input) {
    let known = crate::schema().get(&input.kind);
    for field in known.into_iter().flat_map(|known| &known.fields) {
        let name = &*field.name;
        let given = input.words.contains_key(name)
            || input.lists.contains_key(name)
            || input.collections.contains_key(name);
        if !given && is_unstated(&input.kind, name) {
            input.not_given.insert(name.into());
        }
    }
    input.parts.iter_mut().for_each(leave_unstated);
    leave_blocks(input);
}

/// Text leaves out a nested block, or a field in one, that has its default. A
/// block that is not there is still a block, and a field without a known default
/// is one that the text does not give.
fn leave_blocks(input: &mut Input) {
    let known = crate::schema().get(&input.kind);
    for field in known.into_iter().flat_map(|known| &known.fields) {
        if let Form::Block(kind) = &field.form
            && !input.lists.contains_key(&*field.name)
            && !input.blocks.contains_key(&*field.name)
        {
            let block = Input::new(kind.clone(), "");
            input.blocks.insert((*field.name).into(), vec![block]);
        }
    }
    let inherits = known.is_some_and(|known| known.get("defaults-from").is_some());
    for block in input.blocks.values_mut().flatten() {
        leave_members(block, inherits);
    }
}

/// A profile without a value shows the value of its parent, which the text does
/// not give, so there no default is certain.
fn leave_members(block: &mut Input, inherits: bool) {
    let known = crate::schema().get(&block.kind);
    for field in known.into_iter().flat_map(|known| &known.fields) {
        let name = &*field.name;
        let given = block.words.contains_key(name)
            || block.lists.contains_key(name)
            || block.blocks.contains_key(name);
        let certain = field.omitted.is_some() && !inherits;
        match &field.form {
            _ if given => {}
            Form::Block(kind) => {
                let inner = Input::new(kind.clone(), "");
                block.blocks.insert(name.into(), vec![inner]);
            }
            _ if !certain => _ = block.not_given.insert(name.into()),
            _ => {}
        }
    }
    let inner = block.blocks.values_mut().flatten();
    inner.for_each(|block| leave_members(block, inherits));
}

/// Takes away the folder that the text reader puts before the bare name of an
/// object that is in no partition, and before each reference to one.
pub(crate) fn bare_names(input: &mut Input, folder: &str) {
    let prefix = format!("{}/", folder.trim_end_matches('/'));
    let bare = |name: &mut Box<str>| {
        if let Some(short) = name.strip_prefix(&prefix) {
            *name = short.into();
        }
    };
    if in_no_folder(std::slice::from_ref(&input.kind)) {
        input.name.iter_mut().for_each(bare);
    }
    let known = crate::schema().get(&input.kind);
    for field in known.into_iter().flat_map(|known| &known.fields) {
        if in_no_folder(field.form.targets()) {
            input.words.get_mut(&*field.name).into_iter().for_each(bare);
            let names = input.lists.get_mut(&*field.name);
            names.into_iter().flatten().for_each(bare);
        }
    }
    // An entry of a list can have the name of another object.
    let key = known.and_then(|known| known.get(known.key.as_deref()?));
    if key.is_some_and(|field| in_no_folder(field.form.targets())) {
        input.name.iter_mut().for_each(bare);
    }
    let blocks = input.blocks.values_mut().flatten();
    for inner in input.parts.iter_mut().chain(blocks) {
        bare_names(inner, folder);
    }
}

/// Whether the device clears a text field that has no default with the word
/// `none`. The lab showed it for a description, for the fallback host of an HTTP
/// profile and for the text that a TCP monitor expects (WB-059).
pub(crate) fn clears_with_none(kind: &Kind, field: &str) -> bool {
    match field {
        "description" => true,
        "fallback-host" => kind.path() == "ltm/profile/http",
        "recv" => kind.path() == "ltm/monitor/tcp",
        _ => bigip_planner::rule_text::takes_none(kind, field),
    }
}

/// The value that a write can give a field. The device reports the session of an
/// enabled member with a monitor as `monitor-enabled`, and refuses that value in
/// a write (LAB-86).
pub(crate) fn writable<'a>(kind: &Kind, field: &str, value: &'a Value) -> Cow<'a, Value> {
    let user = Value::Text("user-enabled".into());
    if *value != user && bigip_planner::rule_text::same(kind, field, value, &user) {
        return Cow::Owned(user);
    }
    Cow::Borrowed(value)
}

/// The kind that the capability record of an operation names: the object that
/// the device stores. The records for the entries of a virtual server came from
/// its profiles, so an LTM policy there needs a record of its own. So does a rule
/// of an LTM policy, and so does each nested block.
pub(crate) fn recorded_kind(op: &bigip_planner::Operation) -> String {
    let entry = &op.target.kind;
    if blocks::is_member(op) {
        return entry.path();
    }
    if matches!(
        entry.path().as_str(),
        listener::POLICIES | bigip_planner::policy_text::RULE
    ) {
        return entry.path();
    }
    op.owner().kind.path()
}

/// The entries of an object that the catalogue has only as text: the native
/// field and the kind of each entry. Each codec reads them as parts.
pub fn text_entries(kind: &Kind) -> impl Iterator<Item = (&'static str, Kind)> + use<> {
    let path = kind.path();
    let fields: &[&str] = match path.split('/').collect::<Vec<_>>()[..] {
        ["ltm", "data-group", "internal"] => &["records"],
        ["ltm", "policy"] => &["rules"],
        ["ltm", "virtual"] => &["policies", "profiles"],
        ["ltm", "profile", "client-ssl"] => &[ssl::ENTRIES],
        ["gtm", "server"] => &["devices", "virtual-servers"],
        ["gtm", "pool", _] => &["members"],
        ["gtm", "wideip", _] => &["pools"],
        _ => &[],
    };
    fields
        .iter()
        .map(move |field| (*field, Kind::new(&format!("{path}/{field}"))))
}

/// The entries that a source gives with types beside the text of their owner:
/// the conditions and the actions of a rule of an LTM policy. They are only for
/// reading, because a change writes the text.
pub fn read_entries(kind: &Kind) -> impl Iterator<Item = (&'static str, Kind)> + use<> {
    let is_rule = kind.path() == "ltm/policy/rules";
    let fields: &[&str] = if is_rule {
        &["actions", "conditions"]
    } else {
        &[]
    };
    fields
        .iter()
        .map(|field| (*field, Kind::new(&format!("ltm/policy/rules/{field}"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_serial_number_has_the_form_of_an_archive() {
        for (given, bytes) in [
            ("1242546945", "4A0FC301"),
            ("39713", "9B21"),
            ("10", "0A"),
            ("0", "00"),
            ("none", "00"),
            ("9223372036854775807", "7FFFFFFFFFFFFFFF"),
            ("-9223372036854775808", "8000000000000000"),
            ("-3254542028318338238", "D2D58B44BF819342"),
            ("11:d2:bb:03:00:00:00:00:01", "11D2BB030000000001"),
            ("01:d2:bb:03:00:00:00:00:01", "01D2BB030000000001"),
        ] {
            assert_eq!(serial_number(given).as_deref(), Some(bytes), "{given}");
        }
        assert_eq!(serial_number("(Negative)05:00"), None);
        assert_eq!(serial_number(""), None);
    }

    #[test]
    fn a_missing_serial_number_is_zero_only_in_a_reply_with_the_certificate() {
        let file = |words: &[(&str, &str)]| {
            let mut input = Input {
                words: words
                    .iter()
                    .map(|(k, v)| ((*k).into(), (*v).into()))
                    .collect(),
                ..Input::new("sys/file/ssl-cert", "/Common/www.crt")
            };
            device_file(&mut input);
            input
        };
        let read = file(&[("fingerprint", "SHA256/00")]);
        assert_eq!(&*read.words["serial-number"], "00");
        assert!(read.not_given.contains("public-key"));
        assert!(!file(&[]).words.contains_key("serial-number"));
        let strange = file(&[("fingerprint", "SHA256/00"), ("serial-number", "?")]);
        assert!(strange.failed.contains_key("serial-number"));
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Follows linked objects, then plans some renames. It does not write to a
//! device.

use std::{env, error::Error, process::ExitCode};

use bigip_control::driver::archive::ArchiveDriver;
use bigip_control::transport::Connection;
use bigip_control::{
    Call, DraftPreview, Read,
    blocking::{Adaptor, Driver, Providers},
    driver::rest::RestDriver,
    order::{Blocked, Plan, Rules, Setting, Settings, Step},
};
use bigip_object::{
    Kind, LinkError, Object, ObjectRef, Reason, Refusal, User, Value, Via, View, graph::Target,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

#[path = "support/https.rs"]
mod https;

/// The archive at the path, or iControl REST as `support/https.rs` says.
fn drivers(path: Option<&str>) -> Outcome<Driver> {
    Ok(match path {
        Some(path) => ArchiveDriver::new(Connection::file(path)).into(),
        None => RestDriver::new(https::connection()?).into(),
    })
}

// Reads the virtual servers, and follows their links to pools, members, nodes, monitors and
// iRules.
fn read(path: Option<&str>) -> Outcome<View> {
    let providers = Providers::in_memory().credentials(https::password());
    let adaptor = Adaptor::open([("site", drivers(path)?)], providers)?;
    let mut read = Read::kind("ltm virtual").whole();
    for path in ["default-pool.members.node", "default-pool.monitor", "rules"] {
        read = read.follow(path);
    }
    Ok(adaptor.device("site")?.load(&Call::new(), read)?)
}

fn find<'v>(view: &'v View, kind: &str, name: &str) -> Outcome<Object<'v>> {
    let reference = ObjectRef::new(kind, name);
    let found = view.get(&reference);
    Ok(found.ok_or_else(|| format!("{reference} was not read"))?)
}

fn text(object: Object<'_>, field: &str) -> String {
    object.value(field).map_or_default(ToString::to_string)
}

/// The target of a link, or its name and the reason that the link has no
/// object.
fn named(link: Result<Object<'_>, LinkError>) -> String {
    match link {
        Ok(object) => object.name().unwrap_or_default().into(),
        Err(LinkError { target, reason, .. }) => {
            let reason = match reason {
                Reason::NotConfigured => "not_configured",
                Reason::NotFound => "not_found",
                Reason::NotLoaded => "not_loaded",
            };
            format!("{} ({reason})", target.as_deref().unwrap_or("none"))
        }
    }
}

// Shows each virtual server and each pool, with its links in the two directions.
fn show(view: &View) -> Outcome {
    for server in view.of_kind(&Kind::new("ltm virtual")) {
        let on = server.value("enabled") == Some(&Value::Flag(true));
        println!(
            "virtual {} {} {}",
            server.name().unwrap_or_default(),
            text(server, "destination"),
            if on { "on" } else { "off" },
        );
        println!("  pool {}", named(server.link("default-pool")));
        for rule in server.targets("rules")? {
            println!("  rule {}", rule.name().unwrap_or_default());
        }
    }
    for pool in view.of_kind(&Kind::new("ltm pool")) {
        let name = pool.name().unwrap_or_default();
        println!("pool {name} {}", text(pool, "load-balancing-mode"));
        if let Some(description) = pool.value("description") {
            println!("  description {description}");
        }
        // The members are parts of the pool. Each has a link to its node.
        for member in pool.parts() {
            let destination =
                bigip_adaptor::projection::pool_member_destination(member.view(), member.id())
                    .ok_or("a member has no address")?;
            println!(
                "  member {} {destination} {} {}",
                member.name().unwrap_or_default(),
                text(member, "ratio"),
                text(member, "priority-group"),
            );
            println!("    node {}", named(member.link("node")));
        }
        for monitor in pool.link_states("monitor") {
            println!("  monitor {}", named(monitor));
        }
        // A link also works backwards: this is each object that uses the pool.
        for user in pool.used_by() {
            let field = match user.via {
                Via::Text => "in text".to_owned(),
                Via::Code => format!("in code, by {}", user.field),
                Via::Field | Via::Mention => user.field.to_owned(),
            };
            println!("  used by {} {field}", user.object);
        }
        if !pool.users_known() {
            println!("  used by things that were not read, perhaps");
        }
    }
    Ok(())
}

// Tries to delete a pool, and shows why the library refuses it. Nothing goes to the device.
fn refusals(view: &View, name: &str) -> Outcome {
    let mut draft = view.draft();
    draft.delete(find(view, "ltm pool", name)?)?;
    for refusal in draft.check().err().unwrap_or_default() {
        let (reason, object, users): (_, _, &[User]) = match &refusal {
            Refusal::InUse { object, users } => ("in_use", object, users),
            Refusal::MayBeInUse { object, users } => ("may_be_in_use", object, users),
            Refusal::NotProved { object, .. } => ("not_proved", object, &[]),
            other => return Err(other.to_string().into()),
        };
        print!("refused {reason} {object}");
        for user in users {
            print!(", {}", user.object);
        }
        println!();
    }
    Ok(())
}

// Makes a draft with many changes, and gives the plan for them.
fn change(view: &View, remove: bool) -> Outcome<Plan> {
    let server = find(view, "ltm virtual", "/Shop/checkout")?;
    let spare = find(view, "ltm virtual", "/Shop/checkout_v6")?;
    let (blue, green) = (
        server.link("default-pool")?,
        find(view, "ltm pool", "/Shop/green")?,
    );
    let mut members = blue.parts();
    let web2 = members.find(|member| member.name() == Some("/Common/web2:8443"));

    // Rename three objects. The library changes each link to them.
    let mut draft = view.draft();
    draft.rename(blue, "/Shop/blue-old")?;
    draft.rename(green, "/Shop/green-live")?;
    draft.rename(find(view, "ltm node", "/Common/web1")?, "/Common/web1-a")?;
    // Move the virtual server to the other pool, and change some properties.
    draft.link(server, "default-pool", [green])?;
    draft.set(server, "description", "Moved to green")?;
    draft.link(spare, "default-pool", [blue])?;
    draft.set(spare, "enabled", true)?;
    draft.set(web2.ok_or("the member is gone")?, "ratio", 5)?;
    draft.clear(blue, "description")?;
    // Add a pool with one member.
    let canary = draft.add("ltm pool", "/Shop/canary")?;
    let node = find(view, "ltm node", "/Shop/v6")?;
    let member = draft.add_part(&canary, "ltm pool members", node, 8443)?;
    draft.set(&member, "ratio", 1)?;
    // A copy ends with a deletion, and a device cannot prove that nothing else
    // uses the pool. Thus BIG-IP must move the pools.
    let can_move =
        |kind: &Kind| kind.as_str() == "ltm node" || (kind.as_str() == "ltm pool" && !remove);
    let rules = Rules {
        can_move: &can_move,
        temporary: None,
    };
    if let Err(Blocked::StillNamed(reviews)) = draft.preview_with(&rules) {
        let users = reviews.iter().map(|review| review.user.to_string());
        println!(
            "blocked still_named {}",
            users.collect::<Vec<_>>().join(" ")
        );
    }
    // A person must first make sure that the iRule does not use the old name of
    // the pool.
    draft.reviewed(find(view, "ltm rule", "/Shop/route")?)?;
    if remove {
        draft.delete(find(view, "ltm pool", "/Shop/images")?)?;
        // The policy has the path /Shop/images in a condition, which is also the name of the pool.
        // A person must first make sure that the policy does not use the pool.
        draft.reviewed(find(view, "ltm policy", "/Shop/paths")?)?;
    }
    Ok(draft.preview_with(&rules)?)
}

// Shows the new value of each property.
fn report_settings(settings: &Settings) {
    for (field, Setting { value, links }) in settings {
        let links = links.iter().map(|link| match link {
            Target::Object(object) => object.to_string(),
            Target::Missing { name, .. } => name.to_string(),
        });
        let links: Vec<_> = links.collect();
        match value {
            _ if !links.is_empty() => println!("  set {field} {}", links.join(", ")),
            Some(value) => println!("  set {field} {value}"),
            None => println!("  clear {field}"),
        }
    }
}

// Shows the steps of the plan in their order.
fn report(plan: &Plan) {
    for item in &plan.review {
        println!("review {}: {} becomes {}", item.user, item.old, item.new);
    }
    for step in &plan.steps {
        match step {
            Step::Create {
                object,
                copy_of,
                settings,
            } => {
                let from = copy_of.as_ref().map(|from| format!(" from {from}"));
                println!("create {object}{}", from.unwrap_or_default());
                report_settings(settings);
            }
            Step::Move { object, to } => println!("move {object} to {to}"),
            Step::Change { object, settings } => {
                println!("change {object}");
                report_settings(settings);
            }
            Step::Delete { object } => println!("delete {object}"),
        }
    }
}

fn run() -> Outcome {
    let mut args = env::args().skip(1);
    let path = args.next();
    if args.next().is_some() {
        return Err("usage: objects [CONFIGURATION], or set BIGIP_HOST".into());
    }
    // Show the configuration, and then two pools that the library does not delete.
    let view = read(path.as_deref())?;
    show(&view)?;
    refusals(&view, "/Shop/blue")?;
    refusals(&view, "/Shop/images")?;
    // An object belongs to its view. A draft refuses an object of another view.
    let other = read(path.as_deref())?;
    if view
        .draft()
        .delete(find(&other, "ltm pool", "/Shop/blue")?)
        .is_err()
    {
        println!("refused an object from another view");
    }
    // A device never proves that a pool is unused, so delete one only if the
    // input is configuration text.
    report(&change(&view, path.is_some())?);
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

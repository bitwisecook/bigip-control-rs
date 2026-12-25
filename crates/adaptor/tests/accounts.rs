// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The field for the account that did something is a link to the account, and
//! the account can be deleted.

use bigip_adaptor::{
    Read, ReadPlan, assemble, codec::rest::native, codec::tmsh::read_text, schema,
};
use bigip_object::{Form, Kind, ObjectRef, Via};
use bigip_planner::Edit;
use serde_json::json;

#[test]
fn the_account_that_did_something_is_a_link_that_holds_nothing() {
    let user = Kind::new("auth/user");
    let mut checked = 0;
    for known in schema().kinds() {
        for field in known.fields.iter().filter(|field| field.mention) {
            // An event of the WAF only mentions its virtual server.
            if field.form == Form::Link(vec![Kind::new("ltm/virtual")]) {
                assert!(known.kind.path().starts_with("asm/events/"));
                continue;
            }
            checked += 1;
            let kind = &known.kind;
            let what = format!("{kind} {}", field.name);
            assert_eq!(field.form, Form::Link(vec![user.clone()]), "{what}");
            let plan = ReadPlan {
                kinds: [kind.clone(), user.clone()].into(),
                ..ReadPlan::default()
            };
            let key = ObjectRef::new(kind.clone(), "/P/one");
            for account in ["ana", "gone"] {
                let text = format!(
                    "auth user ana {{\n    shell bash\n}}\n{kind} /P/one {{\n    {} {account}\n}}\n",
                    field.tmsh
                );
                let over_tmsh = read_text(&text, "/", &plan, "tmsh");
                let mut over_rest = read_text("", "/", &ReadPlan::default(), "rest");
                let file = json!({"fullPath": "/P/one", &*field.rest: account});
                let ana = json!({"fullPath": "ana", "name": "ana", "shell": "bash"});
                for (kind, reply) in [(kind, file), (&user, ana)] {
                    over_rest.inputs.push(native(kind, &reply).unwrap());
                }
                for batch in [over_tmsh, over_rest] {
                    let read = Read::kind(&kind.path()).follow(&field.name);
                    let view = assemble("east", batch, &read).unwrap();
                    let object = view.get(&key).unwrap();
                    let link = &object.links_at(&field.name)[0];
                    assert_eq!(link.via, Via::Mention, "{what}");
                    match &link.target {
                        Ok(target) => {
                            assert_eq!(target.name(), Some(account), "{what}");
                            let delete = Edit::Delete {
                                key: target.reference().clone(),
                            };
                            let plan = bigip_planner::plan(view.observations(), &[delete]);
                            assert!(plan.blockers.is_empty(), "{what}: {:?}", plan.blockers);
                        }
                        Err(error) => {
                            assert_eq!(account, "gone", "{what}: {error}");
                            assert_eq!(error.target.as_deref(), Some("gone"), "{what}");
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 50, "{checked}");
}

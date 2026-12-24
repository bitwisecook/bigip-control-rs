// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The firewall of AFM: the rules of each policy, and the compiler that puts
//! them into effect. The replies are those of 21.1.0.4 (LAB-84).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use bigip_transport::TmshReply;
use serde_json::{Value, json};

const BASE: &str = "/mgmt/tm/security/firewall";

/// A rule: its action, its description and the address lists of its source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rule {
    /// The action.
    pub action: String,
    /// The address lists.
    pub lists: Vec<String>,
    /// The description, as the device shows it: with a backslash before each
    /// quotation mark, question mark and backslash.
    pub description: Option<String>,
}

/// A text as 21.1.0.4 keeps it: a backslash comes before each question mark and
/// each backslash that has none, and a quotation mark without one is lost.
fn shown(sent: &str) -> String {
    let mut text = String::new();
    let mut letters = sent.chars().peekable();
    while let Some(letter) = letters.next() {
        match (letter, letters.peek()) {
            ('\\', Some(&next @ ('"' | '?' | '\\'))) => {
                text.extend(['\\', next]);
                letters.next();
            }
            ('\\' | '?', _) => text.extend(['\\', letter]),
            ('"', _) => {}
            _ => text.push(letter),
        }
    }
    text
}

/// What the device says about its firewall module.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Module {
    #[default]
    Provisioned,
    /// The module has no resources.
    Missing,
    /// The tmsh of the account does not show the compiler.
    Hidden,
}

/// The policies, by full path, and the compiler.
#[derive(Clone, Debug, Default)]
pub struct Firewall {
    /// The stored rules of each policy.
    pub stored: BTreeMap<String, BTreeMap<String, Rule>>,
    /// The rules in effect.
    pub enforced: BTreeMap<String, BTreeMap<String, Rule>>,
    /// The mode of the compile, then of the deploy: true waits for a `run`.
    pub on_demand: [bool; 2],
    /// The state, once a change was stored.
    pub state: Option<&'static str>,
    /// Whether the device answers for its compiler.
    pub module: Module,
    /// The next compile fails.
    pub fails: bool,
    /// Another writer starts the phase just before the next `run`.
    pub taken: bool,
    /// The number of runs that the device accepted.
    pub runs: u32,
}

/// The fake device has no schedule.
fn no_schedule(name: &str) -> String {
    format!("01020036:3: The requested schedule ({name}) was not found.")
}

impl Firewall {
    fn store(
        &mut self,
        policy: &str,
        rule: &str,
        lists: Option<Vec<String>>,
        description: Option<String>,
    ) -> bool {
        let found = self.stored.get_mut(policy).and_then(|p| p.get_mut(rule));
        let change = |rule: &mut Rule| {
            if let Some(lists) = lists {
                rule.lists = lists;
            }
            if let Some(text) = description {
                rule.description =
                    Some(shown(&text)).filter(|text| !text.is_empty() && text != "none");
            }
        };
        let known = found.map(change).is_some();
        if known {
            self.state = Some("pending-compilation");
        }
        known
    }

    /// The state now. Each look moves the compiler one step.
    fn look(&mut self) -> &'static str {
        let now = self.state.unwrap_or("quiescent");
        self.state = Some(match now {
            "pending-compilation" if !self.on_demand[0] => "being-compiled",
            "being-compiled" if self.fails => "failed-compilation",
            "being-compiled" => "pending-deployment",
            "pending-deployment" if !self.on_demand[1] => "being-deployed",
            "being-deployed" => {
                self.enforced = self.stored.clone();
                "quiescent"
            }
            other => other,
        });
        now
    }

    fn run(&mut self, component: &str) -> Result<(), &'static str> {
        let (waits, next) = match component {
            "on-demand-compilation" => ("pending-compilation", "being-compiled"),
            _ => ("pending-deployment", "being-deployed"),
        };
        let refusal = if component == "on-demand-compilation" {
            "0107199a:3: On-demand compilation can only be run when pccd status is pending-compilation, failed-compilation, or failed-deployment."
        } else {
            "01071996:3: On-demand rule deploy can only be run when pccd status is pending-deployment or failed-deployment."
        };
        if self.state != Some(waits) {
            return Err(refusal);
        }
        self.state = Some(next);
        if std::mem::take(&mut self.taken) {
            return Err(refusal);
        }
        self.runs += 1;
        Ok(())
    }

    fn mode(&self, component: &str) -> &'static str {
        if self.on_demand[usize::from(component != "on-demand-compilation")] {
            "enabled"
        } else {
            "disabled"
        }
    }

    /// The answer to a REST request for the firewall.
    pub(crate) fn rest(&mut self, method: &str, path: &str) -> Option<Result<Value, String>> {
        let route = path.split('?').next()?.strip_prefix(BASE)?;
        if self.module == Module::Missing {
            return Some(Err(format!(
                "One of the following features must be licensed/provisioned for the URI security/firewall{} : afm",
                route.trim_end_matches("/stats")
            )));
        }
        let answer = match (method, route.trim_start_matches('/')) {
            ("GET", "current-state/stats") => json!({"entries": {
                format!("https://localhost{BASE}/current-state/0/stats"): {"nestedStats": {"entries": {
                    "activeBlob": {"description": "pktclass1"},
                    "compilationEndTimeFmt": {"description": "N/A"},
                    "onDemandCompilation": {"description": self.mode("on-demand-compilation")},
                    "onDemandRuleDeploy": {"description": self.mode("on-demand-rule-deploy")},
                    "pccdStatus": {"description": self.look()},
                    "uruleCount": {"value": 0},
                }}}
            }}),
            ("GET", name @ ("on-demand-compilation" | "on-demand-rule-deploy")) => {
                json!({"mode": self.mode(name)})
            }
            ("POST", name @ ("on-demand-compilation" | "on-demand-rule-deploy")) => {
                if let Err(refusal) = self.run(name) {
                    return Some(Err(refusal.into()));
                }
                json!({"command": "run"})
            }
            ("GET", name) if name.starts_with("schedule/") => {
                return Some(Err(no_schedule(
                    &name["schedule/".len()..].replace('~', "/"),
                )));
            }
            ("GET", name) => {
                let name = name.strip_prefix("policy/")?.replace('~', "/");
                let rules = self.stored.get(&name)?;
                let items: Vec<Value> = rules
                    .iter()
                    .map(|(rule, facts)| {
                        let mut item = json!({
                            "name": rule, "fullPath": rule, "generation": 1, "action": facts.action,
                            "source": {"addressLists": facts.lists, "vlans": ["/Common/external"]},
                        });
                        if let Some(text) = &facts.description {
                            item["description"] = json!(text);
                        }
                        item
                    })
                    .collect();
                json!({"fullPath": name, "generation": 1, "rulesReference": {"items": items}})
            }
            _ => return None,
        };
        Some(Ok(answer))
    }

    /// A change of a rule in a REST transaction.
    pub(crate) fn apply(&mut self, method: &str, path: &str, body: &Value) -> Option<bool> {
        let route = path.strip_prefix(BASE)?.strip_prefix("/policy/")?;
        let (policy, rule) = route.split_once("/rules/")?;
        let lists = body["source"]["addressLists"].as_array();
        let lists = lists.map(|lists| {
            let lists = lists.iter().filter_map(Value::as_str);
            lists.map(Into::into).collect()
        });
        let text = body["description"].as_str().map(Into::into);
        let policy = policy.replace('~', "/");
        Some(method == "PATCH" && self.store(&policy, rule, lists, text))
    }

    /// A change of a rule in a tmsh transaction: the line, and its words after
    /// the name of the policy.
    pub(crate) fn line(&mut self, line: &str, policy: &str, rest: &[&str]) -> bool {
        let ["rules", "modify", "{", rule, "{", rest @ ..] = rest else {
            return false;
        };
        let text = line.split_once(" description ").map(|(_, text)| {
            let text = text.trim_end_matches([' ', '}']);
            let inner = text.strip_prefix('"').and_then(|t| t.strip_suffix('"'));
            inner.unwrap_or(text).to_owned()
        });
        let lists = rest.contains(&"address-lists").then(|| {
            let lists = rest.iter().filter(|word| word.starts_with('/'));
            lists.map(|&word| word.to_owned()).collect()
        });
        self.store(policy, rule, lists, text)
    }

    /// The answer to a tmsh command for the firewall.
    pub(crate) fn tmsh(&mut self, command: &str) -> Option<TmshReply> {
        if command == "list sys provision afm" {
            let level = if self.module == Module::Missing {
                ""
            } else {
                "\n    level nominal\n"
            };
            return Some(TmshReply {
                stdout: format!("sys provision afm {{{level} }}\n"),
                stderr: String::new(),
                exit: Some(0),
            });
        }
        let (verb, rest) = command
            .trim_start_matches("cd / ; ")
            .split_once(" security firewall ")?;
        let words: Vec<&str> = rest.split(' ').collect();
        let reply = |stdout: String| TmshReply {
            stdout,
            stderr: String::new(),
            exit: Some(0),
        };
        let refuse = |text: &str| TmshReply {
            stdout: String::new(),
            stderr: text.to_owned(),
            exit: Some(1),
        };
        Some(match (verb, words.as_slice()) {
            (_, [first, ..])
                if self.module == Module::Missing
                    || (self.module == Module::Hidden && *first == "current-state") =>
            {
                refuse(&format!("Syntax Error: \"{first}\" unexpected argument"))
            }
            ("show", ["current-state", ..]) => reply(format!(
                "security firewall security {{\n    active-blob pktclass1\n    on-demand-compilation {}\n    on-demand-rule-deploy {}\n    pccd-status {}\n    urule-count 0\n}}\n",
                self.mode("on-demand-compilation"),
                self.mode("on-demand-rule-deploy"),
                self.look()
            )),
            ("run", [name]) => match self.run(name) {
                Ok(()) => reply(String::new()),
                Err(refusal) => refuse(refusal),
            },
            ("list", ["schedule", name, ..]) => refuse(&no_schedule(name)),
            ("list", ["policy", name, ..]) => {
                let Some(rules) = self.stored.get(*name) else {
                    return Some(refuse("01020036:3: The requested policy was not found."));
                };
                let mut text = format!(
                    "security firewall policy {} {{\n    rules {{\n",
                    name.trim_start_matches('/')
                );
                for (rule, facts) in rules {
                    let lists: Vec<_> = facts
                        .lists
                        .iter()
                        .map(|l| l.trim_start_matches('/'))
                        .collect();
                    let _ = write!(
                        text,
                        "        {rule} {{\n            action {}\n{}            source {{\n                address-lists {{\n                    {}\n                }}\n                vlans {{\n                    Common/external\n                }}\n            }}\n        }}\n",
                        facts.action,
                        facts.description.as_ref().map_or_else(String::new, |text| {
                            format!("            description \"{text}\"\n")
                        }),
                        lists.join("\n                    ")
                    );
                }
                reply(text + "    }\n}\n")
            }
            _ => return None,
        })
    }
}

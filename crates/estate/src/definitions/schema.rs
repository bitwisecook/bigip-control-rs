// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use super::{DefinitionError, DocumentRole, Record, pointer};

pub(super) fn validate(document: &Record) -> Result<(), DefinitionError> {
    let root = Node {
        document,
        value: &document.value,
        path: String::new(),
    };
    match document.role {
        DocumentRole::Definition => definition(&root),
        DocumentRole::Assignment => assignment(&root),
        DocumentRole::Snapshot => snapshot(&root),
        DocumentRole::ClaimSet => claims(&root),
        DocumentRole::Mandate => mandate(&root),
    }
}

fn definition(root: &Node<'_>) -> Result<(), DefinitionError> {
    root.fields(
        "api kind id revision owner parameters requires imports values spec exports constraints",
    )?;
    if root.required("api")?.text()? != "estate.design/draft-3" {
        return Err(root.required("api")?.fail("unsupported definition API"));
    }
    let kind = root.required("kind")?;
    for field in ["id", "revision", "owner"] {
        root.required(field)?.text()?;
    }
    root.each_entry("parameters", |node| {
        node.fields("type required default allowed overrideBy")?;
        node.required("type")?.text()?;
        node.required("required")?.boolean()?;
        Ok(())
    })?;
    root.each_entry("requires", |node| {
        node.fields("contract purpose disposition constraints when scopeFrom")?;
        node.required("contract")?.text()?;
        node.required("purpose")?.text()?;
        node.required("disposition")?
            .one_of(&["read", "pinned", "ensure"])
    })?;
    root.each_entry("imports", |node| {
        node.fields("pin export as representation selection")?;
        pin(&node.required("pin")?)?;
        node.required("export")?.text()?;
        node.required("as")?.one_of(&["value", "borrow", "derive"])
    })?;
    root.each_entry("exports", |node| {
        node.fields("type from scope consumers evidence")?;
        node.required("type")?.text()?;
        node.required("from")?.text()?;
        node.required("scope")?.text()?;
        Ok(())
    })?;
    root.optional("values")
        .map(|node| node.map().map(|_| ()))
        .transpose()?;
    root.optional("constraints")
        .map(|node| node.array().map(|_| ()))
        .transpose()?;
    let spec = root.required("spec")?;
    match kind.text()? {
        "workload" => workload(&spec),
        "estate" => estate(&spec),
        "shared" => shared(&spec),
        "onboarding" => onboarding(&spec),
        _ => Err(kind.fail("unknown definition kind")),
    }
}

fn estate(spec: &Node<'_>) -> Result<(), DefinitionError> {
    spec.fields(
        "scope inventory network authorities placement dependencies providers policy assignments \
         bindings defaults publication roles paths continuity egressPolicy exposure release",
    )?;
    for (field, allowed) in [
        ("scope", "tenant domain environment"),
        ("dependencies", "join lookups policy resolve"),
        ("inventory", "select siteFacts sites source"),
        ("policy", "import selectSections traffic"),
        (
            "publication",
            "activation delegation eligibleSites mode privateView",
        ),
        (
            "egressPolicy",
            "autoLastHop baseline gatewayPool owner routes translations workloadAccess",
        ),
        (
            "placement",
            "delivery distinctBy eligibility handoff propose requireDisjointEgressPairs requireDistinctMembersWithinPair scopeDistinctBy selection",
        ),
        ("continuity", "drain private public rollback"),
    ] {
        spec.check_fields(field, allowed)?;
    }
    spec.each_entry("bindings", |node| node.text().map(|_| ()))?;
    spec.each_entry("roles", |node| {
        node.fields(
            "attachments authority capabilities handoff management maximumWithOverlap membersFrom \
             nextHop perSite perSiteVip publish static targets tier verify virtual when",
        )?;
        node.check_fields("authority", "delivery serving members writerRule")
    })
}

fn shared(spec: &Node<'_>) -> Result<(), DefinitionError> {
    spec.fields(
        "form content components representation representations settings capabilities release",
    )?;
    spec.required("form")?
        .one_of(&["value", "template", "installed"])?;
    spec.check_fields("release", "strategy require delivery")
}

fn onboarding(spec: &Node<'_>) -> Result<(), DefinitionError> {
    spec.fields(
        "selection access operatingMode platform management network grouping tenancy persistence readiness",
    )?;
    for (field, allowed) in [
        ("access", "bootstrapRoute credentials identity"),
        ("grouping", "delivery membership trust"),
        ("management", "accessPolicy dns name ntp"),
        (
            "network",
            "attachments bindBy interfaceAddress routes translations",
        ),
        ("operatingMode", "param"),
        ("persistence", "policy"),
        ("platform", "family licence provisioning software"),
        ("tenancy", "folders principalPolicy"),
    ] {
        spec.check_fields(field, allowed)?;
    }
    Ok(())
}

fn workload(spec: &Node<'_>) -> Result<(), DefinitionError> {
    spec.fields(
        "identity addresses certificates services listeners backends consumers components release",
    )?;
    spec.each_entry("listeners", |node| {
        node.fields(
            "address hostname publish visibility transport port protocol clientTls httpProfile waf \
             forward exposureClass clientAddress routes redirect rules accessLog sources sourceClasses \
             allowedSources allowFrom match tls service policy policies profiles logging audience",
        )?;
        node.required("port")?.port()?;
        node.check_fields("publish", "source view type ttlSeconds selection balance persistence")?;
        node.check_fields("clientTls", "parent settings certKeys ciphers default selection")?;
        node.check_fields("redirect", "target status host preserve")?;
        node.each_item("routes", |item| item.fields("pathPrefix otherwise forward host path reject redirect"))
    })?;
    spec.each_entry("backends", |node| {
        node.fields(
            "source selector protocol port tls health balance persistence cardinalityScope remotePath \
             endpoints transport scope portPolicy minimum membership drain readiness dataOwnership",
        )?;
        if let Some(port) = node.optional("port") {
            port.port()?;
        }
        node.each_item("endpoints", |item| {
            item.fields("space address port")?;
            item.required("port")?.port()
        })?;
        node.check_fields("tls", "serverName trust verify settings ciphers identity default selection")?;
        node.check_fields("health", "derive arguments path status minimum type intervalSeconds timeoutSeconds readiness probe via maximum credential require")?;
        Ok(())
    })?;
    spec.each_entry("addresses", |node| {
        node.fields("source family scope visibility share disposition")
    })?;
    spec.each_entry("certificates", |node| {
        node.fields("source ref version names usage trust custody challenge renewal")
    })?;
    spec.each_entry("services", |node| {
        node.fields("listeners backends settings dependsOn exports")
    })?;
    spec.each_item("consumers", |node| {
        node.fields("caller via onFailure listener credential require")
    })
}

fn assignment(root: &Node<'_>) -> Result<(), DefinitionError> {
    root.fields(
        "id revision deployment incarnation definition estate subjectScope arguments overrides \
         purposeMap policyRefs priorBindingRef",
    )?;
    for field in ["id", "revision", "incarnation"] {
        root.required(field)?.text()?;
    }
    let deployment = root.required("deployment")?;
    deployment.fields("tenant domain environment ownerIdentity")?;
    for field in ["tenant", "domain", "environment", "ownerIdentity"] {
        deployment.required(field)?.text()?;
    }
    let definition = root.required("definition")?;
    pin(&definition)?;
    definition
        .required("kind")?
        .one_of(&["workload", "shared", "onboarding"])?;
    let estate = root.required("estate")?;
    pin(&estate)?;
    estate.required("kind")?.one_of(&["estate"])?;
    let subject = root.required("subjectScope")?;
    subject.fields("sites roles classes units")?;
    for field in ["sites", "roles", "classes"] {
        subject.string_set(field)?;
    }
    root.required("arguments")?.map()?;
    root.each_entry("purposeMap", |route| route.text().map(|_| ()))?;
    root.required("overrides")?.array()?;
    root.required("policyRefs")?.array()?;
    root.string_set("policyRefs")
}

fn pin(node: &Node<'_>) -> Result<(), DefinitionError> {
    node.fields("kind id revision domain partition")?;
    node.required("kind")?
        .one_of(&["workload", "estate", "shared", "onboarding"])?;
    node.required("id")?.text()?;
    node.required("revision")?.text()?;
    for field in ["domain", "partition"] {
        if let Some(value) = node.optional(field) {
            value.text()?;
        }
    }
    Ok(())
}

fn snapshot(root: &Node<'_>) -> Result<(), DefinitionError> {
    root.fields("snapshot base scope population family devices authorities sites profiles occupancy sourceFacts attachmentRule capacity verifiedPools")?;
    root.required("snapshot")?.text()?;
    root.required("scope")?
        .fields("tenant domain environment sites")?;
    Ok(())
}

fn claims(root: &Node<'_>) -> Result<(), DefinitionError> {
    root.fields("claimSet assignment assignmentRevision scope inventory selectionEpoch policy exampleOnly placements population bindings")?;
    root.required("claimSet")?.text()?;
    if root.optional("placements").is_some() {
        for field in ["assignment", "assignmentRevision", "inventory"] {
            root.required(field)?.text()?;
        }
        if root.required("selectionEpoch")?.value.as_u64().is_none() {
            return Err(root
                .required("selectionEpoch")?
                .fail("expected an unsigned epoch"));
        }
    } else {
        root.required("population")?.text()?;
        root.required("bindings")?.map()?;
    }
    Ok(())
}

fn mandate(root: &Node<'_>) -> Result<(), DefinitionError> {
    root.fields(
        "id revision subjects landingAreas role permitted exclude folder require tenant principal \
         publicNames publicClass allowedPorts certificateLookup minimumServingPerSite privateNames \
         privateClass privateViews certificate selectorMap selectorScope proofAccess logForwarder",
    )?;
    root.required("id")?.text()?;
    root.required("revision")?.text()?;
    root.required("subjects")?.array()?;
    root.each_item("subjects", |item| item.text().map(|_| ()))?;
    root.each_item("allowedPorts", Node::port)
}

struct Node<'a> {
    document: &'a Record,
    value: &'a Value,
    path: String,
}

impl<'a> Node<'a> {
    fn child(&self, key: &str, value: &'a Value) -> Self {
        Self {
            document: self.document,
            value,
            path: pointer(&self.path, key),
        }
    }

    fn fail(&self, reason: &'static str) -> DefinitionError {
        self.document.input_error(&self.path, reason)
    }

    fn optional(&self, name: &str) -> Option<Self> {
        self.value.get(name).map(|value| self.child(name, value))
    }

    fn required(&self, name: &str) -> Result<Self, DefinitionError> {
        self.optional(name).ok_or_else(|| {
            self.document
                .input_error(&pointer(&self.path, name), "required field is missing")
        })
    }

    fn text(&self) -> Result<&'a str, DefinitionError> {
        self.value
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| self.fail("expected a nonempty string"))
    }

    fn boolean(&self) -> Result<bool, DefinitionError> {
        self.value
            .as_bool()
            .ok_or_else(|| self.fail("expected a boolean"))
    }

    fn one_of(&self, options: &[&str]) -> Result<(), DefinitionError> {
        if options.contains(&self.text()?) {
            return Ok(());
        }
        Err(self.fail("unrecognised field value"))
    }

    fn port(&self) -> Result<(), DefinitionError> {
        if self
            .value
            .as_u64()
            .is_some_and(|port| (1..=u64::from(u16::MAX)).contains(&port))
        {
            return Ok(());
        }
        Err(self.fail("expected an integer port from 1 to 65535"))
    }

    fn array(&self) -> Result<&'a [Value], DefinitionError> {
        self.value
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(|| self.fail("expected a sequence"))
    }

    fn map(&self) -> Result<&'a Map<String, Value>, DefinitionError> {
        self.value
            .as_object()
            .ok_or_else(|| self.fail("expected a mapping"))
    }

    fn fields(&self, allowed: &str) -> Result<(), DefinitionError> {
        for key in self.map()?.keys() {
            if !allowed.split_ascii_whitespace().any(|field| field == key) {
                return Err(DefinitionError::UnknownField {
                    at: self.document.failure_at(&pointer(&self.path, key)),
                });
            }
        }
        Ok(())
    }

    fn check_fields(&self, name: &str, allowed: &str) -> Result<(), DefinitionError> {
        if let Some(node) = self.optional(name)
            && node.value.is_object()
        {
            node.fields(allowed)?;
        }
        Ok(())
    }

    fn each_entry(
        &self,
        name: &str,
        mut check: impl FnMut(&Self) -> Result<(), DefinitionError>,
    ) -> Result<(), DefinitionError> {
        if let Some(node) = self.optional(name) {
            for (key, value) in node.map()? {
                check(&node.child(key, value))?;
            }
        }
        Ok(())
    }

    fn string_set(&self, field: &str) -> Result<(), DefinitionError> {
        let mut items = BTreeSet::new();
        self.each_item(field, |item| {
            if !items.insert(item.text()?) {
                return Err(item.fail("duplicate set element"));
            }
            Ok(())
        })
    }

    fn each_item(
        &self,
        name: &str,
        mut check: impl FnMut(&Self) -> Result<(), DefinitionError>,
    ) -> Result<(), DefinitionError> {
        if let Some(node) = self.optional(name) {
            for (index, value) in node.array()?.iter().enumerate() {
                check(&node.child(&index.to_string(), value))?;
            }
        }
        Ok(())
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
};

use bigip_conf_tree::{
    model::ModelObject,
    objects::read_view,
    parser::parse_bigip_conf,
    value::{
        Address, Destination, Endpoint as NativeEndpoint, ListItemValue, ObjectPath, RouteDomain,
    },
};
use pyo3::{
    create_exception,
    exceptions::{PyDeprecationWarning, PyLookupError, PyValueError},
    prelude::*,
    types::PyString,
};

use bigip_archive::ConfigMember;
use bigip_archive_input::{PassphraseOptions, resolve_passphrase};
use bigip_control::{
    Call,
    driver::archive::{self, Format, Open, Scope},
    projection::MonitorPolicy,
    transport::file::File,
};
use bigip_object::Via;

use crate::adaptor::value_error;

create_exception!(bigip_control, UnresolvedReferenceError, PyLookupError);

struct Node {
    path: String,
    kind: String,
    object: Option<ModelObject>,
}

struct Edge {
    target: usize,
    property: String,
}

struct Provenance {
    sha256: String,
    members: Vec<String>,
}

struct Snapshot {
    authority: String,
    provenance: Option<Provenance>,
    nodes: Vec<Node>,
    outgoing: Vec<Vec<Edge>>,
    by_path: BTreeMap<(String, String), usize>,
}

impl Snapshot {
    fn parse(source: &str, authority: String) -> PyResult<Self> {
        let member = ConfigMember {
            path: "snapshot.scf".into(),
            partition: "Common".into(),
            source: source.into(),
        };
        Self::from_sources(&[member], authority)
    }

    fn from_sources(members: &[ConfigMember], authority: String) -> PyResult<Self> {
        let files: Vec<(&str, &str)> = members
            .iter()
            .map(|member| (member.path.as_str(), member.source.as_str()))
            .collect();
        let read = read_view(&authority, &files).map_err(value_error)?;
        let mut objects: HashMap<(String, String), ModelObject> = HashMap::new();
        for member in members {
            for placed in parse_bigip_conf(&member.source, &member.partition).objects {
                if let Some(kind) = model_kind(&placed.object) {
                    objects.insert((kind.to_owned(), placed.full_path), placed.object);
                }
            }
        }
        let mut nodes = Vec::new();
        let mut ids = HashMap::new();
        let mut by_path = BTreeMap::new();
        let top = read
            .view
            .objects()
            .filter(|object| object.parent().is_none());
        for object in top {
            let kind = object.kind().as_str().replace(' ', "_");
            let path = object.name().unwrap_or_default().to_owned();
            let typed = objects.remove(&(kind.clone(), path.clone()));
            if typed.is_some() {
                by_path.insert((kind.clone(), path.clone()), nodes.len());
            }
            ids.insert(object.id(), nodes.len());
            nodes.push(Node {
                path,
                kind,
                object: typed,
            });
        }
        let mut outgoing: Vec<Vec<Edge>> = (0..nodes.len()).map(|_| Vec::new()).collect();
        let top = read
            .view
            .objects()
            .filter(|object| object.parent().is_none());
        for object in top {
            for link in object.links() {
                let Ok(target) = link.target else { continue };
                if let (Some(&source), Some(&target)) =
                    (ids.get(&object.id()), ids.get(&target.id()))
                {
                    let property = match link.via {
                        Via::Code => format!("irule:{}", link.field),
                        Via::Field | Via::Text => link.field.to_owned(),
                    };
                    outgoing[source].push(Edge { target, property });
                }
            }
        }
        Ok(Self {
            authority,
            provenance: None,
            nodes,
            outgoing,
            by_path,
        })
    }

    fn find(&self, kind: &str, path: &str) -> PyResult<usize> {
        ObjectPath::parse_qualified(path).map_err(value_error)?;
        self.by_path
            .get(&(kind.to_owned(), path.to_owned()))
            .copied()
            .ok_or_else(|| PyLookupError::new_err(format!("{kind} {path} was not found")))
    }
}

fn model_kind(object: &ModelObject) -> Option<&'static str> {
    match object {
        ModelObject::VirtualServer(_) => Some("ltm_virtual"),
        ModelObject::Pool(_) => Some("ltm_pool"),
        ModelObject::Rule(_) => Some("ltm_rule"),
        _ => None,
    }
}

/// `Graph` goes away. It stays for one minor version and warns at each use.
fn retired(py: Python<'_>) -> PyResult<()> {
    let message =
        c"Graph goes away: load a view with device.load, or open an archive with Adaptor.open";
    PyErr::warn(py, &py.get_type::<PyDeprecationWarning>(), message, 1)
}

#[pyclass(frozen, module = "bigip_control")]
pub(crate) struct Graph(Arc<Snapshot>);

#[pymethods]
impl Graph {
    /// Return an immutable view of configuration text.
    #[staticmethod]
    #[pyo3(signature = (source, *, authority = "default".to_owned()))]
    fn from_scf(py: Python<'_>, source: &str, authority: String) -> PyResult<Self> {
        retired(py)?;
        Snapshot::parse(source, authority).map(|snapshot| Self(Arc::new(snapshot)))
    }

    /// Return an immutable view of a BIG-IP archive.
    #[staticmethod]
    #[pyo3(signature = (path, *, format, authority = "default".to_owned(), passphrase = None))]
    fn from_archive(
        py: Python<'_>,
        path: &Bound<'_, PyAny>,
        format: &str,
        authority: String,
        passphrase: Option<String>,
    ) -> PyResult<Self> {
        retired(py)?;
        let format = archive::parse_format(format).map_err(value_error)?;
        let path: PathBuf = path.extract()?;
        if !std::fs::metadata(&path).map_err(value_error)?.is_file() {
            return Err(PyValueError::new_err(
                "expected a regular configuration snapshot file",
            ));
        }
        let options = PassphraseOptions {
            explicit: passphrase,
            allow_prompt: false,
            ..PassphraseOptions::default()
        };
        let give = || resolve_passphrase(&options);
        let archive = archive::open(
            &Call::new(),
            &File::new(path),
            Open {
                format: Some(format),
                passphrase: Some(&give),
            },
        )
        .map_err(value_error)?;
        let sources: Vec<_> = archive
            .set
            .scope(Scope::Partition)
            .filter_map(|file| {
                Some(ConfigMember {
                    path: file.path.clone(),
                    partition: file.partition.clone(),
                    source: file.text()?.to_owned(),
                })
            })
            .collect();
        let mut snapshot = Snapshot::from_sources(&sources, authority)?;
        snapshot.provenance = Some(Provenance {
            sha256: archive.set.sha256,
            members: if format == Format::Scf {
                Vec::new()
            } else {
                sources.into_iter().map(|member| member.path).collect()
            },
        });
        Ok(Self(Arc::new(snapshot)))
    }

    #[getter]
    fn archive_sha256(&self) -> Option<&str> {
        self.0
            .provenance
            .as_ref()
            .map(|provenance| provenance.sha256.as_str())
    }

    #[getter]
    fn archive_members(&self) -> Option<Vec<String>> {
        self.0
            .provenance
            .as_ref()
            .map(|provenance| provenance.members.clone())
    }

    fn virtual_server(&self, path: &str) -> PyResult<VirtualServer> {
        self.0
            .find("ltm_virtual", path)
            .map(|index| VirtualServer(self.object(index)))
    }

    fn pool(&self, path: &str) -> PyResult<Pool> {
        self.0
            .find("ltm_pool", path)
            .map(|index| Pool(self.object(index)))
    }

    /// Return the link to the default pool. The link can have no target.
    fn pool_link(&self, virtual_server: &VirtualServer) -> PyResult<Option<PoolLink>> {
        self.check_snapshot(virtual_server)?;
        Ok(virtual_server.default_pool_link())
    }

    /// Return the pool links of the virtual server, and those of its iRules and
    /// policies.
    fn pool_links(&self, virtual_server: &VirtualServer) -> PyResult<Vec<PoolLink>> {
        self.check_snapshot(virtual_server)?;
        let root = virtual_server.0.index;
        let mut links: Vec<_> = virtual_server.default_pool_link().into_iter().collect();
        let mut visited = HashSet::from([root]);
        let mut queue = VecDeque::from([root]);
        while let Some(parent) = queue.pop_front() {
            for edge in &self.0.outgoing[parent] {
                match self.0.nodes[edge.target].kind.as_str() {
                    "ltm_pool" if parent != root || edge.property != "default-pool" => {
                        links.push(PoolLink::resolved(self.object(parent), edge));
                    }
                    "ltm_rule" | "ltm_policy" if visited.insert(edge.target) => {
                        queue.push_back(edge.target);
                    }
                    _ => {}
                }
            }
        }
        Ok(links)
    }

    /// Return each linked pool one time, in order of the first link.
    fn pools(&self, virtual_server: &VirtualServer) -> PyResult<Vec<Pool>> {
        let mut seen = HashSet::new();
        Ok(self
            .pool_links(virtual_server)?
            .iter()
            .filter_map(PoolLink::target)
            .filter(|pool| seen.insert(pool.0.index))
            .collect())
    }
}

impl Graph {
    fn object(&self, index: usize) -> GraphObject {
        GraphObject {
            snapshot: Arc::clone(&self.0),
            index,
        }
    }

    fn check_snapshot(&self, virtual_server: &VirtualServer) -> PyResult<()> {
        if Arc::ptr_eq(&self.0, &virtual_server.0.snapshot) {
            Ok(())
        } else {
            Err(PyValueError::new_err(
                "virtual server belongs to another graph snapshot",
            ))
        }
    }
}

#[pyclass(frozen, from_py_object, module = "bigip_control")]
#[derive(Clone)]
pub(crate) struct GraphObject {
    snapshot: Arc<Snapshot>,
    index: usize,
}

impl GraphObject {
    fn node(&self) -> &Node {
        &self.snapshot.nodes[self.index]
    }
}

#[pymethods]
impl GraphObject {
    #[getter]
    fn path(&self) -> &str {
        &self.node().path
    }

    #[getter]
    fn kind(&self) -> &str {
        &self.node().kind
    }

    #[getter]
    fn authority(&self) -> &str {
        &self.snapshot.authority
    }
}

#[pyclass(frozen, module = "bigip_control")]
pub(crate) struct VirtualServer(GraphObject);

#[pymethods]
impl VirtualServer {
    #[getter]
    fn path(&self) -> &str {
        self.0.path()
    }

    #[getter]
    fn destination(&self) -> Option<Endpoint> {
        let Some(ModelObject::VirtualServer(object)) = &self.0.node().object else {
            return None;
        };
        object.destination.clone().map(Endpoint)
    }

    #[getter]
    fn pool(&self) -> PyResult<Option<Pool>> {
        let Some(link) = self.default_pool_link() else {
            return Ok(None);
        };
        link.target().map(Some).ok_or_else(|| {
            UnresolvedReferenceError::new_err(format!(
                "default pool {} is unresolved",
                link.reference
            ))
        })
    }
}

impl VirtualServer {
    fn default_pool_link(&self) -> Option<PoolLink> {
        let Some(ModelObject::VirtualServer(object)) = &self.0.node().object else {
            return None;
        };
        if matches!(object.pool.as_str(), "" | "none") {
            return None;
        }
        let mut targets = self.0.snapshot.outgoing[self.0.index]
            .iter()
            .filter(|edge| {
                edge.property == "default-pool"
                    && self.0.snapshot.nodes[edge.target].kind == "ltm_pool"
            });
        let target = targets
            .next()
            .filter(|_| targets.next().is_none())
            .map(|edge| edge.target);
        Some(PoolLink {
            parent: self.0.clone(),
            target_index: target,
            parent_prop: "pool".into(),
            reference: object.pool.clone(),
        })
    }
}

#[pyclass(frozen, module = "bigip_control")]
pub(crate) struct Pool(GraphObject);

#[pymethods]
impl Pool {
    #[getter]
    fn path(&self) -> &str {
        self.0.path()
    }

    #[getter]
    fn monitor_policy(&self) -> PyResult<Option<PoolMonitorPolicy>> {
        let Some(ModelObject::Pool(object)) = &self.0.node().object else {
            return Ok(None);
        };
        if object.monitor.is_empty() {
            return Ok(None);
        }
        let policy: MonitorPolicy = object.monitor.parse().map_err(value_error)?;
        Ok(Some(policy.into()))
    }

    #[getter]
    fn members(&self) -> Vec<PoolMember> {
        let Some(ModelObject::Pool(object)) = &self.0.node().object else {
            return Vec::new();
        };
        object
            .members
            .items
            .iter()
            .filter_map(|item| {
                let ListItemValue::PoolMember(member) = &item.value else {
                    return None;
                };
                let endpoint = Destination::parse(&member.name)
                    .ok()
                    .and_then(|mut endpoint| {
                        if let Some(address) = &member.address {
                            endpoint.address = address.clone();
                        } else if !matches!(endpoint.address, Address::Ip(_)) {
                            return None;
                        }
                        Some(Endpoint(endpoint))
                    });
                Some(PoolMember {
                    name: member.name.clone(),
                    endpoint,
                })
            })
            .collect()
    }
}

#[pyclass(frozen, eq, from_py_object, module = "bigip_control")]
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum PoolMonitorMode {
    Inherit,
    Disabled,
    AllOf,
    AtLeast,
}

#[pyclass(frozen, module = "bigip_control")]
pub(crate) struct PoolMonitorPolicy {
    #[pyo3(get)]
    mode: PoolMonitorMode,
    #[pyo3(get)]
    minimum: Option<usize>,
    #[pyo3(get)]
    monitor_paths: Vec<String>,
}

impl From<MonitorPolicy> for PoolMonitorPolicy {
    fn from(policy: MonitorPolicy) -> Self {
        let (mode, minimum, monitors) = match policy {
            MonitorPolicy::Inherit => (PoolMonitorMode::Inherit, None, Vec::new()),
            MonitorPolicy::Disabled => (PoolMonitorMode::Disabled, None, Vec::new()),
            MonitorPolicy::AllOf(monitors) => (PoolMonitorMode::AllOf, None, monitors),
            MonitorPolicy::AtLeast { minimum, monitors } => {
                (PoolMonitorMode::AtLeast, Some(minimum), monitors)
            }
        };
        Self {
            mode,
            minimum,
            monitor_paths: monitors.iter().map(ToString::to_string).collect(),
        }
    }
}

#[pyclass(frozen, module = "bigip_control")]
pub(crate) struct PoolMember {
    #[pyo3(get)]
    name: String,
    endpoint: Option<Endpoint>,
}

#[pymethods]
impl PoolMember {
    #[getter]
    fn endpoint(&self) -> Option<Endpoint> {
        self.endpoint.clone()
    }
}

#[pyclass(frozen, from_py_object, module = "bigip_control")]
#[derive(Clone)]
pub(crate) struct Endpoint(Destination);

#[pymethods]
impl Endpoint {
    /// Return the endpoint for BIG-IP text. The route domain and the port are
    /// optional.
    #[staticmethod]
    fn parse(value: &str) -> PyResult<Self> {
        Destination::parse(value).map(Self).map_err(value_error)
    }

    fn __str__(&self) -> String {
        let wire = self.to_wire();
        match (self.port_spelling(), wire.rsplit_once(':')) {
            (Some(spelling), Some((host, _))) => format!("{host}:{spelling}"),
            _ => wire,
        }
    }

    /// Return the text that BIG-IP uses. An explicit route domain zero stays in
    /// the text.
    fn to_wire(&self) -> String {
        let mut address = self.0.address.clone();
        let scoped_domain = match &mut address {
            Address::Ip(ip) => ip.route_domain.take().map(RouteDomain::new),
            Address::Fqdn(_) => None,
        };
        NativeEndpoint {
            address,
            folder: self.0.folder.clone(),
            route_domain: scoped_domain.or_else(|| self.0.route_domain.clone()),
            port: self.port(),
        }
        .to_string()
    }

    #[getter]
    fn address<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        match &self.0.address {
            Address::Ip(ip) => py
                .import("ipaddress")?
                .call_method1("ip_address", (ip.addr.to_string(),)),
            Address::Fqdn(name) => Ok(PyString::new(py, &name.to_string()).into_any()),
        }
    }

    #[getter]
    fn ip<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        match &self.0.address {
            Address::Ip(_) => self.address(py).map(Some),
            Address::Fqdn(_) => Ok(None),
        }
    }

    #[getter]
    fn hostname(&self) -> Option<String> {
        match &self.0.address {
            Address::Ip(_) => None,
            Address::Fqdn(name) => Some(name.to_string()),
        }
    }

    #[getter]
    fn route_domain(&self) -> Option<u32> {
        let scoped_domain = match &self.0.address {
            Address::Ip(ip) => ip.route_domain,
            Address::Fqdn(_) => None,
        };
        scoped_domain.or_else(|| self.0.route_domain.as_ref().map(|domain| domain.id))
    }

    #[getter]
    fn port(&self) -> Option<u16> {
        self.port_spelling().map(|_| self.0.port.port)
    }

    #[getter]
    fn port_spelling(&self) -> Option<&str> {
        (!self.0.port.spelling.is_empty()).then_some(&self.0.port.spelling)
    }

    #[getter]
    fn folder<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.0
            .folder
            .as_ref()
            .map(|folder| {
                py.import("bigip_control.model")?
                    .getattr("Folder")?
                    .call1((folder.to_string(),))
            })
            .transpose()
    }

    #[getter]
    fn partition<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.folder(py)?
            .map(|folder| folder.getattr("partition"))
            .transpose()
    }
}

#[pyclass(frozen, module = "bigip_control")]
pub(crate) struct PoolLink {
    #[pyo3(get)]
    parent: GraphObject,
    target_index: Option<usize>,
    #[pyo3(get)]
    parent_prop: String,
    #[pyo3(get)]
    reference: String,
}

impl PoolLink {
    fn resolved(parent: GraphObject, edge: &Edge) -> Self {
        let reference = parent.snapshot.nodes[edge.target].path.clone();
        let parent_prop = if edge.property.starts_with("irule:") {
            "source".to_owned()
        } else {
            edge.property.clone()
        };
        Self {
            parent,
            target_index: Some(edge.target),
            parent_prop,
            reference,
        }
    }
}

#[pymethods]
impl PoolLink {
    #[getter]
    fn target(&self) -> Option<Pool> {
        self.target_index.map(|index| {
            Pool(GraphObject {
                snapshot: Arc::clone(&self.parent.snapshot),
                index,
            })
        })
    }
}

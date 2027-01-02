// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Dispatch native and provider work through the routes of one frozen graph.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use bigip_call::{Call, Class, Error, Problem};
use bigip_estate::definitions::Digest;

use super::{Attempt, Comparison, Contract, Event, Executor, Graph, Qualification, Work};

struct Route {
    worker: usize,
    effect: Digest,
}

/// An executor that binds each admitted graph unit to one exact worker.
/// A worker can handle multiple units, such as stages of the same native
/// engine. The configured comparison worker can read the entire contract.
pub struct RoutedExecutor<'a> {
    graph: Cow<'a, Graph>,
    workers: Vec<&'a mut dyn Executor>,
    routes: BTreeMap<String, Route>,
    comparison: Option<usize>,
}

impl fmt::Debug for RoutedExecutor<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("RoutedExecutor")
            .field("graph", &self.graph.digest())
            .field("units", &self.routes.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl<'a> RoutedExecutor<'a> {
    /// Start with a frozen graph and no executable routes.
    #[must_use]
    pub const fn new(graph: &'a Graph) -> Self {
        Self {
            graph: Cow::Borrowed(graph),
            workers: Vec::new(),
            routes: BTreeMap::new(),
            comparison: None,
        }
    }

    /// Register all of a worker's units in one operation.
    ///
    /// # Errors
    /// A requested unit is unknown, unencodable or already bound.
    pub fn bind(&mut self, units: &[&str], worker: &'a mut dyn Executor) -> Result<(), Problem> {
        let worker_index = self.workers.len();
        self.bind_routes(units, worker_index)?;
        self.workers.push(worker);
        Ok(())
    }

    /// Use the worker of an unchanged unit for newly reviewed operations.
    ///
    /// # Errors
    /// The original binding or any requested unit is unknown or ambiguous.
    pub fn bind_with(&mut self, units: &[&str], bound_unit: &str) -> Result<(), Problem> {
        let worker = self.routes.get(bound_unit).ok_or_else(scope)?.worker;
        self.bind_routes(units, worker)
    }

    /// Carry forward worker assignments for unchanged units and bind their
    /// successor effect digests. Each worker qualifies the exact new effect.
    /// Conditional admission of the successor still precedes dispatch.
    ///
    /// # Errors
    /// A retained unit has no canonical representation in the successor.
    pub fn replace_graph(&mut self, graph: &Graph) -> Result<(), Problem> {
        let mut routes = BTreeMap::new();
        for (name, route) in &self.routes {
            let old = &self.graph.units()[name];
            if graph
                .units()
                .get(name)
                .is_some_and(|next| old.same_rendered_effect(next))
            {
                let effect = graph.effect(name).map_err(|_| scope())?.ok_or_else(scope)?;
                routes.insert(
                    name.clone(),
                    Route {
                        worker: route.worker,
                        effect,
                    },
                );
            }
        }
        self.routes = routes;
        self.comparison = self
            .comparison
            .filter(|worker| self.routes.values().any(|route| route.worker == *worker));
        self.graph = Cow::Owned(graph.clone());
        Ok(())
    }

    fn bind_routes(&mut self, units: &[&str], worker_index: usize) -> Result<(), Problem> {
        let unique: BTreeSet<_> = units.iter().copied().collect();
        if units.is_empty() || units.len() != unique.len() {
            return Err(scope());
        }
        let routes = units
            .iter()
            .map(|name| {
                if self.routes.contains_key(*name) {
                    return Err(scope());
                }
                let effect = self
                    .graph
                    .effect(name)
                    .map_err(|_| scope())?
                    .ok_or_else(scope)?;
                Ok((
                    (*name).to_owned(),
                    Route {
                        worker: worker_index,
                        effect,
                    },
                ))
            })
            .collect::<Result<Vec<_>, Problem>>()?;
        self.routes.extend(routes);
        Ok(())
    }

    /// Select a registered worker to supply the independent comparison cut.
    ///
    /// # Errors
    /// The unit has no route or a comparison worker was already selected.
    pub fn use_comparison(&mut self, unit: &str) -> Result<(), Problem> {
        if self.comparison.is_some() {
            return Err(scope());
        }
        self.comparison = Some(self.routes.get(unit).ok_or_else(scope)?.worker);
        Ok(())
    }

    fn check_complete(&self) -> Result<(), Problem> {
        if self.routes.len() != self.graph.units().len() {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.qualify.capability",
                "one or more units of the admitted estate graph have no executor route",
            ));
        }
        Ok(())
    }

    fn worker(&mut self, work: &Work) -> Result<&mut (dyn Executor + 'a), Problem> {
        let route = self.routes.get(&work.name).ok_or_else(scope)?;
        let unit = self.graph.units().get(&work.name).ok_or_else(scope)?;
        if route.effect != work.exact_effect
            || unit.class != work.class
            || unit.key.authority != work.authority
            || unit.key.generation != work.target_generation
            || unit.key.writer_epoch != work.writer_epoch
        {
            return Err(scope());
        }
        Ok(&mut *self.workers[route.worker])
    }
}

impl Executor for RoutedExecutor<'_> {
    fn qualify(&mut self, call: &Call, work: &Work) -> Result<Qualification, Error> {
        self.check_complete()?;
        self.worker(work)?.qualify(call, work)
    }

    fn submit(&mut self, call: &Call, work: &Work, attempt: &Attempt) -> Result<Event, Error> {
        self.check_complete()?;
        self.worker(work)?.submit(call, work, attempt)
    }

    fn inspect(
        &mut self,
        call: &Call,
        work: &Work,
        attempt: &Attempt,
        task: Option<Digest>,
    ) -> Result<Event, Error> {
        self.worker(work)?.inspect(call, work, attempt, task)
    }

    fn comparison(
        &mut self,
        call: &Call,
        run: Digest,
        contract: &Contract,
    ) -> Result<Option<Comparison>, Error> {
        if contract.graph() != self.graph.digest() {
            return Err(scope().into());
        }
        let Some(worker) = self.comparison else {
            return Ok(None);
        };
        self.workers[worker].comparison(call, run, contract)
    }
}

fn scope() -> Problem {
    Problem::new(
        Class::Integrity,
        "bigip.preview.requirements",
        "the executor route does not match a unique operation of the admitted estate graph",
    )
}

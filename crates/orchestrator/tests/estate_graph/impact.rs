// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_orchestrator::estate::impact::{Index, Input};

use super::{BTreeSet, Class, FixturePack, Graph, digest, fixture, native, placement, unit};

#[test]
fn indexed_invalidation_is_bounded_even_with_unrelated_deployments() {
    let mut program = fixture();
    // These are independently named deployments with no dependency on the
    // selected web input. Their presence cannot expand the changed closure.
    for id in 0..1024 {
        program.declarations.push(unit(
            &format!("other-{id:04}"),
            Class::Prepare,
            native("front"),
        ));
    }
    let graph = Graph::compile(&program, &placement("public", "web"), Some(&FixturePack)).unwrap();
    let index = Index::from_graph(&graph);
    let changes = BTreeSet::from([
        Input::Fact(digest("http-profile@2")),
        Input::Authority("unselected-site".into()),
    ]);
    let mut cursor = Some(index.start(&changes));
    let mut single = Vec::new();
    while let Some(next) = cursor {
        let page = index.advance(next, 1).unwrap();
        assert_eq!(page.affected.len(), 1);
        single.extend(page.affected);
        cursor = page.next;
    }
    let full = index.advance(index.start(&changes), 32).unwrap();
    assert_eq!(single, full.affected);
    assert!(full.next.is_none());
    assert_eq!(single, ["web", "ingress", "dns"]);
    let unrelated = [Input::Authority("unselected-site".into())].into();
    let unaffected = index.advance(index.start(&unrelated), 1).unwrap();
    assert_eq!(unaffected.affected, [] as [String; 0]);
    assert!(unaffected.next.is_none());
    let other =
        Graph::compile(&fixture(), &placement("public", "web"), Some(&FixturePack)).unwrap();
    assert!(
        Index::from_graph(&other)
            .advance(index.start(&changes), 1)
            .is_err()
    );
}

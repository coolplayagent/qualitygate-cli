//! Enumerate simple directed cycles touching a selected edge without duplicating rotations.
use anyhow::{Result, ensure};
use std::{collections::BTreeSet, time::Instant};

pub(crate) type Edge = (usize, usize);

pub(crate) fn deadline(end: Instant) -> Result<()> {
    ensure!(Instant::now() < end, "graph budget exceeded: 30 s deadline");
    Ok(())
}

// Iterative Kosaraju decomposition discards edges between components before any path search.
fn components(forward: &[Vec<usize>], reverse: &[Vec<usize>], end: Instant) -> Result<Vec<usize>> {
    let mut seen = vec![false; forward.len()];
    let mut finished = Vec::new();
    for root in 0..forward.len() {
        if seen[root] {
            continue;
        }
        seen[root] = true;
        let mut frames = vec![(root, 0)];
        while let Some((node, cursor)) = frames.last_mut() {
            deadline(end)?;
            if let Some(&next) = forward[*node].get(*cursor) {
                *cursor += 1;
                if !seen[next] {
                    seen[next] = true;
                    frames.push((next, 0));
                }
            } else {
                finished.push(*node);
                frames.pop();
            }
        }
    }
    let mut component = vec![usize::MAX; forward.len()];
    for root in finished.into_iter().rev() {
        if component[root] != usize::MAX {
            continue;
        }
        let mut pending = vec![root];
        component[root] = root;
        while let Some(node) = pending.pop() {
            deadline(end)?;
            for &next in &reverse[node] {
                if component[next] == usize::MAX {
                    component[next] = root;
                    pending.push(next);
                }
            }
        }
    }
    Ok(component)
}

struct Search<'a> {
    forward: &'a [Vec<usize>],
    reverse: &'a [Vec<usize>],
    component: &'a [usize],
    selected: &'a BTreeSet<Edge>,
    anchor: Edge,
    end: Instant,
}

impl Search<'_> {
    fn allowed(&self, edge: Edge) -> bool {
        self.component[edge.0] == self.component[self.anchor.0]
            && self.component[edge.1] == self.component[self.anchor.0]
            && (edge >= self.anchor || !self.selected.contains(&edge))
    }

    // Prune prefixes with no simple return to the anchor. Without this reachability
    // check a dense acyclic subgraph inside a component can force exponential dead ends.
    fn successors(&self, node: usize, occupied: &[bool]) -> Result<std::vec::IntoIter<usize>> {
        let start = self.anchor.0;
        let mut returns = vec![false; self.forward.len()];
        returns[start] = true;
        let mut pending = vec![start];
        while let Some(target) = pending.pop() {
            deadline(self.end)?;
            for &source in &self.reverse[target] {
                if !occupied[source] && !returns[source] && self.allowed((source, target)) {
                    returns[source] = true;
                    pending.push(source);
                }
            }
        }
        Ok(self.forward[node]
            .iter()
            .copied()
            .filter(|&next| returns[next] && self.allowed((node, next)))
            .collect::<Vec<_>>()
            .into_iter())
    }

    fn enumerate(&self, visit: &mut impl FnMut(&[usize]) -> Result<()>) -> Result<()> {
        let (start, second) = self.anchor;
        let mut path = vec![start, second];
        let mut occupied = vec![false; self.forward.len()];
        occupied[start] = true;
        occupied[second] = true;
        let mut frames = vec![self.successors(second, &occupied)?];
        while let Some(frame) = frames.last_mut() {
            deadline(self.end)?;
            match frame.next() {
                Some(next) if next == start => {
                    // Vertex indices follow sorted element IDs. Retain direction, rotate only.
                    let minimum = path.iter().enumerate().min_by_key(|(_, id)| *id).unwrap().0;
                    let mut cycle = path[minimum..].to_vec();
                    cycle.extend_from_slice(&path[..minimum]);
                    cycle.push(cycle[0]);
                    visit(&cycle)?;
                }
                Some(next) => {
                    occupied[next] = true;
                    path.push(next);
                    frames.push(self.successors(next, &occupied)?);
                }
                None => {
                    frames.pop();
                    occupied[path.pop().expect("each frame owns a path vertex")] = false;
                }
            }
        }
        Ok(())
    }
}

/// Each cycle belongs to its least selected edge. Cycles without a selected edge
/// never enter the search. Adjacency slices must be sorted, unique and loop-free.
pub(crate) fn enumerate(
    forward: &[Vec<usize>],
    selected: &BTreeSet<Edge>,
    end: Instant,
    mut visit: impl FnMut(&[usize]) -> Result<()>,
) -> Result<()> {
    deadline(end)?;
    if selected.is_empty() {
        return Ok(());
    }
    let mut reverse = vec![Vec::new(); forward.len()];
    for (from, successors) in forward.iter().enumerate() {
        deadline(end)?;
        for &to in successors {
            reverse[to].push(from);
        }
    }
    let component = components(forward, &reverse, end)?;
    for &anchor in selected {
        deadline(end)?;
        if component[anchor.0] == component[anchor.1] {
            Search {
                forward,
                reverse: &reverse,
                component: &component,
                selected,
                anchor,
                end,
            }
            .enumerate(&mut visit)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn cycles(adjacency: &[Vec<usize>], selected: &[Edge]) -> Vec<Vec<usize>> {
        let mut result = Vec::new();
        enumerate(
            adjacency,
            &selected.iter().copied().collect(),
            Instant::now() + Duration::from_secs(2),
            |cycle| {
                result.push(cycle.to_vec());
                Ok(())
            },
        )
        .unwrap();
        result.sort();
        result
    }

    #[test]
    fn overlapping_cycles_include_both_orientations_and_share_an_attributable_edge() {
        let graph = [vec![1, 2], vec![0, 2], vec![0, 1], vec![0]];
        let edges = [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1), (3, 0)];
        assert_eq!(
            cycles(&graph, &edges),
            [
                vec![0, 1, 0],
                vec![0, 1, 2, 0],
                vec![0, 2, 0],
                vec![0, 2, 1, 0],
                vec![1, 2, 1]
            ]
        );
        assert_eq!(cycles(&graph, &[(1, 2)]), [vec![0, 1, 2, 0], vec![1, 2, 1]]);
        assert!(cycles(&graph, &[(3, 0)]).is_empty());
        assert!(cycles(&graph, &[]).is_empty());
    }

    #[test]
    fn all_three_vertex_graphs_and_selections_match_distinct_directed_cycles() {
        let edges = [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)];
        let candidates = [
            vec![0, 1, 0],
            vec![0, 2, 0],
            vec![1, 2, 1],
            vec![0, 1, 2, 0],
            vec![0, 2, 1, 0],
        ];
        for graph_mask in 0..(1 << edges.len()) {
            let mut adjacency = vec![Vec::new(); 3];
            for (bit, &(from, to)) in edges.iter().enumerate() {
                if graph_mask & (1 << bit) != 0 {
                    adjacency[from].push(to);
                }
            }
            for selection in 0..(1 << edges.len()) {
                let anchors: Vec<_> = edges
                    .iter()
                    .enumerate()
                    .filter(|(bit, _)| graph_mask & selection & (1 << bit) != 0)
                    .map(|(_, edge)| *edge)
                    .collect();
                let mut expected: Vec<_> = candidates
                    .iter()
                    .filter(|cycle| {
                        cycle.windows(2).all(|s| adjacency[s[0]].contains(&s[1]))
                            && cycle.windows(2).any(|s| anchors.contains(&(s[0], s[1])))
                    })
                    .cloned()
                    .collect();
                expected.sort();
                assert_eq!(cycles(&adjacency, &anchors), expected);
            }
        }
    }

    #[test]
    fn dense_dag_with_exponentially_many_paths_has_no_cycles() {
        let graph: Vec<Vec<_>> = (0..128).map(|node| ((node + 1)..128).collect()).collect();
        let edges: Vec<_> = graph
            .iter()
            .enumerate()
            .flat_map(|(from, tos)| tos.iter().map(move |&to| (from, to)))
            .collect();
        assert!(cycles(&graph, &edges).is_empty());
        assert!(enumerate(&graph, &BTreeSet::new(), Instant::now(), |_| Ok(())).is_err());
    }
}

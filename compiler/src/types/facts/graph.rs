//! The graph machinery the type facts share: a directed graph, an iterative
//! strongly connected component pass, and a worklist of entries that rise at
//! most once.
//!
//! Every pass here uses an explicit stack, so a declaration chain of any
//! length costs heap memory, never compiler stack.

/// A directed graph over the nodes `0..len`.
///
/// Each node keeps its successors in insertion order, so a pass over the
/// graph visits them in the order the caller added them: source order for
/// every graph the type table builds.
#[derive(Debug, Default)]
pub(crate) struct Graph {
    successors: Vec<Vec<usize>>,
}

impl Graph {
    /// An empty graph with `len` nodes.
    pub(crate) fn new(len: usize) -> Self {
        Self {
            successors: vec![Vec::new(); len],
        }
    }

    /// The number of nodes.
    pub(crate) fn len(&self) -> usize {
        self.successors.len()
    }

    /// Adds the edge `from -> to`. A repeated edge is kept once.
    pub(crate) fn add_edge(&mut self, from: usize, to: usize) {
        let successors = &mut self.successors[from];
        if !successors.contains(&to) {
            successors.push(to);
        }
    }

    /// The nodes `node` has an edge to, in insertion order.
    pub(crate) fn successors(&self, node: usize) -> &[usize] {
        &self.successors[node]
    }

    /// True when `node` has an edge to itself.
    pub(crate) fn has_self_edge(&self, node: usize) -> bool {
        self.successors[node].contains(&node)
    }

    /// The strongly connected components, each sorted by node number, in
    /// reverse topological order: every component comes after all the
    /// components it has an edge to.
    ///
    /// This is Tarjan's algorithm with the recursion replaced by an explicit
    /// stack of `(node, next successor)` frames. Roots are tried in node
    /// order and successors in insertion order, so the result depends only on
    /// the graph.
    ///
    /// # Example
    ///
    /// ```text
    /// 0 -> 1, 1 -> 0, 1 -> 2   gives   [[2], [0, 1]]
    /// ```
    pub(crate) fn components(&self) -> Vec<Vec<usize>> {
        const UNVISITED: usize = usize::MAX;
        let len = self.len();
        let mut index = vec![UNVISITED; len];
        let mut low = vec![0usize; len];
        let mut on_stack = vec![false; len];
        let mut stack: Vec<usize> = Vec::new();
        let mut frames: Vec<(usize, usize)> = Vec::new();
        let mut components = Vec::new();
        let mut counter = 0usize;
        for root in 0..len {
            if index[root] != UNVISITED {
                continue;
            }
            index[root] = counter;
            low[root] = counter;
            counter += 1;
            stack.push(root);
            on_stack[root] = true;
            frames.push((root, 0));
            while let Some(frame) = frames.last_mut() {
                let node = frame.0;
                if let Some(&next) = self.successors[node].get(frame.1) {
                    frame.1 += 1;
                    if index[next] == UNVISITED {
                        index[next] = counter;
                        low[next] = counter;
                        counter += 1;
                        stack.push(next);
                        on_stack[next] = true;
                        frames.push((next, 0));
                    } else if on_stack[next] {
                        low[node] = low[node].min(index[next]);
                    }
                    continue;
                }
                frames.pop();
                if let Some(parent) = frames.last() {
                    low[parent.0] = low[parent.0].min(low[node]);
                }
                if low[node] == index[node] {
                    let mut component = Vec::new();
                    while let Some(member) = stack.pop() {
                        on_stack[member] = false;
                        component.push(member);
                        if member == node {
                            break;
                        }
                    }
                    component.sort_unstable();
                    components.push(component);
                }
            }
        }
        components
    }

    /// True when the component, as returned by [`Graph::components`], holds a
    /// cycle: more than one node, or one node with an edge to itself.
    pub(crate) fn is_cyclic(&self, component: &[usize]) -> bool {
        component.len() > 1 || component.first().is_some_and(|&node| self.has_self_edge(node))
    }
}

/// A set of numbered entries that each become true at most once, with the
/// entries that rose but were not yet handled kept on a stack.
///
/// A monotone fixpoint raises an entry when it first becomes true and pops
/// it to re-evaluate only what reads it, so every entry is handled once
/// however the dependencies are ordered.
#[derive(Debug, Default)]
pub(crate) struct Worklist {
    raised: Vec<bool>,
    pending: Vec<usize>,
}

impl Worklist {
    /// A worklist of `len` entries, all false.
    pub(crate) fn new(len: usize) -> Self {
        Self {
            raised: vec![false; len],
            pending: Vec::new(),
        }
    }

    /// Makes `entry` true; returns false when it already was.
    pub(crate) fn raise(&mut self, entry: usize) -> bool {
        if self.raised[entry] {
            return false;
        }
        self.raised[entry] = true;
        self.pending.push(entry);
        true
    }

    /// True when `entry` has risen.
    pub(crate) fn is_raised(&self, entry: usize) -> bool {
        self.raised[entry]
    }

    /// The next risen entry not yet handled.
    pub(crate) fn pop(&mut self) -> Option<usize> {
        self.pending.pop()
    }

    /// Every entry's final value, once no entry is pending.
    pub(crate) fn into_values(self) -> Vec<bool> {
        debug_assert!(self.pending.is_empty(), "a worklist is read before its fixpoint");
        self.raised
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a graph from an edge list.
    fn graph(len: usize, edges: &[(usize, usize)]) -> Graph {
        let mut graph = Graph::new(len);
        for &(from, to) in edges {
            graph.add_edge(from, to);
        }
        graph
    }

    #[test]
    fn components_come_in_reverse_topological_order() {
        let graph = graph(4, &[(0, 1), (1, 0), (1, 2), (3, 0)]);
        assert_eq!(graph.components(), vec![vec![2], vec![0, 1], vec![3]]);
        assert!(graph.is_cyclic(&[0, 1]));
        assert!(!graph.is_cyclic(&[2]));
    }

    #[test]
    fn a_self_edge_makes_a_one_node_component_cyclic() {
        let graph = graph(2, &[(0, 0), (1, 0)]);
        assert_eq!(graph.components(), vec![vec![0], vec![1]]);
        assert!(graph.is_cyclic(&[0]));
        assert!(!graph.is_cyclic(&[1]));
    }

    #[test]
    fn a_long_chain_and_a_long_ring_use_no_compiler_stack() {
        // A recursive pass would need one frame per node here; the explicit
        // stack keeps the test thread's default stack untouched.
        let len = 200_000;
        let chain = graph(len, &(1..len).map(|node| (node, node - 1)).collect::<Vec<_>>());
        let components = chain.components();
        assert_eq!(components.len(), len);
        assert_eq!(components[0], vec![0]);
        let mut edges: Vec<(usize, usize)> = (0..len).map(|node| (node, (node + 1) % len)).collect();
        edges.push((0, 0));
        let ring = graph(len, &edges);
        let components = ring.components();
        assert_eq!(components.len(), 1);
        assert_eq!(components[0].len(), len);
    }

    #[test]
    fn a_worklist_raises_each_entry_once() {
        let mut work = Worklist::new(3);
        assert!(work.raise(2));
        assert!(!work.raise(2));
        assert!(work.is_raised(2));
        assert_eq!(work.pop(), Some(2));
        assert_eq!(work.pop(), None);
        assert_eq!(work.into_values(), vec![false, false, true]);
    }
}

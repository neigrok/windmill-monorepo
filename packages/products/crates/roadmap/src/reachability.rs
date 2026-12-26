use std::iter;

#[derive(Clone, Debug)]
pub(crate) struct BitSet {
    words: Vec<u64>,
}

impl BitSet {
    pub(crate) fn new() -> BitSet {
        BitSet { words: Vec::new() }
    }

    pub(crate) fn insert(&mut self, bit: usize) {
        let word = bit / 64;
        if self.words.len() <= word {
            self.words.resize(word + 1, 0);
        }

        self.words[word] |= 1 << (bit % 64);
    }

    pub(crate) fn contains(&self, bit: usize) -> bool {
        self.words.get(bit / 64).is_some_and(|word| word & (1 << (bit % 64)) != 0)
    }

    pub(crate) fn union(&mut self, other: &BitSet) {
        if self.words.len() < other.words.len() {
            self.words.resize(other.words.len(), 0);
        }

        for (word, other_word) in self.words.iter_mut().zip(&other.words) {
            *word |= other_word;
        }
    }

    pub(crate) fn difference(&self, other: &BitSet) -> BitSet {
        let words = self
            .words
            .iter()
            .enumerate()
            .map(|(index, word)| word & !other.words.get(index).copied().unwrap_or(0))
            .collect();

        BitSet { words }
    }

    pub(crate) fn len(&self) -> usize {
        self.words.iter().map(|word| word.count_ones() as usize).sum()
    }

    pub(crate) fn first(&self) -> Option<usize> {
        self.ones().next()
    }

    pub(crate) fn ones(&self) -> impl Iterator<Item = usize> + '_ {
        self.words.iter().enumerate().flat_map(|(index, &word)| {
            let remaining = iter::successors((word != 0).then_some(word), |&rest| {
                let without_lowest = rest & (rest - 1);
                (without_lowest != 0).then_some(without_lowest)
            });
            remaining.map(move |rest| index * 64 + rest.trailing_zeros() as usize)
        })
    }
}

pub(crate) struct Components {
    groups: Vec<Vec<usize>>,
    vertex_components: Vec<usize>,
}

impl Components {
    pub(crate) fn new(parents: &[Vec<usize>]) -> Components {
        let size = parents.len();
        let mut reached: Vec<Option<usize>> = vec![None; size];
        let mut lowest = vec![0; size];
        let mut on_stack = vec![false; size];
        let mut serial = 0;

        let mut stack = Vec::new();
        let mut walk = Vec::new();

        let mut groups = Vec::new();
        let mut vertex_components = vec![0; size];

        for start in 0..size {
            if reached[start].is_some() {
                continue;
            }

            walk.push(Frame::new(start));
            while let Some(top) = walk.last_mut() {
                let vertex = top.vertex();
                if reached[vertex].is_none() {
                    reached[vertex] = Some(serial);
                    lowest[vertex] = serial;
                    serial += 1;
                    on_stack[vertex] = true;
                    stack.push(vertex);
                }

                if let Some(parent) = top.next_parent(parents) {
                    match reached[parent] {
                        None => walk.push(Frame::new(parent)),
                        Some(order) if on_stack[parent] => {
                            lowest[vertex] = lowest[vertex].min(order)
                        }
                        Some(_) => {}
                    }
                    continue;
                }

                walk.pop();
                if let Some(caller) = walk.last() {
                    lowest[caller.vertex()] = lowest[caller.vertex()].min(lowest[vertex]);
                }
                if reached[vertex] != Some(lowest[vertex]) {
                    continue;
                }

                let mut group = Vec::new();
                while let Some(member) = stack.pop() {
                    on_stack[member] = false;
                    vertex_components[member] = groups.len();
                    group.push(member);
                    if member == vertex {
                        break;
                    }
                }
                groups.push(group);
            }
        }

        Components {
            groups,
            vertex_components,
        }
    }

    pub(crate) fn cycles(parents: &[Vec<usize>]) -> Vec<Vec<usize>> {
        Components::new(parents)
            .groups
            .into_iter()
            .filter(|group| group.len() > 1 || parents[group[0]].contains(&group[0]))
            .collect()
    }

    pub(crate) fn groups(&self) -> &[Vec<usize>] {
        &self.groups
    }

    pub(crate) fn component(&self, vertex: usize) -> usize {
        self.vertex_components[vertex]
    }
}

struct Frame {
    vertex: usize,
    walked_parents: usize,
}

impl Frame {
    fn new(vertex: usize) -> Frame {
        Frame {
            vertex,
            walked_parents: 0,
        }
    }

    fn vertex(&self) -> usize {
        self.vertex
    }

    fn next_parent(&mut self, parents: &[Vec<usize>]) -> Option<usize> {
        let parent = parents[self.vertex].get(self.walked_parents).copied()?;
        self.walked_parents += 1;

        Some(parent)
    }
}

pub(crate) struct Reachability {
    components: Components,
    rows: Vec<BitSet>,
}

impl Reachability {
    pub(crate) fn new(parents: &[Vec<usize>], seeds: &[Vec<usize>]) -> Reachability {
        let components = Components::new(parents);

        let mut rows: Vec<BitSet> = Vec::with_capacity(components.groups().len());
        for (component, group) in components.groups().iter().enumerate() {
            let mut row = BitSet::new();
            for &vertex in group {
                for &seed in &seeds[vertex] {
                    row.insert(seed);
                }

                for &parent in &parents[vertex] {
                    let parent_component = components.component(parent);
                    if parent_component != component {
                        row.union(&rows[parent_component]);
                    }
                }
            }
            rows.push(row);
        }

        Reachability { components, rows }
    }

    pub(crate) fn reached(&self, vertex: usize) -> &BitSet {
        &self.rows[self.components.component(vertex)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn components_settle_every_parent_before_the_vertices_it_reaches() {
        let parents = vec![vec![1], vec![2], vec![1], vec![3], vec![0, 3]];

        let components = Components::new(&parents);
        let mut cycles = Components::cycles(&parents);

        let mut groups = components.groups().to_vec();
        groups.iter_mut().for_each(|group| group.sort());
        assert_eq!(groups, [vec![1, 2], vec![0], vec![3], vec![4]]);

        cycles.iter_mut().for_each(|cycle| cycle.sort());
        assert_eq!(cycles, [vec![1, 2], vec![3]]);
    }

    #[test]
    fn a_vertex_reaches_its_seeds_and_every_seed_above_it() {
        let parents = vec![vec![], vec![0, 2], vec![1], vec![2], vec![]];
        let seeds = vec![vec![0], vec![], vec![127], vec![3, 64], vec![63]];

        let reachability = Reachability::new(&parents, &seeds);

        let reached: Vec<Vec<usize>> =
            (0..5).map(|vertex| reachability.reached(vertex).ones().collect()).collect();
        assert_eq!(
            reached,
            [
                vec![0],
                vec![0, 127],
                vec![0, 127],
                vec![0, 3, 64, 127],
                vec![63]
            ]
        );
    }
}

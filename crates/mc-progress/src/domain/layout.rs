//! Posición de cada logro en su árbol (`TreeNodePosition`, el algoritmo de
//! Buchheim que usa vanilla). El cliente de 26.3 recibe las coordenadas ya hechas.

/// Un nodo: sus hijos visibles en orden. Los logros sin `display` se saltan (sus
/// hijos cuelgan del abuelo), como en vanilla; el llamante ya los quita.
#[derive(Debug, Clone, Default)]
struct Node {
    parent: Option<usize>,
    previous_sibling: Option<usize>,
    child_index: i32,
    children: Vec<usize>,
    ancestor: usize,
    thread: Option<usize>,
    x: i32,
    y: f32,
    modifier: f32,
    change: f32,
    shift: f32,
}

struct Tree {
    nodes: Vec<Node>,
}

impl Tree {
    #[allow(clippy::too_many_arguments)]
    fn build(&mut self, children_of: &dyn Fn(usize) -> Vec<usize>, item: usize, parent: Option<usize>, previous: Option<usize>, child_index: i32, depth: i32, map: &mut Vec<(usize, usize)>) -> usize {
        let index = self.nodes.len();
        self.nodes.push(Node {
            parent,
            previous_sibling: previous,
            child_index,
            ancestor: index,
            x: depth,
            y: -1.0,
            ..Node::default()
        });
        map.push((index, item));
        let mut last = None;
        for child in children_of(item) {
            let child_index = self.nodes[index].children.len() as i32 + 1;
            let node = self.build(children_of, child, Some(index), last, child_index, depth + 1, map);
            self.nodes[index].children.push(node);
            last = Some(node);
        }
        index
    }

    fn previous_or_thread(&self, node: usize) -> Option<usize> {
        self.nodes[node]
            .thread
            .or_else(|| self.nodes[node].children.first().copied())
    }

    fn next_or_thread(&self, node: usize) -> Option<usize> {
        self.nodes[node]
            .thread
            .or_else(|| self.nodes[node].children.last().copied())
    }

    fn first_walk(&mut self, node: usize) {
        if self.nodes[node].children.is_empty() {
            self.nodes[node].y = match self.nodes[node].previous_sibling {
                Some(previous) => self.nodes[previous].y + 1.0,
                None => 0.0,
            };
            return;
        }
        let mut default_ancestor: Option<usize> = None;
        for child in self.nodes[node].children.clone() {
            self.first_walk(child);
            default_ancestor = Some(self.apportion(child, default_ancestor.unwrap_or(child)));
        }
        self.execute_shifts(node);
        let children = &self.nodes[node].children;
        let midpoint = (self.nodes[children[0]].y + self.nodes[*children.last().unwrap_or(&children[0])].y) / 2.0;
        match self.nodes[node].previous_sibling {
            Some(previous) => {
                self.nodes[node].y = self.nodes[previous].y + 1.0;
                self.nodes[node].modifier = self.nodes[node].y - midpoint;
            }
            None => self.nodes[node].y = midpoint,
        }
    }

    fn second_walk(&mut self, node: usize, mod_sum: f32, depth: i32, mut min: f32) -> f32 {
        self.nodes[node].y += mod_sum;
        self.nodes[node].x = depth;
        if self.nodes[node].y < min {
            min = self.nodes[node].y;
        }
        let modifier = self.nodes[node].modifier;
        for child in self.nodes[node].children.clone() {
            min = self.second_walk(child, mod_sum + modifier, depth + 1, min);
        }
        min
    }

    fn third_walk(&mut self, node: usize, offset: f32) {
        self.nodes[node].y += offset;
        for child in self.nodes[node].children.clone() {
            self.third_walk(child, offset);
        }
    }

    fn execute_shifts(&mut self, node: usize) {
        let mut shift = 0.0;
        let mut change = 0.0;
        for child in self.nodes[node].children.clone().into_iter().rev() {
            self.nodes[child].y += shift;
            self.nodes[child].modifier += shift;
            change += self.nodes[child].change;
            shift += self.nodes[child].shift + change;
        }
    }

    fn apportion(&mut self, node: usize, mut default_ancestor: usize) -> usize {
        let Some(previous) = self.nodes[node].previous_sibling else {
            return default_ancestor;
        };
        let parent = self.nodes[node].parent.unwrap_or(node);
        let mut vir = node;
        let mut vor = node;
        let mut vil = previous;
        let mut vol = self.nodes[parent].children[0];
        let mut sir = self.nodes[node].modifier;
        let mut sor = self.nodes[node].modifier;
        let mut sil = self.nodes[vil].modifier;
        let mut sol = self.nodes[vol].modifier;
        while let (Some(next_vil), Some(next_vir)) = (self.next_or_thread(vil), self.previous_or_thread(vir)) {
            vil = next_vil;
            vir = next_vir;
            vol = self.previous_or_thread(vol).unwrap_or(vol);
            vor = self.next_or_thread(vor).unwrap_or(vor);
            self.nodes[vor].ancestor = node;
            let shift = self.nodes[vil].y + sil - (self.nodes[vir].y + sir) + 1.0;
            if shift > 0.0 {
                let ancestor = self.get_ancestor(vil, node, default_ancestor);
                self.move_subtree(ancestor, node, shift);
                sir += shift;
                sor += shift;
            }
            sil += self.nodes[vil].modifier;
            sir += self.nodes[vir].modifier;
            sol += self.nodes[vol].modifier;
            sor += self.nodes[vor].modifier;
        }
        if self.next_or_thread(vil).is_some() && self.next_or_thread(vor).is_none() {
            self.nodes[vor].thread = self.next_or_thread(vil);
            self.nodes[vor].modifier += sil - sor;
        } else {
            if self.previous_or_thread(vir).is_some() && self.previous_or_thread(vol).is_none() {
                self.nodes[vol].thread = self.previous_or_thread(vir);
                self.nodes[vol].modifier += sir - sol;
            }
            default_ancestor = node;
        }
        default_ancestor
    }

    fn move_subtree(&mut self, left: usize, right: usize, shift: f32) {
        let subtrees = (self.nodes[right].child_index - self.nodes[left].child_index) as f32;
        if subtrees != 0.0 {
            self.nodes[right].change -= shift / subtrees;
            self.nodes[left].change += shift / subtrees;
        }
        self.nodes[right].shift += shift;
        self.nodes[right].y += shift;
        self.nodes[right].modifier += shift;
    }

    fn get_ancestor(&self, node: usize, other: usize, default_ancestor: usize) -> usize {
        let ancestor = self.nodes[node].ancestor;
        let parent = self.nodes[other].parent;
        match parent {
            Some(parent) if self.nodes[parent].children.contains(&ancestor) => ancestor,
            _ => default_ancestor,
        }
    }
}

/// Coloca el árbol que cuelga de `root`. `children_of` da los hijos visibles de cada
/// elemento en orden. Devuelve (elemento, x, y) de cada nodo.
pub fn layout(root: usize, children_of: &dyn Fn(usize) -> Vec<usize>) -> Vec<(usize, f32, f32)> {
    let mut tree = Tree { nodes: Vec::new() };
    let mut map = Vec::new();
    let root_node = tree.build(children_of, root, None, None, 1, 0, &mut map);
    tree.first_walk(root_node);
    let start = tree.nodes[root_node].y;
    let min = tree.second_walk(root_node, 0.0, 0, start);
    if min < 0.0 {
        tree.third_walk(root_node, -min);
    }
    map.into_iter()
        .map(|(node, item)| (item, tree.nodes[node].x as f32, tree.nodes[node].y))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_tree_is_laid_out_like_vanilla() {
        // 0 -> 1, 2 ; 1 -> 3, 4
        let children = |item: usize| match item {
            0 => vec![1, 2],
            1 => vec![3, 4],
            _ => Vec::new(),
        };
        let mut placed = layout(0, &children);
        placed.sort_by_key(|(item, _, _)| *item);
        let at = |item: usize| (placed[item].1, placed[item].2);
        assert_eq!(at(3), (2.0, 0.0));
        assert_eq!(at(4), (2.0, 1.0));
        assert_eq!(at(1), (1.0, 0.5));
        assert_eq!(at(2), (1.0, 1.5));
        assert_eq!(at(0), (0.0, 1.0));
    }
}

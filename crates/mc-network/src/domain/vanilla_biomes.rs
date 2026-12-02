//! Biomas multi-ruido de vanilla 26.3: el clima cuantizado, la lista de parámetros
//! del data pack y el árbol de búsqueda (R-tree) que elige el bioma.
//! Port de `Climate` (Parameter, ParameterPoint, ParameterList, RTree) y del muestreo
//! que hacen `MultiNoiseBiomeSource` y `NoiseRouter.createClimateSampler`.

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

use super::vanilla_worldgen::Router;

/// Hijos por nodo del árbol, el valor de vanilla.
const CHILDREN_PER_NODE: usize = 19;
const PARAMETER_COUNT: usize = 7;

/// `Climate.quantizeCoord`: el valor del clima multiplicado por 10 000, en f32.
pub fn quantize(coord: f32) -> i64 {
    (coord * 10_000.0_f32) as i64
}

/// Un intervalo del espacio de parámetros, cuantizado (punto si min == max).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parameter {
    min: i64,
    max: i64,
}

impl Parameter {
    pub fn point(value: f32) -> Self {
        Self::span(value, value)
    }

    pub fn span(min: f32, max: f32) -> Self {
        assert!(min <= max, "min > max: {min} {max}");
        Self {
            min: quantize(min),
            max: quantize(max),
        }
    }

    /// Distancia de un objetivo al intervalo: 0 si está dentro.
    fn distance(&self, target: i64) -> i64 {
        let above = target - self.max;
        let below = self.min - target;
        if above > 0 {
            above
        } else {
            below.max(0)
        }
    }

    fn span_of(&self, other: Option<&Parameter>) -> Parameter {
        match other {
            None => *self,
            Some(other) => Parameter {
                min: self.min.min(other.min),
                max: self.max.max(other.max),
            },
        }
    }

    fn center(&self) -> i64 {
        (self.min + self.max) / 2
    }

    fn magnitude(&self) -> i64 {
        self.center().abs()
    }

    fn cost(&self) -> i64 {
        self.max - self.min
    }
}

/// El punto objetivo del clima: los seis valores cuantizados del router.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetPoint {
    pub temperature: i64,
    pub humidity: i64,
    pub continentalness: i64,
    pub erosion: i64,
    pub depth: i64,
    pub weirdness: i64,
}

impl TargetPoint {
    fn to_array(self) -> [i64; PARAMETER_COUNT] {
        [
            self.temperature,
            self.humidity,
            self.continentalness,
            self.erosion,
            self.depth,
            self.weirdness,
            0,
        ]
    }
}

/// Un bioma del data pack con su recorte del espacio de parámetros.
/// La séptima dimensión es el desplazamiento, fijado en su valor.
#[derive(Debug, Clone, Copy)]
pub struct ParameterPoint {
    space: [Parameter; PARAMETER_COUNT],
}

/// Nodo del R-tree: hoja con bioma, o subárbol con el recorte de sus hijos.
#[derive(Debug, Clone)]
enum Node {
    Leaf {
        point: ParameterPoint,
        biome: String,
        index: usize,
    },
    SubTree {
        space: [Parameter; PARAMETER_COUNT],
        children: Vec<Node>,
    },
}

impl Node {
    fn space(&self) -> &[Parameter; PARAMETER_COUNT] {
        match self {
            Node::Leaf { point, .. } => &point.space,
            Node::SubTree { space, .. } => space,
        }
    }

    fn index(&self) -> usize {
        match self {
            Node::Leaf { index, .. } => *index,
            Node::SubTree { .. } => usize::MAX,
        }
    }

    /// Distancia del objetivo al recorte del nodo (7 dimensiones, en cuadrados).
    fn distance(&self, target: &[i64; PARAMETER_COUNT]) -> i64 {
        self.space()
            .iter()
            .zip(target)
            .map(|(parameter, value)| {
                let distance = parameter.distance(*value);
                distance * distance
            })
            .sum()
    }

    fn center_in(&self, dimension: usize) -> i64 {
        self.space()[dimension].center()
    }

    /// Búsqueda del subárbol: devuelve el índice de la hoja y su distancia al objetivo.
    /// `candidate` es la mejor hoja encontrada hasta ahora, con su distancia.
    fn search(
        &self,
        target: &[i64; PARAMETER_COUNT],
        candidate: Option<(usize, i64)>,
    ) -> (usize, i64) {
        match self {
            Node::Leaf { index, .. } => (*index, self.distance(target)),
            Node::SubTree { children, .. } => {
                let mut min_distance = candidate.map_or(i64::MAX, |(_, distance)| distance);
                let mut best = candidate;
                for child in children {
                    let child_distance = child.distance(target);
                    if min_distance > child_distance {
                        let (leaf_index, leaf_distance) = match child {
                            // Como vanilla: si la hoja es el propio hijo, se usa la
                            // distancia del hijo; si no, la de la hoja encontrada.
                            Node::Leaf { .. } => (child.index(), child_distance),
                            Node::SubTree { .. } => child.search(target, best),
                        };
                        if min_distance > leaf_distance {
                            min_distance = leaf_distance;
                            best = Some((leaf_index, leaf_distance));
                        }
                    }
                }
                // El árbol nunca está vacío: el primer hijo siempre mejora el máximo.
                best.expect("subárbol sin candidatos")
            }
        }
    }
}

fn sort_nodes(children: &mut [Node], dimension: usize, absolute: bool) {
    children.sort_by(|left, right| {
        for offset in 0..PARAMETER_COUNT {
            let axis = (dimension + offset) % PARAMETER_COUNT;
            let (mut left_center, mut right_center) = (left.center_in(axis), right.center_in(axis));
            if absolute {
                left_center = left_center.abs();
                right_center = right_center.abs();
            }
            match left_center.cmp(&right_center) {
                std::cmp::Ordering::Equal => {}
                other => return other,
            }
        }
        std::cmp::Ordering::Equal
    });
}

/// El reparto en cubetas de vanilla: grupos consecutivos de `expected` hijos.
fn bucket_sizes(total: usize) -> Vec<usize> {
    let expected = {
        let log = ((total as f64) - 0.01).ln() / (CHILDREN_PER_NODE as f64).ln();
        ((CHILDREN_PER_NODE as f64).powf(log.floor()) as usize).max(1)
    };
    let mut sizes = Vec::new();
    let mut remaining = total;
    while remaining > 0 {
        let size = expected.min(remaining);
        sizes.push(size);
        remaining -= size;
    }
    sizes
}

fn build_space(children: &[Node]) -> [Parameter; PARAMETER_COUNT] {
    let mut bounds: [Option<Parameter>; PARAMETER_COUNT] = Default::default();
    for child in children {
        for (dimension, bound) in bounds.iter_mut().enumerate() {
            *bound = Some(child.space()[dimension].span_of(bound.as_ref()));
        }
    }
    bounds.map(|bound| bound.expect("subárbol sin hijos"))
}

fn total_magnitude(node: &Node) -> i64 {
    node.space().iter().map(Parameter::magnitude).sum()
}

fn build_tree(mut children: Vec<Node>) -> Node {
    if children.len() == 1 {
        return children.into_iter().next().expect("un hijo");
    }
    if children.len() <= CHILDREN_PER_NODE {
        children.sort_by_key(total_magnitude);
        let space = build_space(&children);
        return Node::SubTree { space, children };
    }
    let mut min_cost = i64::MAX;
    let mut min_dimension = 0;
    for dimension in 0..PARAMETER_COUNT {
        sort_nodes(&mut children, dimension, false);
        let total_cost: i64 = bucket_sizes(children.len())
            .iter()
            .scan(0, |start, size| {
                let bucket = &children[*start..*start + *size];
                *start += *size;
                Some(build_space(bucket).iter().map(Parameter::cost).sum::<i64>())
            })
            .sum();
        if min_cost > total_cost {
            min_cost = total_cost;
            min_dimension = dimension;
        }
    }
    // Se vuelve a ordenar por la dimensión ganadora y se reparte en cubetas.
    sort_nodes(&mut children, min_dimension, false);
    let sizes = bucket_sizes(children.len());
    let mut buckets: Vec<Vec<Node>> = Vec::with_capacity(sizes.len());
    let mut rest = children.into_iter();
    for size in sizes {
        buckets.push(rest.by_ref().take(size).collect());
    }
    // Como vanilla: los cubetas se ordenan por el centro (absoluto) de su recorte.
    buckets.sort_by(|left, right| {
        let left_space = build_space(left);
        let right_space = build_space(right);
        for offset in 0..PARAMETER_COUNT {
            let axis = (min_dimension + offset) % PARAMETER_COUNT;
            let left_center = left_space[axis].center().abs();
            let right_center = right_space[axis].center().abs();
            match left_center.cmp(&right_center) {
                std::cmp::Ordering::Equal => {}
                other => return other,
            }
        }
        std::cmp::Ordering::Equal
    });
    let children = buckets
        .into_iter()
        .map(|bucket| {
            let node = build_tree(bucket);
            match node {
                Node::SubTree { children, .. } => Node::SubTree {
                    space: build_space(&children),
                    children,
                },
                leaf => leaf,
            }
        })
        .collect();
    Node::SubTree {
        space: [Parameter { min: 0, max: 0 }; PARAMETER_COUNT],
        children,
    }
}
include!("vanilla_biomes/load_to_the_biome_choice_matches.rs");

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

/// La lista de biomas con su árbol de búsqueda. Elige el bioma de un clima dado.
#[derive(Clone)]
pub struct ParameterList {
    /// El árbol es inmutable: las copias (una por generador) lo comparten.
    root: Arc<Node>,
    /// Las hojas por su índice. Antes se buscaban recorriendo el árbol entero (miles de
    /// hojas) dos veces por consulta, y eso era la mitad del tiempo de la superficie.
    by_index: Arc<[Node]>,
    /// La última hoja encontrada, como candidato inicial de la siguiente búsqueda
    /// (en vanilla vive en un ThreadLocal del árbol).
    last_result: RefCell<Option<usize>>,
}

impl ParameterList {
    /// Construye la lista desde el JSON de `biome_parameters` del data pack.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| error.to_string())?;
        let entries = value
            .get("biomes")
            .and_then(serde_json::Value::as_array)
            .ok_or("biome_parameters sin \"biomes\"")?;
        let mut leaves: Vec<Node> = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            let biome = entry
                .get("biome")
                .and_then(serde_json::Value::as_str)
                .ok_or("entrada sin \"biome\"")?
                .to_owned();
            let parameters = entry
                .get("parameters")
                .and_then(serde_json::Value::as_object)
                .ok_or("entrada sin \"parameters\"")?;
            let field = |name: &str| -> Result<Parameter, String> {
                let value = parameters
                    .get(name)
                    .ok_or_else(|| format!("parámetros sin \"{name}\""))?;
                match value {
                    serde_json::Value::Number(number) => {
                        let point = number.as_f64().unwrap_or(0.0) as f32;
                        Ok(Parameter::point(point))
                    }
                    serde_json::Value::Array(pair) => {
                        let min =
                            pair.first()
                                .and_then(serde_json::Value::as_f64)
                                .ok_or("intervalo sin mínimo")? as f32;
                        let max =
                            pair.get(1)
                                .and_then(serde_json::Value::as_f64)
                                .ok_or("intervalo sin máximo")? as f32;
                        Ok(Parameter::span(min, max))
                    }
                    other => Err(format!("parámetro no válido: {other}")),
                }
            };
            let space = [
                field("temperature")?,
                field("humidity")?,
                field("continentalness")?,
                field("erosion")?,
                field("depth")?,
                field("weirdness")?,
                Parameter { min: 0, max: 0 },
            ];
            let offset = quantize(
                parameters
                    .get("offset")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0) as f32,
            );
            let point = ParameterPoint {
                space: [
                    space[0],
                    space[1],
                    space[2],
                    space[3],
                    space[4],
                    space[5],
                    Parameter {
                        min: offset,
                        max: offset,
                    },
                ],
            };
            leaves.push(Node::Leaf {
                point,
                biome,
                index,
            });
        }
        if leaves.is_empty() {
            return Err("la lista de biomas está vacía".to_owned());
        }
        let mut by_index = leaves.clone();
        by_index.sort_by_key(Node::index);
        let root = build_tree(leaves);
        Ok(Self {
            root: Arc::new(root),
            by_index: by_index.into(),
            last_result: RefCell::new(None),
        })
    }

    /// El bioma más cercano al clima objetivo, con el mismo orden que vanilla.
    pub fn find_value(&self, target: &TargetPoint) -> &str {
        let target_array = target.to_array();
        let candidate = self.last_result.borrow().and_then(|index| {
            // La distancia de la hoja candidata es fija: se recalcula igual que vanilla.
            self.leaf(index)
                .map(|leaf| (index, leaf.distance(&target_array)))
        });
        let (leaf_index, _) = self.root.search(&target_array, candidate);
        *self.last_result.borrow_mut() = Some(leaf_index);
        self.leaf(leaf_index)
            .and_then(|leaf| match leaf {
                Node::Leaf { biome, .. } => Some(biome.as_str()),
                Node::SubTree { .. } => None,
            })
            .unwrap_or("minecraft:ocean")
    }
}

impl ParameterList {
    /// La hoja con el índice dado, para el candidato inicial de vanilla.
    fn leaf(&self, index: usize) -> Option<&Node> {
        self.by_index
            .get(index)
            .filter(|leaf| leaf.index() == index)
    }
}

/// El clima de una posición en cuartos de bloque, con el sampler del overworld.
pub struct ClimateSampler {
    world: Arc<Router>,
}

impl ClimateSampler {
    pub fn new(router: Arc<Router>) -> Self {
        Self { world: router }
    }

    /// `Climate.Sampler.sample`: los seis valores del router en la posición del bloque.
    pub fn target_at(&self, x: i32, y: i32, z: i32) -> TargetPoint {
        TargetPoint {
            temperature: quantize(self.world.sample("temperature", x, y, z)),
            humidity: quantize(self.world.sample("vegetation", x, y, z)),
            continentalness: quantize(self.world.sample("continents", x, y, z)),
            erosion: quantize(self.world.sample("erosion", x, y, z)),
            depth: quantize(self.world.sample("depth", x, y, z)),
            weirdness: quantize(self.world.sample("ridges", x, y, z)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La carpeta de datos del juego, o `None` si no hay ninguna configurada.
    fn data_root() -> Option<std::path::PathBuf> {
        crate::adapters::data_pack::game_data_dir()
    }

    const POINTS: [(i32, i32, i32); 24] = [
        (0, 64, 0),
        (63, 70, -127),
        (1000, -30, 2000),
        (-9999, 300, 999),
        (555, 10, -55),
        (1, 200, 1),
        (0, 120, 0),
        (255, -64, 255),
        (5, 5, 5),
        (100, 64, 100),
        (-400, 64, 800),
        (4000, 64, -4000),
        (-12000, 64, 12000),
        (7777, 64, -7777),
        (-100, 64, -100),
        (20000, 64, 20000),
        (-20000, 64, -20000),
        (500, 16, 500),
        (500, 200, 500),
        (-3500, 64, 3500),
        (8000, 64, 8000),
        (-40, 64, -40),
        (16, 64, 16),
        (123456, 64, -123456),
    ];

    // Biomas sacados del servidor vanilla 26.3 (Java 25), semilla 12345.
    const EXPECTED: [&str; 24] = [
        "minecraft:ocean",
        "minecraft:lush_caves",
        "minecraft:snowy_taiga",
        "minecraft:cold_ocean",
        "minecraft:lush_caves",
        "minecraft:ocean",
        "minecraft:ocean",
        "minecraft:deep_dark",
        "minecraft:lush_caves",
        "minecraft:ocean",
        "minecraft:snowy_slopes",
        "minecraft:forest",
        "minecraft:taiga",
        "minecraft:taiga",
        "minecraft:ocean",
        "minecraft:windswept_hills",
        "minecraft:beach",
        "minecraft:lush_caves",
        "minecraft:old_growth_pine_taiga",
        "minecraft:ocean",
        "minecraft:plains",
        "minecraft:ocean",
        "minecraft:ocean",
        "minecraft:savanna",
    ];

    #[test]
    fn the_biome_choice_matches_vanilla() {
        let Some(root) = data_root() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let world = std::sync::Arc::new(
            super::super::vanilla_worldgen::VanillaWorldgen::load(&root, 12_345)
                .expect("no se pudo cargar el generador de vanilla"),
        );
        let router =
            std::sync::Arc::new(Router::build(&world, "overworld").expect("router del overworld"));
        let list = ParameterList::load(&root.join("worldgen/biome_parameters/overworld.json"))
            .expect("lista de biomas");
        let sampler = ClimateSampler::new(router);
        let mut failures = Vec::new();
        for (point, expected) in POINTS.iter().zip(EXPECTED) {
            let target = sampler.target_at(point.0, point.1, point.2);
            let biome = list.find_value(&target);
            if biome != expected {
                failures.push(format!("{point:?}: {biome} contra {expected}"));
            }
        }
        assert!(
            failures.is_empty(),
            "{} desajustes:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
}

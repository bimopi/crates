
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

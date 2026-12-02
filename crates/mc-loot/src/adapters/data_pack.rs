//! Carga de tablas de botín desde la carpeta `data/minecraft` del data pack.
//!
//! Lee `loot_table/**`, `predicate/**` (las condiciones por referencia, como
//! `minecraft:tool/can_silk_touch`) y los tags de objetos y bloques que usan las
//! condiciones. Acepta el formato de 26.3 (`condition` y `modifier`, sueltos o en
//! lista) y el anterior (`conditions` y `functions`, `block_state_property`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Map, Value};

use crate::application::LootTables;
use crate::domain::{
    BlockPredicate, BonusFormula, Condition, EnchantmentPredicate, Entry, EntryKind, IntBound,
    LootPool, LootTable, Modifier, ModifierKind, NumberProvider, StateMatch, ToolPredicate,
};
use crate::domain::{EntityPredicate, EntityTarget, LinearLevel, SmeltingTable};

const NAMESPACE: &str = "minecraft:";
const MAX_DEPTH: usize = 32;

/// Resultado de la carga: las tablas y lo que no se pudo portar.
#[derive(Debug, Default)]
pub struct LoadReport {
    pub tables: LootTables,
    /// Tipos sin portar y cuántas veces aparecen. No impiden cargar la tabla.
    pub unsupported: BTreeMap<String, usize>,
    /// Archivos que no se pudieron leer o interpretar.
    pub errors: Vec<String>,
}

/// Carga todo lo que haya bajo `data_root` (la carpeta `data/minecraft`).
pub fn load(data_root: &Path) -> io::Result<LoadReport> {
    let loot_dir = data_root.join("loot_table");
    if !loot_dir.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("no existe {}", loot_dir.display()),
        ));
    }
    let item_tags = load_tags(&data_root.join("tags/item"))?;
    let block_tags = load_tags(&data_root.join("tags/block"))?;
    let mut predicates = HashMap::new();
    for (id, value) in read_tree(&data_root.join("predicate"))? {
        predicates.insert(id, value);
    }
    let mut parser = Parser {
        item_tags,
        block_tags,
        predicates,
        smelting: load_smelting(&data_root.join("recipe"))?,
        unsupported: BTreeMap::new(),
        inline: Vec::new(),
    };
    let mut tables = HashMap::new();
    let mut errors = Vec::new();
    for (id, value) in read_tree(&loot_dir)? {
        match parser.table(&value, 0) {
            Ok(table) => {
                tables.insert(id, table);
            }
            Err(error) => errors.push(format!("{id}: {error}")),
        }
    }
    for (id, table) in parser.inline.drain(..) {
        tables.insert(id, table);
    }
    Ok(LoadReport {
        tables: LootTables::new(tables),
        unsupported: parser.unsupported,
        errors,
    })
}

/// Interpreta una tabla suelta (para pruebas y para tablas que no vienen de disco).
pub fn parse_table(value: &Value) -> Result<LootTable, String> {
    let mut parser = Parser {
        item_tags: HashMap::new(),
        block_tags: HashMap::new(),
        predicates: HashMap::new(),
        smelting: SmeltingTable::default(),
        unsupported: BTreeMap::new(),
        inline: Vec::new(),
    };
    parser.table(value, 0)
}

/// Lee todos los `.json` bajo `root` y les da el id `minecraft:<ruta sin extensión>`.
fn read_tree(root: &Path) -> io::Result<Vec<(String, Value)>> {
    let mut out = Vec::new();
    if !root.is_dir() {
        return Ok(out);
    }
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for item in fs::read_dir(&dir)? {
            let path = item?.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let Ok(relative) = path
                .with_extension("")
                .strip_prefix(root)
                .map(Path::to_path_buf)
            else {
                continue;
            };
            let id = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            let text = fs::read_to_string(&path)?;
            let value = serde_json::from_str(&text).map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {error}", path.display()),
                )
            })?;
            out.push((format!("{NAMESPACE}{id}"), value));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Recetas `minecraft:smelting` del data pack: ingrediente (un objeto) → resultado.
fn load_smelting(root: &Path) -> io::Result<SmeltingTable> {
    let mut table = HashMap::new();
    for (_, value) in read_tree(root)? {
        if value.get("type").and_then(Value::as_str) != Some("minecraft:smelting") {
            continue;
        }
        let result = value
            .get("result")
            .and_then(|result| result.get("id").or(Some(result)))
            .and_then(Value::as_str);
        let ingredients: Vec<&str> = match value.get("ingredient") {
            Some(Value::String(id)) => vec![id.as_str()],
            Some(Value::Array(ids)) => ids.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        if let Some(result) = result {
            for ingredient in ingredients.into_iter().filter(|id| !id.starts_with('#')) {
                table.insert(qualify(ingredient), qualify(result));
            }
        }
    }
    Ok(std::sync::Arc::new(table))
}

/// Tags ya resueltos (los `#tag` dentro de otros tags se expanden).
fn load_tags(root: &Path) -> io::Result<HashMap<String, HashSet<String>>> {
    let raw: HashMap<String, Vec<String>> = read_tree(root)?
        .into_iter()
        .map(|(id, value)| {
            let values = value
                .get("values")
                .and_then(Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|value| match value {
                            Value::String(id) => Some(id.clone()),
                            Value::Object(map) => {
                                map.get("id").and_then(Value::as_str).map(str::to_owned)
                            }
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            (id, values)
        })
        .collect();
    let mut resolved = HashMap::new();
    for id in raw.keys() {
        let mut out = HashSet::new();
        expand_tag(id, &raw, &mut out, &mut HashSet::new());
        resolved.insert(id.clone(), out);
    }
    Ok(resolved)
}

fn expand_tag(
    id: &str,
    raw: &HashMap<String, Vec<String>>,
    out: &mut HashSet<String>,
    visiting: &mut HashSet<String>,
) {
    if !visiting.insert(id.to_owned()) {
        return;
    }
    for value in raw.get(id).into_iter().flatten() {
        match value.strip_prefix('#') {
            Some(inner) => expand_tag(&qualify(inner), raw, out, visiting),
            None => {
                out.insert(qualify(value));
            }
        }
    }
}

fn qualify(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("{NAMESPACE}{id}")
    }
}

fn short_type(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key)
        .and_then(Value::as_str)
        .map(|kind| kind.strip_prefix(NAMESPACE).unwrap_or(kind).to_owned())
}

struct Parser {
    item_tags: HashMap<String, HashSet<String>>,
    block_tags: HashMap<String, HashSet<String>>,
    predicates: HashMap<String, Value>,
    /// Recetas de horno, para `furnace_smelt`.
    smelting: SmeltingTable,
    unsupported: BTreeMap<String, usize>,
    /// Tablas escritas dentro de una entrada `loot_table`; se registran con un id propio.
    inline: Vec<(String, LootTable)>,
}
impl Parser {

    fn unsupported_condition(&mut self, what: &str) -> Condition {
        self.note(format!("condition:{what}"));
        Condition::Unsupported(what.to_owned())
    }

    fn location_check(&mut self, map: &Map<String, Value>) -> Condition {
        let offset = |key| map.get(key).and_then(Value::as_i64).unwrap_or(0) as i32;
        let offset = (offset("offsetX"), offset("offsetY"), offset("offsetZ"));
        let predicate = map.get("predicate").and_then(Value::as_object);
        let only_block =
            predicate.is_none_or(|predicate| predicate.keys().all(|key| key == "block"));
        if !only_block {
            return self.unsupported_condition("location_check:predicado");
        }
        let block = predicate
            .and_then(|predicate| predicate.get("block"))
            .and_then(Value::as_object)
            .map(|block| self.block_predicate(block.get("blocks"), block.get("state")));
        Condition::LocationCheck { offset, block }
    }

    fn block_predicate(&mut self, blocks: Option<&Value>, state: Option<&Value>) -> BlockPredicate {
        let blocks = blocks.map(|blocks| self.id_set(blocks, Registry::Block));
        let state = state
            .and_then(Value::as_object)
            .map(|state| {
                state
                    .iter()
                    .map(|(key, value)| {
                        let expected = match value {
                            Value::String(text) => StateMatch::Exact(text.clone()),
                            Value::Bool(flag) => StateMatch::Exact(flag.to_string()),
                            Value::Number(number) => StateMatch::Exact(number.to_string()),
                            other => StateMatch::Range(bound(other)),
                        };
                        (key.clone(), expected)
                    })
                    .collect()
            })
            .unwrap_or_default();
        BlockPredicate { blocks, state }
    }

    /// Solo `items` y `predicates.minecraft:enchantments`; cualquier otra clave no se porta.
    fn tool_predicate(&mut self, value: Option<&Value>) -> Option<ToolPredicate> {
        let Some(map) = value.and_then(Value::as_object) else {
            return Some(ToolPredicate::default());
        };
        let mut predicate = ToolPredicate::default();
        for (key, value) in map {
            match key.as_str() {
                "items" => predicate.items = Some(self.id_set(value, Registry::Item)),
                "predicates" => {
                    for (component, value) in value.as_object()? {
                        if component != "minecraft:enchantments" {
                            return None;
                        }
                        for wanted in value.as_array()? {
                            let wanted = wanted.as_object()?;
                            predicate.enchantments.push(EnchantmentPredicate {
                                enchantments: wanted
                                    .get("enchantments")
                                    .map(|names| self.id_set(names, Registry::Enchantment)),
                                levels: wanted.get("levels").map(bound).unwrap_or_default(),
                            });
                        }
                    }
                }
                _ => return None,
            }
        }
        Some(predicate)
    }

    /// Un id, un `#tag` o una lista de ids.
    fn id_set(&mut self, value: &Value, registry: Registry) -> HashSet<String> {
        let mut out = HashSet::new();
        let mut add = |parser: &mut Self, id: &str| match id.strip_prefix('#') {
            Some(tag) => {
                let tag = qualify(tag);
                let tags = match registry {
                    Registry::Item => &parser.item_tags,
                    Registry::Block => &parser.block_tags,
                    Registry::Enchantment => {
                        parser.note(format!("tag de encantamientos:{tag}"));
                        return;
                    }
                };
                match tags.get(&tag) {
                    Some(members) => out.extend(members.iter().cloned()),
                    None => parser.note(format!("tag desconocido:{tag}")),
                }
            }
            None => {
                out.insert(qualify(id));
            }
        };
        match value {
            Value::String(id) => add(self, id),
            Value::Array(ids) => {
                for id in ids.iter().filter_map(Value::as_str) {
                    add(self, id);
                }
            }
            _ => {}
        }
        out
    }

    /// `modifier` (26.3: objeto, lista o referencia) o `functions` (formato anterior).
    fn modifiers(
        &mut self,
        map: &Map<String, Value>,
        depth: usize,
    ) -> Result<Vec<Modifier>, String> {
        match map.get("modifier").or_else(|| map.get("functions")) {
            None => Ok(Vec::new()),
            Some(Value::Array(list)) => list
                .iter()
                .map(|modifier| self.modifier(modifier, depth))
                .collect(),
            Some(other) => Ok(vec![self.modifier(other, depth)?]),
        }
    }

    fn modifier(&mut self, value: &Value, depth: usize) -> Result<Modifier, String> {
        let map = match value {
            Value::Object(map) => map,
            Value::String(id) => {
                self.note(format!("modifier por referencia:{id}"));
                return Ok(Modifier::new(ModifierKind::Passthrough(id.clone())));
            }
            _ => return Err("modificador con forma desconocida".into()),
        };
        let kind = short_type(map, "type")
            .or_else(|| short_type(map, "function"))
            .ok_or("modificador sin `type`")?;
        let kind = match kind.as_str() {
            "set_count" => ModifierKind::SetCount {
                count: self.number(map.get("count").ok_or("`set_count` sin `count`")?)?,
                add: map.get("add").and_then(Value::as_bool).unwrap_or(false),
            },
            "apply_bonus" => {
                let parameters = map.get("parameters");
                let parameter = |key| parameters.and_then(|p| p.get(key)).and_then(Value::as_f64);
                let formula = match short_type(map, "formula").as_deref() {
                    Some("ore_drops") => BonusFormula::OreDrops,
                    Some("uniform_bonus_count") => BonusFormula::UniformBonusCount {
                        bonus_multiplier: parameter("bonusMultiplier").unwrap_or(1.0) as i32,
                    },
                    Some("binomial_with_bonus_count") => BonusFormula::BinomialWithBonusCount {
                        extra: parameter("extra").unwrap_or(0.0) as i32,
                        probability: parameter("probability").unwrap_or(0.0) as f32,
                    },
                    other => return Err(format!("fórmula desconocida: {other:?}")),
                };
                ModifierKind::ApplyBonus {
                    enchantment: map
                        .get("enchantment")
                        .and_then(Value::as_str)
                        .map(qualify)
                        .ok_or("`apply_bonus` sin `enchantment`")?,
                    formula,
                }
            }
            "explosion_decay" => ModifierKind::ExplosionDecay,
            "enchanted_count_increase" => ModifierKind::EnchantedCountIncrease {
                enchantment: map
                    .get("enchantment")
                    .and_then(Value::as_str)
                    .map(qualify)
                    .ok_or("`enchanted_count_increase` sin `enchantment`")?,
                count: self.number(
                    map.get("count")
                        .ok_or("`enchanted_count_increase` sin `count`")?,
                )?,
                limit: map.get("limit").and_then(Value::as_i64).unwrap_or(0) as i32,
            },
            "furnace_smelt" => ModifierKind::FurnaceSmelt(self.smelting.clone()),
            "limit_count" => {
                ModifierKind::LimitCount(map.get("limit").map(bound).unwrap_or_default())
            }
            other => {
                self.note(format!("modifier:{other}"));
                ModifierKind::Passthrough(other.to_owned())
            }
        };
        Ok(Modifier {
            condition: self.conditions(map, depth)?,
            kind,
        })
    }

    fn number(&mut self, value: &Value) -> Result<NumberProvider, String> {
        match value {
            Value::Number(number) => Ok(NumberProvider::Constant(
                number.as_f64().unwrap_or(0.0) as f32
            )),
            Value::Object(map) => {
                let kind = short_type(map, "type");
                let field = |parser: &mut Self, key: &str| -> Result<Box<NumberProvider>, String> {
                    parser
                        .number(map.get(key).ok_or_else(|| format!("número sin `{key}`"))?)
                        .map(Box::new)
                };
                match kind.as_deref() {
                    Some("constant") => field(self, "value").map(|value| *value),
                    Some("uniform") | None if map.contains_key("min") => {
                        Ok(NumberProvider::Uniform {
                            min: field(self, "min")?,
                            max: field(self, "max")?,
                        })
                    }
                    Some("binomial") => Ok(NumberProvider::Binomial {
                        n: field(self, "n")?,
                        p: field(self, "p")?,
                    }),
                    other => {
                        self.note(format!("number:{}", other.unwrap_or("?")));
                        Ok(NumberProvider::Constant(0.0))
                    }
                }
            }
            _ => Err("número con forma desconocida".into()),
        }
    }
}
include!("data_pack/note_to_bound.rs");

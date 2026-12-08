//! Ciudades del End (`end_city`): ensamblado de piezas `EndCityPieces`, cofres con
//! botín `end_city_treasure`, shulkers de guardia y barco con Élitros.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use super::super::block_coord::BlockCoord;
use super::super::dimensions::{end_islands, noise_gen};
use super::blocks::BlockRegistry;
use super::random::{BitRandom, LegacyRandom};
use super::region::Region;
use super::template::{self, Nbt, Rotation};

const SPACING: i32 = 20;
const SEPARATION: i32 = 11;
const SALT: i32 = 10_387_313;
const MAX_GEN_DEPTH: i32 = 8;

const TOWER_BRIDGES: [(Rotation, (i32, i32, i32)); 4] = [
    (Rotation::None, (1, -1, 0)),
    (Rotation::Clockwise90, (6, -1, 1)),
    (Rotation::CounterClockwise90, (0, -1, 5)),
    (Rotation::Clockwise180, (5, -1, 6)),
];
const FAT_TOWER_BRIDGES: [(Rotation, (i32, i32, i32)); 4] = [
    (Rotation::None, (4, -1, 0)),
    (Rotation::Clockwise90, (12, -1, 4)),
    (Rotation::CounterClockwise90, (0, -1, 8)),
    (Rotation::Clockwise180, (8, -1, 12)),
];

#[derive(Debug, Clone)]
struct CityTemplate {
    size: (i32, i32, i32),
    /// `(posición local, estado, nombre de bloque en paleta)`
    blocks: Vec<((i32, i32, i32), i32)>,
    /// Marcadores de `structure_block`: `(posición local, metadata)`
    markers: Vec<((i32, i32, i32), String)>,
}

type TemplateMap = HashMap<&'static str, Arc<CityTemplate>>;
static TEMPLATE_CACHE: Mutex<Vec<(PathBuf, Arc<TemplateMap>)>> = Mutex::new(Vec::new());

const PIECE_NAMES: [&str; 20] = [
    "base_floor",
    "base_roof",
    "bridge_end",
    "bridge_gentle_stairs",
    "bridge_piece",
    "bridge_steep_stairs",
    "fat_tower_base",
    "fat_tower_middle",
    "fat_tower_top",
    "second_floor_1",
    "second_floor_2",
    "second_roof",
    "ship",
    "third_floor_1",
    "third_floor_2",
    "third_roof",
    "tower_base",
    "tower_floor",
    "tower_piece",
    "tower_top",
];

fn load_template(data_root: &Path, name: &str, registry: &BlockRegistry) -> Option<CityTemplate> {
    let path = data_root
        .join("structure")
        .join("end_city")
        .join(format!("{name}.nbt"));
    let compressed = std::fs::read(&path).ok()?;
    let mut raw = Vec::new();
    flate2::read::GzDecoder::new(compressed.as_slice())
        .read_to_end(&mut raw)
        .ok()?;
    let root = template::parse_nbt(&raw).ok()?;
    let size_list: Vec<i64> = match root {
        Nbt::Compound(ref map) => map
            .get("size")
            .map(|n| match n {
                Nbt::List(items) => items
                    .iter()
                    .filter_map(|v| match v {
                        Nbt::Int(i) => Some(*i),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            })
            .unwrap_or_default(),
        _ => return None,
    };
    let size = match size_list[..] {
        [x, y, z] => (x as i32, y as i32, z as i32),
        _ => (0, 0, 0),
    };
    fn nbt_get<'a>(nbt: &'a Nbt, key: &str) -> Option<&'a Nbt> {
        match nbt {
            Nbt::Compound(map) => map.get(key),
            _ => None,
        }
    }
    fn nbt_str(nbt: &Nbt) -> Option<&str> {
        match nbt {
            Nbt::String(s) => Some(s.as_str()),
            _ => None,
        }
    }
    fn nbt_int(nbt: &Nbt) -> Option<i64> {
        match nbt {
            Nbt::Int(i) => Some(*i),
            _ => None,
        }
    }
    fn nbt_list(nbt: &Nbt) -> &[Nbt] {
        match nbt {
            Nbt::List(items) => items.as_slice(),
            _ => &[],
        }
    }
    #[derive(Clone)]
    enum PalEntry {
        Block(i32),
        StructureBlock,
        Void,
    }
    let palette: Vec<PalEntry> = nbt_get(&root, "palette")
        .map(nbt_list)
        .unwrap_or(&[])
        .iter()
        .map(|entry| {
            let Some(name) = nbt_get(entry, "id")
                .or_else(|| nbt_get(entry, "Name"))
                .and_then(nbt_str)
            else {
                return PalEntry::Void;
            };
            if name == "minecraft:structure_void" {
                return PalEntry::Void;
            }
            if name == "minecraft:structure_block" {
                return PalEntry::StructureBlock;
            }
            let props: Vec<(String, String)> = match nbt_get(entry, "properties")
                .or_else(|| nbt_get(entry, "Properties"))
            {
                Some(Nbt::Compound(map)) => map
                    .iter()
                    .filter_map(|(k, v)| nbt_str(v).map(|s| (k.clone(), s.to_owned())))
                    .collect(),
                _ => Vec::new(),
            };
            registry
                .state_with(name, &props)
                .map_or(PalEntry::Void, PalEntry::Block)
        })
        .collect();

    let mut blocks = Vec::new();
    let mut markers = Vec::new();
    for block in nbt_get(&root, "blocks").map(nbt_list).unwrap_or(&[]) {
        let pos: Vec<i64> = nbt_get(block, "pos")
            .map(nbt_list)
            .unwrap_or(&[])
            .iter()
            .filter_map(nbt_int)
            .collect();
        let Some(state_idx) = nbt_get(block, "state").and_then(nbt_int) else {
            continue;
        };
        let &[x, y, z] = &pos[..] else {
            continue;
        };
        let local = (x as i32, y as i32, z as i32);
        match palette.get(state_idx as usize) {
            Some(PalEntry::Block(state)) => blocks.push((local, *state)),
            Some(PalEntry::StructureBlock) => {
                if let Some(meta) = nbt_get(block, "nbt")
                    .and_then(|n| nbt_get(n, "metadata"))
                    .and_then(nbt_str)
                {
                    if !meta.is_empty() {
                        markers.push((local, meta.to_owned()));
                    }
                }
            }
            _ => {}
        }
    }
    Some(CityTemplate {
        size,
        blocks,
        markers,
    })
}

fn templates_for(data_root: &Path, registry: &BlockRegistry) -> Option<Arc<TemplateMap>> {
    let mut cache = TEMPLATE_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some((_, existing)) = cache.iter().find(|(p, _)| p == data_root) {
        return Some(Arc::clone(existing));
    }
    let mut map = HashMap::new();
    for &name in &PIECE_NAMES {
        let tpl = load_template(data_root, name, registry)?;
        map.insert(name, Arc::new(tpl));
    }
    let arc = Arc::new(map);
    cache.push((data_root.to_path_buf(), Arc::clone(&arc)));
    Some(arc)
}

#[derive(Debug, Clone, Copy)]
struct BBox {
    min_x: i32,
    min_y: i32,
    min_z: i32,
    max_x: i32,
    max_y: i32,
    max_z: i32,
}

impl BBox {
    fn from_template(pos: (i32, i32, i32), size: (i32, i32, i32), rot: Rotation) -> Self {
        let end = rot.apply((size.0 - 1, size.1 - 1, size.2 - 1));
        Self {
            min_x: pos.0 + end.0.min(0),
            min_y: pos.1,
            min_z: pos.2 + end.2.min(0),
            max_x: pos.0 + end.0.max(0),
            max_y: pos.1 + (size.1 - 1).max(0),
            max_z: pos.2 + end.2.max(0),
        }
    }

    fn moved(self, d: (i32, i32, i32)) -> Self {
        Self {
            min_x: self.min_x + d.0,
            min_y: self.min_y + d.1,
            min_z: self.min_z + d.2,
            max_x: self.max_x + d.0,
            max_y: self.max_y + d.1,
            max_z: self.max_z + d.2,
        }
    }

    fn intersects(&self, other: &Self) -> bool {
        self.max_x >= other.min_x
            && self.min_x <= other.max_x
            && self.max_y >= other.min_y
            && self.min_y <= other.max_y
            && self.max_z >= other.min_z
            && self.min_z <= other.max_z
    }
}

#[derive(Clone)]
struct Draft {
    name: &'static str,
    template: Arc<CityTemplate>,
    position: (i32, i32, i32),
    rotation: Rotation,
    overwrite: bool,
    depth: i32,
    bbox: BBox,
}

#[derive(Clone, Copy)]
enum Section {
    HouseTower,
    Tower,
    TowerBridge,
    FatTower,
}

fn rotate_clock90(rot: Rotation, times: usize) -> Rotation {
    let idx = match rot {
        Rotation::None => 0,
        Rotation::Clockwise90 => 1,
        Rotation::Clockwise180 => 2,
        Rotation::CounterClockwise90 => 3,
    };
    Rotation::ALL[(idx + times) & 3]
}

fn combine_rot(base: Rotation, add: Rotation) -> Rotation {
    let steps = match add {
        Rotation::None => 0,
        Rotation::Clockwise90 => 1,
        Rotation::Clockwise180 => 2,
        Rotation::CounterClockwise90 => 3,
    };
    rotate_clock90(base, steps)
}

fn rotate_facing(facing: &str, rot: Rotation) -> &'static str {
    let dirs = ["north", "east", "south", "west"];
    let Some(pos) = dirs.iter().position(|&d| d == facing) else {
        return match facing {
            "up" => "up",
            "down" => "down",
            _ => "north",
        };
    };
    let steps = match rot {
        Rotation::None => 0,
        Rotation::Clockwise90 => 1,
        Rotation::Clockwise180 => 2,
        Rotation::CounterClockwise90 => 3,
    };
    dirs[(pos + steps) & 3]
}

fn rotate_state(registry: &BlockRegistry, state: i32, rot: Rotation) -> i32 {
    if rot == Rotation::None {
        return state;
    }
    let mut out = state;
    if let Some(facing) = registry.property(out, "facing") {
        let next_facing = rotate_facing(facing, rot);
        if let Some(next) = registry.with_property(out, "facing", next_facing) {
            out = next;
        }
    }
    if let Some(axis) = registry.property(out, "axis") {
        let next_axis = match (axis, rot) {
            ("x", Rotation::Clockwise90 | Rotation::CounterClockwise90) => "z",
            ("z", Rotation::Clockwise90 | Rotation::CounterClockwise90) => "x",
            _ => axis,
        };
        if let Some(next) = registry.with_property(out, "axis", next_axis) {
            out = next;
        }
    }
    out
}

struct Assembly<'a> {
    templates: &'a TemplateMap,
    random: &'a mut LegacyRandom,
    ship: bool,
}

impl<'a> Assembly<'a> {
    fn int(&mut self, bound: i32) -> i32 {
        self.random.next_int_bounded(bound)
    }

    fn draft(
        &self,
        name: &'static str,
        position: (i32, i32, i32),
        rotation: Rotation,
        overwrite: bool,
    ) -> Option<Draft> {
        let template = self.templates.get(name)?.clone();
        let bbox = BBox::from_template(position, template.size, rotation);
        Some(Draft {
            name,
            template,
            position,
            rotation,
            overwrite,
            depth: 0,
            bbox,
        })
    }

    fn add(
        &self,
        parent: &Draft,
        offset: (i32, i32, i32),
        name: &'static str,
        rotation: Rotation,
        overwrite: bool,
    ) -> Option<Draft> {
        let mut child = self.draft(name, parent.position, rotation, overwrite)?;
        let d = parent.rotation.apply(offset);
        child.position = (
            child.position.0 + d.0,
            child.position.1 + d.1,
            child.position.2 + d.2,
        );
        child.bbox = child.bbox.moved(d);
        Some(child)
    }

    fn push(
        &self,
        pieces: &mut Vec<Draft>,
        parent: &Draft,
        offset: (i32, i32, i32),
        name: &'static str,
        rotation: Rotation,
        overwrite: bool,
    ) -> Option<Draft> {
        let child = self.add(parent, offset, name, rotation, overwrite)?;
        pieces.push(child.clone());
        Some(child)
    }

    fn children(
        &mut self,
        section: Section,
        depth: i32,
        parent: &Draft,
        offset: (i32, i32, i32),
        pieces: &mut Vec<Draft>,
    ) -> Option<bool> {
        if depth > MAX_GEN_DEPTH {
            return Some(false);
        }
        let mut children = Vec::new();
        if self.generate(section, depth, parent, offset, &mut children)? {
            let tag = self.random.next_int();
            let mut collision = false;
            for child in &mut children {
                child.depth = tag;
                if let Some(other) = pieces.iter().find(|p| p.bbox.intersects(&child.bbox)) {
                    if other.depth != parent.depth {
                        collision = true;
                        break;
                    }
                }
            }
            if !collision {
                pieces.extend(children);
                return Some(true);
            }
        }
        Some(false)
    }

    fn generate(
        &mut self,
        section: Section,
        depth: i32,
        parent: &Draft,
        offset: (i32, i32, i32),
        pieces: &mut Vec<Draft>,
    ) -> Option<bool> {
        let rotation = parent.rotation;
        match section {
            Section::HouseTower => {
                if depth > MAX_GEN_DEPTH {
                    return Some(false);
                }
                let mut last =
                    self.push(pieces, parent, offset, "base_floor", rotation, true)?;
                match self.int(3) {
                    0 => {
                        self.push(pieces, &last, (-1, 4, -1), "base_roof", rotation, true)?;
                    }
                    1 => {
                        last = self.push(
                            pieces,
                            &last,
                            (-1, 0, -1),
                            "second_floor_2",
                            rotation,
                            false,
                        )?;
                        last = self.push(
                            pieces,
                            &last,
                            (-1, 8, -1),
                            "second_roof",
                            rotation,
                            false,
                        )?;
                        self.children(Section::Tower, depth + 1, &last, (0, 0, 0), pieces)?;
                    }
                    _ => {
                        last = self.push(
                            pieces,
                            &last,
                            (-1, 0, -1),
                            "second_floor_2",
                            rotation,
                            false,
                        )?;
                        last = self.push(
                            pieces,
                            &last,
                            (-1, 4, -1),
                            "third_floor_2",
                            rotation,
                            false,
                        )?;
                        last = self.push(
                            pieces,
                            &last,
                            (-1, 8, -1),
                            "third_roof",
                            rotation,
                            true,
                        )?;
                        self.children(Section::Tower, depth + 1, &last, (0, 0, 0), pieces)?;
                    }
                }
                Some(true)
            }
            Section::Tower => {
                let x = 3 + self.int(2);
                let z = 3 + self.int(2);
                let mut last =
                    self.push(pieces, parent, (x, -3, z), "tower_base", rotation, true)?;
                last = self.push(pieces, &last, (0, 7, 0), "tower_piece", rotation, true)?;
                let mut bridge = (self.int(3) == 0).then(|| last.clone());
                let height = 1 + self.int(3);
                for i in 0..height {
                    last =
                        self.push(pieces, &last, (0, 4, 0), "tower_piece", rotation, true)?;
                    if i < height - 1 && self.random.next_bool() {
                        bridge = Some(last.clone());
                    }
                }
                if let Some(bridge) = bridge {
                    for (turn, off) in TOWER_BRIDGES {
                        if self.random.next_bool() {
                            let start = self.push(
                                pieces,
                                &bridge,
                                off,
                                "bridge_end",
                                combine_rot(rotation, turn),
                                true,
                            )?;
                            self.children(
                                Section::TowerBridge,
                                depth + 1,
                                &start,
                                (0, 0, 0),
                                pieces,
                            )?;
                        }
                    }
                } else if depth != 7 {
                    return self.children(Section::FatTower, depth + 1, &last, (0, 0, 0), pieces);
                }
                self.push(pieces, &last, (-1, 4, -1), "tower_top", rotation, true)?;
                Some(true)
            }
            Section::TowerBridge => {
                let length = self.int(4) + 1;
                let mut last =
                    self.push(pieces, parent, (0, 0, -4), "bridge_piece", rotation, true)?;
                if let Some(first) = pieces.last_mut() {
                    first.depth = -1;
                }
                last.depth = -1;
                let mut next_y = 0;
                for _ in 0..length {
                    if self.random.next_bool() {
                        last = self.push(
                            pieces,
                            &last,
                            (0, next_y, -4),
                            "bridge_piece",
                            rotation,
                            true,
                        )?;
                        next_y = 0;
                    } else {
                        last = if self.random.next_bool() {
                            self.push(
                                pieces,
                                &last,
                                (0, next_y, -4),
                                "bridge_steep_stairs",
                                rotation,
                                true,
                            )?
                        } else {
                            self.push(
                                pieces,
                                &last,
                                (0, next_y, -8),
                                "bridge_gentle_stairs",
                                rotation,
                                true,
                            )?
                        };
                        next_y = 4;
                    }
                }
                if !self.ship && self.int((10 - depth).max(1)) == 0 {
                    let x = -8 + self.int(8);
                    let z = -70 + self.int(10);
                    self.push(pieces, &last, (x, next_y, z), "ship", rotation, true)?;
                    self.ship = true;
                } else if !self.children(
                    Section::HouseTower,
                    depth + 1,
                    &last,
                    (-3, next_y + 1, -11),
                    pieces,
                )? {
                    return Some(false);
                }
                self.push(
                    pieces,
                    &last,
                    (4, next_y, 0),
                    "bridge_end",
                    combine_rot(rotation, Rotation::Clockwise180),
                    true,
                )?;
                if let Some(end) = pieces.last_mut() {
                    end.depth = -1;
                }
                Some(true)
            }
            Section::FatTower => {
                let mut last = self.push(
                    pieces,
                    parent,
                    (-3, 4, -3),
                    "fat_tower_base",
                    rotation,
                    true,
                )?;
                last = self.push(
                    pieces,
                    &last,
                    (0, 4, 0),
                    "fat_tower_middle",
                    rotation,
                    true,
                )?;
                let mut i = 0;
                while i < 2 && self.int(3) != 0 {
                    last = self.push(
                        pieces,
                        &last,
                        (0, 8, 0),
                        "fat_tower_middle",
                        rotation,
                        true,
                    )?;
                    for (turn, off) in FAT_TOWER_BRIDGES {
                        if self.random.next_bool() {
                            let start = self.push(
                                pieces,
                                &last,
                                off,
                                "bridge_end",
                                combine_rot(rotation, turn),
                                true,
                            )?;
                            self.children(
                                Section::TowerBridge,
                                depth + 1,
                                &start,
                                (0, 0, 0),
                                pieces,
                            )?;
                        }
                    }
                    i += 1;
                }
                self.push(pieces, &last, (-2, 8, -2), "fat_tower_top", rotation, true)?;
                Some(true)
            }
        }
    }
}

fn assemble_pieces(
    templates: &TemplateMap,
    origin: (i32, i32, i32),
    rotation: Rotation,
    random: &mut LegacyRandom,
) -> Option<Vec<Draft>> {
    let mut a = Assembly {
        templates,
        random,
        ship: false,
    };
    let mut pieces = Vec::new();
    let mut last = a.draft("base_floor", origin, rotation, true)?;
    pieces.push(last.clone());
    last = a.push(
        &mut pieces,
        &last,
        (-1, 0, -1),
        "second_floor_1",
        rotation,
        false,
    )?;
    last = a.push(
        &mut pieces,
        &last,
        (-1, 4, -1),
        "third_floor_1",
        rotation,
        false,
    )?;
    last = a.push(
        &mut pieces,
        &last,
        (-1, 8, -1),
        "third_roof",
        rotation,
        true,
    )?;
    a.children(Section::Tower, 1, &last, (0, 0, 0), &mut pieces)?;
    Some(pieces)
}

#[derive(Clone)]
struct BuiltEndCity {
    /// Por chunk: bloques ya rotados y listos para escribir en `Region`.
    by_chunk: HashMap<(i32, i32), Vec<(BlockCoord, i32)>>,
    chests: Vec<(BlockCoord, i64)>,
    sentries: Vec<BlockCoord>,
    elytra_frames: Vec<(BlockCoord, u8)>,
}

type CityCacheKey = (PathBuf, i64, i32, i32);
static CITY_CACHE: LazyLock<Mutex<HashMap<CityCacheKey, Option<Arc<BuiltEndCity>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn region_seed(seed: i64, rx: i32, rz: i32) -> LegacyRandom {
    let raw = i64::from(rx)
        .wrapping_mul(341_873_128_712)
        .wrapping_add(i64::from(rz).wrapping_mul(132_897_987_541))
        .wrapping_add(seed)
        .wrapping_add(i64::from(SALT));
    LegacyRandom::new(raw)
}

fn potential_chunk(seed: i64, rx: i32, rz: i32) -> (i32, i32) {
    let mut rng = region_seed(seed, rx, rz);
    let limit = SPACING - SEPARATION;
    let sx = (rng.next_int_bounded(limit) + rng.next_int_bounded(limit)) / 2;
    let sz = (rng.next_int_bounded(limit) + rng.next_int_bounded(limit)) / 2;
    (rx * SPACING + sx, rz * SPACING + sz)
}

fn build_city_for_region(
    data_root: &Path,
    seed: i64,
    rx: i32,
    rz: i32,
    registry: &BlockRegistry,
) -> Option<Arc<BuiltEndCity>> {
    let key = (data_root.to_path_buf(), seed, rx, rz);
    {
        let cache = CITY_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = cache.get(&key) {
            return entry.clone();
        }
    }
    let built = build_city_uncached(data_root, seed, rx, rz, registry).map(Arc::new);
    CITY_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, built.clone());
    built
}

fn build_city_uncached(
    data_root: &Path,
    seed: i64,
    rx: i32,
    rz: i32,
    registry: &BlockRegistry,
) -> Option<BuiltEndCity> {
    let (chunk_x, chunk_z) = potential_chunk(seed, rx, rz);
    let (x, z) = (chunk_x * 16 + 7, chunk_z * 16 + 7);
    if (i64::from(x) * i64::from(x) + i64::from(z) * i64::from(z)) <= 4096 {
        return None;
    }
    let islands = end_islands::EndIslands::new(seed);
    let fast_biome = end_islands::end_biome(x, 64, z, |bx, _, bz| islands.sample(bx, bz));
    if fast_biome != "minecraft:end_highlands" {
        return None;
    }
    // `ChunkGenerator.createStructures`: `WorldgenRandom` `setLargeFeatureSeed` con LCG en EndCity.
    let mut rng = {
        let mut r = LegacyRandom::new(seed);
        let xs = r.next_long();
        let zs = r.next_long();
        LegacyRandom::new(
            (i64::from(chunk_x).wrapping_mul(xs))
                ^ (i64::from(chunk_z).wrapping_mul(zs))
                ^ seed,
        )
    };
    let rotation = Rotation::ALL[rng.next_int_bounded(4) as usize];
    let (sx, sz) = match rotation {
        Rotation::None => (5, 5),
        Rotation::Clockwise90 => (-5, 5),
        Rotation::Clockwise180 => (-5, -5),
        Rotation::CounterClockwise90 => (5, -5),
    };
    let mut min_y = i32::MAX;
    for (cx, cz) in [(x, z), (x + sx, z), (x, z + sz), (x + sx, z + sz)] {
        let (h, b) = noise_gen::end_column_surface(data_root, seed, cx, cz)?;
        if cx == x && cz == z && b != "minecraft:end_highlands" {
            return None;
        }
        min_y = min_y.min(h);
    }
    if min_y < 60 {
        return None;
    }
    let templates = templates_for(data_root, registry)?;
    let pieces = assemble_pieces(&templates, (x, min_y, z), rotation, &mut rng)?;
    let mut by_chunk: HashMap<(i32, i32), Vec<(BlockCoord, i32)>> = HashMap::new();
    let mut chests = Vec::new();
    let mut sentries = Vec::new();
    let mut elytra_frames = Vec::new();

    for draft in pieces {
        for &(local, raw_state) in &draft.template.blocks {
            if !draft.overwrite && raw_state == 0 {
                continue;
            }
            let rot = draft.rotation.apply(local);
            let pos = BlockCoord::new(
                draft.position.0 + rot.0,
                draft.position.1 + rot.1,
                draft.position.2 + rot.2,
            );
            let state = rotate_state(registry, raw_state, draft.rotation);
            by_chunk
                .entry((pos.x.div_euclid(16), pos.z.div_euclid(16)))
                .or_default()
                .push((pos, state));
        }
        for (local, marker) in &draft.template.markers {
            let rot = draft.rotation.apply(*local);
            let pos = BlockCoord::new(
                draft.position.0 + rot.0,
                draft.position.1 + rot.1,
                draft.position.2 + rot.2,
            );
            if marker.starts_with("Sentry") {
                sentries.push(pos);
            } else if marker.starts_with("Chest") {
                let chest_pos = pos.offset((0, -1, 0));
                let loot_seed = i64::from(chest_pos.x)
                    .wrapping_mul(341_873_128_712)
                    .wrapping_add(i64::from(chest_pos.z).wrapping_mul(132_897_987_541))
                    ^ seed
                    ^ i64::from(chest_pos.y);
                chests.push((chest_pos, loot_seed));
            } else if marker.starts_with("Elytra") {
                // South rotated: 2=North, 3=South, 4=West, 5=East
                let face = match draft.rotation {
                    Rotation::None => 3,
                    Rotation::Clockwise90 => 4,
                    Rotation::Clockwise180 => 2,
                    Rotation::CounterClockwise90 => 5,
                };
                elytra_frames.push((pos, face));
            }
        }
        let _ = draft.name;
    }

    Some(BuiltEndCity {
        by_chunk,
        chests,
        sentries,
        elytra_frames,
    })
}

/// Coloca en el chunk central de `region` cualquier pieza de `end_city` que le toque.
pub fn decorate_end_cities(
    data_root: &Path,
    seed: i64,
    registry: &BlockRegistry,
    region: &mut Region<'_>,
) {
    let center = region.center();
    let rx0 = center.0.div_euclid(SPACING);
    let rz0 = center.1.div_euclid(SPACING);
    for drz in -1..=1 {
        for drx in -1..=1 {
            let rx = rx0 + drx;
            let rz = rz0 + drz;
            let pot = potential_chunk(seed, rx, rz);
            if (pot.0 - center.0).abs() > 10 || (pot.1 - center.1).abs() > 10 {
                continue;
            }
            let Some(city) = build_city_for_region(data_root, seed, rx, rz, registry) else {
                continue;
            };
            if let Some(blocks) = city.by_chunk.get(&center) {
                for &(pos, state) in blocks {
                    region.set(pos.x, pos.y, pos.z, state);
                }
            }
            for &(pos, loot_seed) in &city.chests {
                if (pos.x.div_euclid(16), pos.z.div_euclid(16)) == center {
                    region.loot_chests.push((
                        pos,
                        "minecraft:chests/end_city_treasure",
                        loot_seed,
                    ));
                }
            }
            for &pos in &city.sentries {
                if (pos.x.div_euclid(16), pos.z.div_euclid(16)) == center {
                    region.sentry_shulkers.push(pos);
                }
            }
            for &(pos, face) in &city.elytra_frames {
                if (pos.x.div_euclid(16), pos.z.div_euclid(16)) == center {
                    region.elytra_frames.push((pos, face));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_end_city_templates_and_assembles_ship_with_markers() {
        let Some(root) = super::super::tests::data_root() else {
            return;
        };
        let Some(registry) = super::super::blocks::tests::registry() else {
            return;
        };
        let map = templates_for(&root, &registry).expect("end_city templates");
        let ship = map.get("ship").expect("ship");
        assert!(ship.markers.iter().any(|(_, m)| m.starts_with("Elytra")));
        assert!(ship.markers.iter().any(|(_, m)| m.starts_with("Chest")));
        assert!(ship.markers.iter().any(|(_, m)| m.starts_with("Sentry")));
        let mut rng = LegacyRandom::new(12345);
        let pieces = assemble_pieces(&map, (1000, 64, 1000), Rotation::Clockwise90, &mut rng)
            .expect("assemble end_city");
        assert!(pieces.len() >= 4, "pieces={}", pieces.len());
    }
}

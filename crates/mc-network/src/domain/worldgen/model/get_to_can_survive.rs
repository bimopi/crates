
impl Ctx<'_, '_> {
    pub fn get(&self, x: i32, y: i32, z: i32) -> i32 {
        self.region.get(x, y, z)
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, state: i32) -> bool {
        self.region.set(x, y, z, state)
    }

    pub fn is_air(&self, state: i32) -> bool {
        super::super::heightmap::is_air(state)
    }

    /// `BlockState.isSolid()` aproximado con el tag `blocks_motion` (sin fluidos).
    pub fn is_solid(&self, state: i32) -> bool {
        super::super::heightmap::blocks_motion(state)
    }

    /// `canBeReplaced`: el aire, los fluidos y lo del tag `replaceable`.
    pub fn is_replaceable(&self, state: i32) -> bool {
        self.is_air(state)
            || self.blocks.in_tag(state, "minecraft:replaceable")
            || self.is_fluid(state)
    }

    pub fn is_fluid(&self, state: i32) -> bool {
        self.blocks.is(state, "minecraft:water") || self.blocks.is(state, "minecraft:lava")
    }

    /// ¿Es agua (fuente o no) o un bloque anegado?
    pub fn is_water(&self, state: i32) -> bool {
        self.blocks.is(state, "minecraft:water")
            || self.blocks.property(state, "waterlogged") == Some("true")
            || [
                "minecraft:kelp",
                "minecraft:kelp_plant",
                "minecraft:seagrass",
                "minecraft:tall_seagrass",
                "minecraft:bubble_column",
            ]
            .iter()
            .any(|name| self.blocks.is(state, name))
    }

    /// ¿Es agua de fuente? (`isSourceOfType(Fluids.WATER)`).
    pub fn is_water_source(&self, state: i32) -> bool {
        (self.blocks.is(state, "minecraft:water")
            && self.blocks.property(state, "level") == Some("0"))
            || self.blocks.property(state, "waterlogged") == Some("true")
    }

    fn fluid_matches(&self, state: i32, fluid: &str) -> bool {
        match fluid.trim_start_matches("minecraft:") {
            "water" => self.is_water_source(state),
            "flowing_water" => {
                self.blocks.is(state, "minecraft:water") && !self.is_water_source(state)
            }
            "lava" => {
                self.blocks.is(state, "minecraft:lava")
                    && self.blocks.property(state, "level") == Some("0")
            }
            "flowing_lava" => {
                self.blocks.is(state, "minecraft:lava")
                    && self.blocks.property(state, "level") != Some("0")
            }
            _ => false,
        }
    }

    /// `BlockState.canSurvive`, para lo que coloca la decoración: plantas sobre tierra,
    /// cactus, caña, plantas acuáticas, nieve y setas. El resto siempre sobrevive.
    pub fn can_survive(&self, state: i32, x: i32, y: i32, z: i32) -> bool {
        let below = self.get(x, y - 1, z);
        let name = self.blocks.name(state).trim_start_matches("minecraft:");
        let blocks = self.blocks;
        match name {
            "cactus" => {
                let sides = [(1, 0), (-1, 0), (0, 1), (0, -1)];
                blocks.in_tag(below, "minecraft:supports_cactus")
                    || blocks.is(below, "minecraft:cactus")
                        && sides
                            .iter()
                            .all(|(dx, dz)| !self.is_solid(self.get(x + dx, y, z + dz)))
            }
            "sugar_cane" => {
                if blocks.is(below, "minecraft:sugar_cane") {
                    return true;
                }
                blocks.in_tag(below, "minecraft:supports_sugar_cane")
                    && [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .iter()
                        .any(|(dx, dz)| self.is_water(self.get(x + dx, y - 1, z + dz)))
            }
            "kelp" | "kelp_plant" => {
                self.is_water_source(self.get(x, y, z))
                    && !blocks.in_tag(below, "minecraft:cannot_support_kelp")
                    && (self.is_solid(below)
                        || blocks.is(below, "minecraft:kelp_plant")
                        || blocks.is(below, "minecraft:kelp"))
            }
            "seagrass" | "tall_seagrass" => {
                self.is_water_source(self.get(x, y, z))
                    && self.is_solid(below)
                    && !blocks.in_tag(below, "minecraft:cannot_support_seagrass")
            }
            "lily_pad" => self.is_water_source(below),
            "snow" => {
                !blocks.in_tag(below, "minecraft:cannot_support_snow_layer")
                    && (self.is_solid(below)
                        || blocks.in_tag(below, "minecraft:support_override_snow_layer"))
            }
            "brown_mushroom" | "red_mushroom" => self.is_solid(below),
            "dead_bush" | "short_dry_grass" | "tall_dry_grass" => {
                blocks.in_tag(below, "minecraft:supports_dry_vegetation")
            }
            "sweet_berry_bush" | "pumpkin_stem" | "melon_stem" => {
                blocks.in_tag(below, "minecraft:supports_vegetation")
            }
            "cave_vines" | "cave_vines_plant" | "vine" | "glow_lichen" | "hanging_roots"
            | "spore_blossom" => true,
            _ => {
                let plant = blocks.in_tag(state, "minecraft:saplings")
                    || blocks.in_tag(state, "minecraft:small_flowers")
                    || blocks.in_tag(state, "minecraft:flowers")
                    || matches!(
                        name,
                        "short_grass"
                            | "fern"
                            | "tall_grass"
                            | "large_fern"
                            | "bush"
                            | "firefly_bush"
                            | "leaf_litter"
                            | "wildflowers"
                            | "pink_petals"
                            | "mangrove_propagule"
                    );
                if plant {
                    blocks.in_tag(below, "minecraft:supports_vegetation")
                        || (name == "mangrove_propagule"
                            && blocks.in_tag(below, "minecraft:supports_mangrove_propagule"))
                } else {
                    true
                }
            }
        }
    }
}

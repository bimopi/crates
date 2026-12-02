
#[cfg(test)]
mod tests {
    use super::*;

    /// La carpeta de datos del juego, o `None` si no hay ninguna configurada.
    fn data_root() -> Option<PathBuf> {
        crate::adapters::data_pack::game_data_dir()
    }

    const POINTS: [(i32, i32, i32); 9] = [
        (0, 64, 0),
        (63, 70, -127),
        (1000, -30, 2000),
        (-9999, 300, 999),
        (555, 10, -55),
        (1, 200, 1),
        (0, 120, 0),
        (255, -64, 255),
        (5, 5, 5),
    ];

    // Bits de `float` sacados del servidor vanilla 26.3 (Java 25), semilla 12345,
    // en los puntos POINTS. Cada fila es una función del router o del registro.
    const EXPECTED: [(&str, [u32; 9]); 17] = [
        (
            "final_density",
            [
                (-1_103_088_576_i32) as u32,
                1_031_637_379,
                1_040_576_708,
                (-1_127_431_712_i32) as u32,
                (-1_130_712_923_i32) as u32,
                (-1_091_917_141_i32) as u32,
                (-1_091_917_141_i32) as u32,
                1_025_083_178,
                (-1_144_501_225_i32) as u32,
            ],
        ),
        (
            "temperature",
            [
                (-1_129_261_056_i32) as u32,
                (-1_121_445_238_i32) as u32,
                (-1_086_643_853_i32) as u32,
                (-1_094_316_584_i32) as u32,
                (-1_095_955_079_i32) as u32,
                (-1_128_845_162_i32) as u32,
                (-1_129_261_056_i32) as u32,
                (-1_105_655_168_i32) as u32,
                (-1_127_757_252_i32) as u32,
            ],
        ),
        (
            "vegetation",
            [
                1_059_852_602,
                1_060_492_770,
                (-1_110_756_727_i32) as u32,
                (-1_128_159_724_i32) as u32,
                1_058_289_586,
                1_059_887_613,
                1_059_852_602,
                1_057_897_222,
                1_059_976_026,
            ],
        ),
        (
            "continents",
            [
                (-1_093_903_887_i32) as u32,
                (-1_111_137_367_i32) as u32,
                1_034_939_654,
                (-1_098_753_646_i32) as u32,
                1_057_684_834,
                (-1_093_935_467_i32) as u32,
                (-1_093_903_887_i32) as u32,
                (-1_111_951_637_i32) as u32,
                (-1_093_789_337_i32) as u32,
            ],
        ),
        (
            "erosion",
            [
                (-1_086_670_314_i32) as u32,
                (-1_087_991_224_i32) as u32,
                1_061_348_023,
                1_056_982_756,
                (-1_089_317_154_i32) as u32,
                (-1_086_659_193_i32) as u32,
                (-1_086_670_314_i32) as u32,
                (-1_089_232_911_i32) as u32,
                (-1_086_590_523_i32) as u32,
            ],
        ),
        (
            "depth",
            [
                (-1_107_464_024_i32) as u32,
                1_049_323_463,
                1_060_552_615,
                (-1_074_014_454_i32) as u32,
                1_060_752_824,
                (-1_080_568_054_i32) as u32,
                (-1_089_491_435_i32) as u32,
                1_066_763_396,
                1_051_501_526,
            ],
        ),
        (
            "ridges",
            [
                1_042_329_255,
                1_053_913_126,
                1_052_948_499,
                1_009_936_864,
                1_046_170_424,
                1_042_873_508,
                1_042_329_255,
                (-1_095_844_623_i32) as u32,
                1_043_322_798,
            ],
        ),
        (
            "chunk_surface_level",
            [
                1_107_296_256,
                1_119_879_168,
                1_111_490_560,
                1_107_296_256,
                1_118_842_880,
                1_107_296_256,
                1_107_296_256,
                1_116_860_416,
                1_107_296_256,
            ],
        ),
        (
            "minecraft:overworld/sloped_cheese",
            [
                (-1_088_946_956_i32) as u32,
                1_086_590_125,
                1_095_759_920,
                (-1_057_311_357_i32) as u32,
                1_095_065_160,
                (-1_063_986_356_i32) as u32,
                (-1_073_213_726_i32) as u32,
                1_106_303_475,
                1_084_769_172,
            ],
        ),
        (
            "minecraft:overworld/factor",
            [
                1_081_920_717,
                1_085_211_379,
                1_083_577_467,
                1_081_920_717,
                1_082_748_466,
                1_081_920_717,
                1_081_920_717,
                1_086_953_882,
                1_081_920_717,
            ],
        ),
        ("minecraft:overworld/jaggedness", [0; 9]),
        (
            "minecraft:overworld/offset",
            [
                (-1_088_442_859_i32) as u32,
                (-1_103_548_302_i32) as u32,
                (-1_090_174_887_i32) as u32,
                (-1_088_442_859_i32) as u32,
                (-1_102_526_178_i32) as u32,
                (-1_088_442_859_i32) as u32,
                (-1_088_442_859_i32) as u32,
                (-1_096_159_762_i32) as u32,
                (-1_088_442_859_i32) as u32,
            ],
        ),
        (
            "minecraft:overworld/preliminary_surface_level",
            [
                1_107_296_256,
                1_119_879_168,
                1_111_490_560,
                1_107_296_256,
                1_118_830_592,
                1_107_296_256,
                1_107_296_256,
                1_116_733_440,
                1_107_296_256,
            ],
        ),
        (
            "minecraft:overworld/ridges_folded",
            [
                (-1_090_028_286_i32) as u32,
                1_047_044_322,
                1_041_256_560,
                (-1_082_678_516_i32) as u32,
                (-1_095_299_283_i32) as u32,
                (-1_090_436_474_i32) as u32,
                (-1_090_028_286_i32) as u32,
                1_019_440_416,
                (-1_091_027_844_i32) as u32,
            ],
        ),
        (
            "minecraft:overworld/caves/entrances",
            [
                1_043_984_786,
                1_044_724_128,
                1_057_843_052,
                1_032_517_398,
                1_047_653_939,
                1_044_697_451,
                1_050_617_290,
                1_050_900_977,
                (-1_128_857_330_i32) as u32,
            ],
        ),
        (
            "minecraft:overworld/caves/noodle",
            [
                1_040_540_147,
                1_049_076_841,
                1_054_252_634,
                1_049_244_141,
                1_115_684_864,
                1_115_684_864,
                1_049_818_200,
                1_115_684_864,
                1_057_425_826,
            ],
        ),
        (
            "minecraft:overworld/caves/spaghetti_roughness_function",
            [
                1_013_434_840,
                (-1_161_230_070_i32) as u32,
                1_016_424_291,
                (-1_131_790_123_i32) as u32,
                1_023_638_453,
                998_360_219,
                (-1_144_603_178_i32) as u32,
                (-1_150_523_563_i32) as u32,
                1_001_693_304,
            ],
        ),
    ];

    #[test]
    fn the_overworld_router_matches_vanilla_bit_for_bit() {
        let Some(root) = data_root() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let world = Arc::new(
            VanillaWorldgen::load(&root, 12_345)
                .expect("no se pudo cargar el generador de vanilla"),
        );
        let router = Router::build(&world, "overworld").expect("router del overworld");
        let mut failures = Vec::new();
        for (name, expected) in EXPECTED {
            for (point, expected_value) in POINTS.iter().zip(expected) {
                let value = match world.shared.functions.get(name) {
                    Some(node) => world.eval(node, point.0, point.1, point.2),
                    None => router.sample(name, point.0, point.1, point.2),
                };
                if value.to_bits() != expected_value {
                    failures.push(format!(
                        "{name} en {point:?}: {} (bits {:#010x}) contra {:#010x}",
                        value,
                        value.to_bits(),
                        expected_value
                    ));
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{} desajustes:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    #[test]
    fn every_noise_setting_router_resolves() {
        let Some(root) = data_root() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let world = Arc::new(
            VanillaWorldgen::load(&root, 7).expect("no se pudo cargar el generador de vanilla"),
        );
        // Los ajustes con el mismo formato de clima que el overworld.
        for settings in ["overworld", "caves", "large_biomes", "amplified"] {
            Router::build(&world, settings).unwrap_or_else(|error| panic!("{settings}: {error}"));
        }
    }
}

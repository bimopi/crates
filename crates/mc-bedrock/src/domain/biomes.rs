//! Biomas del chunk: id del registro `minecraft:worldgen/biome` del servidor Java ->
//! id de bioma de Bedrock.
//!
//! Los nombres llegan en el `RegistryData` de la configuración, en el orden que usan los
//! ids de los chunks. La tabla nombre -> id de Bedrock la genera `biome_table.rs`.

use super::biome_table::BEDROCK_BIOMES;

/// Bioma de Bedrock de las llanuras: el que se usa cuando el nombre no está en la tabla.
const PLAINS: u32 = 1;

/// Id de bioma del servidor Java -> id de bioma de Bedrock.
#[derive(Debug, Default)]
pub struct BiomeMap {
    bedrock: Vec<u32>,
    /// Nombres del registro que la tabla no conoce, sin repetir.
    unknown: Vec<String>,
}

impl BiomeMap {
    /// Mapa para los nombres del registro, en el orden del servidor.
    pub fn from_registry(names: &[String]) -> Self {
        let mut unknown = Vec::new();
        let mut bedrock = Vec::with_capacity(names.len());
        for name in names {
            match BEDROCK_BIOMES.iter().find(|(known, _)| known == name) {
                Some((_, id)) => bedrock.push(*id),
                None => {
                    if !unknown.contains(name) {
                        unknown.push(name.clone());
                    }
                    bedrock.push(PLAINS);
                }
            }
        }
        Self { bedrock, unknown }
    }

    /// Id de bioma de Bedrock de un id del registro. Sin registro, todo es llanura.
    pub fn bedrock_id(&self, java_id: i32) -> u32 {
        usize::try_from(java_id)
            .ok()
            .and_then(|index| self.bedrock.get(index).copied())
            .unwrap_or(PLAINS)
    }

    pub fn unknown(&self) -> &[String] {
        &self.unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_id_del_registro_apunta_a_su_bioma_de_bedrock() {
        let names = vec![
            "minecraft:ocean".to_owned(),
            "minecraft:plains".to_owned(),
            "minecraft:desert".to_owned(),
        ];
        let map = BiomeMap::from_registry(&names);
        assert_eq!(map.bedrock_id(0), 0);
        assert_eq!(map.bedrock_id(1), 1);
        assert_eq!(map.bedrock_id(2), 2);
        assert!(map.unknown().is_empty());
    }

    #[test]
    fn un_id_fuera_del_registro_es_llanura() {
        let map = BiomeMap::from_registry(&["minecraft:desert".to_owned()]);
        assert_eq!(map.bedrock_id(-1), PLAINS);
        assert_eq!(map.bedrock_id(9), PLAINS);
    }

    #[test]
    fn un_bioma_desconocido_se_anota_una_vez() {
        let names = vec![
            "minecraft:no_existe".to_owned(),
            "minecraft:no_existe".to_owned(),
        ];
        let map = BiomeMap::from_registry(&names);
        assert_eq!(map.unknown(), ["minecraft:no_existe".to_owned()]);
        assert_eq!(map.bedrock_id(1), PLAINS);
    }
}

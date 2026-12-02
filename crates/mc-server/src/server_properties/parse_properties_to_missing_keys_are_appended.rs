
/// Versión base para la que hay perfiles de traducción Java completos.
const JAVA_TRANSLATION_BASE: &str = "26.3";

fn parse_properties(text: &str) -> io::Result<HashMap<String, String>> {
    let mut values = HashMap::new();
    for (index, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        let Some(separator) = line.find(['=', ':']) else {
            return Err(invalid_property(index + 1, "falta el separador '='"));
        };
        let key = line[..separator].trim();
        let value = line[separator + 1..].trim();
        if key.is_empty() {
            return Err(invalid_property(index + 1, "la clave está vacía"));
        }
        values.insert(key.to_owned(), value.to_owned());
    }
    Ok(values)
}

fn parse_value<T: std::str::FromStr>(
    values: &HashMap<String, String>,
    key: &str,
    default: T,
) -> io::Result<T> {
    let Some(value) = values.get(key) else {
        return Ok(default);
    };
    if value.is_empty() {
        return Ok(default);
    }
    value.parse().map_err(|_| invalid_value(key, value))
}

fn invalid_value(key: &str, value: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("valor no válido para {key}: {value}"),
    )
}

fn parse_bool(values: &HashMap<String, String>, key: &str, default: bool) -> io::Result<bool> {
    let Some(value) = values.get(key) else {
        return Ok(default);
    };
    match value.to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        "" => Ok(default),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{key} debe ser true o false, no {value}"),
        )),
    }
}

fn invalid_property(line: usize, reason: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("server.properties, línea {line}: {reason}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_server_version_port_and_compatibility_switches() {
        let properties = ServerProperties::parse(
            "# server config\nserver-port:25570\nmax-players=12\nserver-version=26.3\nenable-java-compatibility=TRUE\nenable-bedrock-compatibility=false\nunknown-key=ignored\n",
        )
        .expect("configuración válida");

        assert_eq!(properties.server_port, 25570);
        assert_eq!(properties.max_players, 12);
        assert_eq!(properties.server_version, "26.3");
        assert!(properties.enable_java_compatibility);
        assert!(!properties.enable_bedrock_compatibility);
    }

    #[test]
    fn parses_spawn_protection_simulation_distance_and_world_size() {
        let properties = ServerProperties::parse(
            "spawn-protection=0\nsimulation-distance=50\nmax-world-size=1000\n",
        )
        .expect("configuración válida");
        assert_eq!(properties.spawn_protection, 0);
        assert_eq!(properties.simulation_distance, 32, "se acota como vanilla");
        assert_eq!(properties.max_world_size, 1000);
        let defaults = ServerProperties::default();
        assert_eq!(defaults.spawn_protection, 16);
        assert_eq!(defaults.simulation_distance, 10);
        assert_eq!(ServerProperties::parse(&defaults.to_properties()).unwrap(), defaults);
    }

    #[test]
    fn vanilla_paper_y_fabric_son_independientes() {
        let defaults = ServerProperties::parse("").unwrap();
        assert!(defaults.vanilla);
        assert!(!defaults.paper);
        assert!(!defaults.fabric);
        assert_eq!(defaults.server_brand(), "vanilla");

        let paper = ServerProperties::parse("vanilla=false\npaper=TRUE\nfabric=false\n").unwrap();
        assert!(!paper.vanilla);
        assert!(paper.paper);
        assert!(!paper.fabric);
        assert_eq!(paper.server_brand(), "paper");

        let both = ServerProperties::parse("paper=true\nfabric=true\n").unwrap();
        assert_eq!(both.server_brand(), "vanilla,paper,fabric");

        let none = ServerProperties::parse("vanilla=false\n").unwrap();
        assert_eq!(none.server_brand(), "server-rust");

        let bad = ServerProperties::parse("paper=si\n");
        assert!(bad.is_err());

        let missing = ServerProperties::default().missing_lines("server-port=25565\n");
        assert!(missing.contains("vanilla=true\n"));
        assert!(missing.contains("paper=false\n"));
        assert!(missing.contains("fabric=false\n"));
    }

    #[test]
    fn defaults_preserve_the_current_server_configuration() {
        assert_eq!(
            ServerProperties::parse("").unwrap(),
            ServerProperties::default()
        );
    }

    #[test]
    fn compatibility_switches_need_a_complete_profile() {
        let java = ServerProperties {
            enable_java_compatibility: true,
            ..ServerProperties::default()
        };
        java.validate_compatibility_options()
            .expect("26.3 tiene traducción para 26.2 y 26.1");
        let other_base = ServerProperties {
            enable_java_compatibility: true,
            server_version: "26.2".to_owned(),
            ..ServerProperties::default()
        };
        let error = other_base.validate_compatibility_options().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);

        let bedrock = ServerProperties {
            enable_bedrock_compatibility: true,
            ..ServerProperties::default()
        };
        bedrock
            .validate_compatibility_options()
            .expect("la puerta Bedrock arranca");
        let same_port = ServerProperties {
            enable_bedrock_compatibility: true,
            bedrock_port: 25565,
            ..ServerProperties::default()
        };
        assert!(same_port.validate_compatibility_options().is_err());
    }

    #[test]
    fn parses_the_bedrock_port() {
        let properties = ServerProperties::parse("bedrock-port=19133\n").unwrap();
        assert_eq!(properties.bedrock_port, 19133);
        assert!(ServerProperties::parse("bedrock-port=0").is_err());
    }

    #[test]
    fn rejects_invalid_compatibility_values() {
        let error = ServerProperties::parse("enable-java-compatibility=yes").unwrap_err();
        assert!(error.to_string().contains("true o false"));
    }

    #[test]
    fn rejects_properties_without_a_separator() {
        let error = ServerProperties::parse("server-port").unwrap_err();
        assert!(error.to_string().contains("línea 1"));
    }

    #[test]
    fn vanilla_keys_are_read() {
        let properties = ServerProperties::parse(
            "motd=Hola mundo\nlevel-seed=semilla\ngamemode=creative\ndifficulty=hard\nwhite-list=true\nenable-rcon=true\nrcon.password=x\nop-permission-level=9\n",
        )
        .unwrap();
        assert_eq!(properties.motd, "Hola mundo");
        assert_eq!(properties.gamemode_id(), 1);
        assert_eq!(properties.difficulty_id(), 3);
        assert!(properties.white_list && properties.enable_rcon);
        assert_eq!(properties.op_permission_level, 4);
        // `"semilla".hashCode()` en Java.
        assert_eq!(properties.seed(7), 1_979_151_539);
        assert_eq!(ServerProperties::parse("level-seed=-5").unwrap().seed(7), -5);
        assert_eq!(ServerProperties::default().seed(7), 7);
        assert!(ServerProperties::parse("gamemode=volar").is_err());
    }

    #[test]
    fn missing_keys_are_appended_without_touching_the_rest() {
        let text = "# mío\nserver-port=25570\n";
        let properties = ServerProperties::parse(text).unwrap();
        let missing = properties.missing_lines(text);
        assert!(missing.contains("motd=A Minecraft Server\n"));
        assert!(!missing.contains("server-port"));
    }
}

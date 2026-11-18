use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerProperties {
    pub server_port: u16,
    pub max_players: i32,
    pub server_version: String,
    pub enable_java_compatibility: bool,
    pub enable_bedrock_compatibility: bool,
    /// Radio del cuadrado protegido alrededor del spawn (`spawn-protection`, vanilla 16).
    /// Cero lo desactiva.
    pub spawn_protection: i32,
    /// Distancia de simulación en chunks (`simulation-distance`, vanilla 10).
    pub simulation_distance: i32,
    /// Radio máximo del borde del mundo (`max-world-size`, vanilla 29999984).
    pub max_world_size: i32,
}

impl Default for ServerProperties {
    fn default() -> Self {
        Self {
            server_port: 25565,
            max_players: 20,
            server_version: "26.3".to_owned(),
            enable_java_compatibility: false,
            enable_bedrock_compatibility: false,
            spawn_protection: 16,
            simulation_distance: 10,
            max_world_size: 29_999_984,
        }
    }
}

impl ServerProperties {
    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let defaults = Self::default();
                fs::write(path, defaults.to_properties())?;
                Ok(defaults)
            }
            Err(error) => Err(error),
        }
    }

    fn parse(text: &str) -> io::Result<Self> {
        let values = parse_properties(text)?;
        let defaults = Self::default();
        let server_port = parse_value(&values, "server-port", defaults.server_port)?;
        if server_port == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "server-port debe estar entre 1 y 65535",
            ));
        }
        let max_players = parse_value(&values, "max-players", defaults.max_players)?;
        if max_players <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "max-players debe ser mayor que cero",
            ));
        }
        let spawn_protection =
            parse_value(&values, "spawn-protection", defaults.spawn_protection)?.max(0);
        // Vanilla acota la distancia de simulación a 3..=32 (`DedicatedServerProperties`)
        // y el tamaño del mundo a 1..=29999984.
        let simulation_distance =
            parse_value(&values, "simulation-distance", defaults.simulation_distance)?.clamp(3, 32);
        let max_world_size = parse_value(&values, "max-world-size", defaults.max_world_size)?
            .clamp(1, defaults.max_world_size);
        Ok(Self {
            spawn_protection,
            simulation_distance,
            max_world_size,
            server_port,
            max_players,
            server_version: values
                .get("server-version")
                .cloned()
                .unwrap_or(defaults.server_version),
            enable_java_compatibility: parse_bool(
                &values,
                "enable-java-compatibility",
                defaults.enable_java_compatibility,
            )?,
            enable_bedrock_compatibility: parse_bool(
                &values,
                "enable-bedrock-compatibility",
                defaults.enable_bedrock_compatibility,
            )?,
        })
    }

    pub fn validate_compatibility_options(&self) -> io::Result<()> {
        if self.enable_java_compatibility {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "la traducción entre versiones Java todavía no está disponible",
            ));
        }
        if self.enable_bedrock_compatibility {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "la compatibilidad con clientes Bedrock todavía no está disponible",
            ));
        }
        Ok(())
    }

    fn to_properties(&self) -> String {
        format!(
            "# Configuración de Crate\n\
             server-port={}\n\
             max-players={}\n\
             server-version={}\n\
             enable-java-compatibility={}\n\
             enable-bedrock-compatibility={}\n\
             spawn-protection={}\n\
             simulation-distance={}\n\
             max-world-size={}\n",
            self.server_port,
            self.max_players,
            self.server_version,
            self.enable_java_compatibility,
            self.enable_bedrock_compatibility,
            self.spawn_protection,
            self.simulation_distance,
            self.max_world_size,
        )
    }
}

fn parse_properties(text: &str) -> io::Result<HashMap<String, String>> {
    let mut values = HashMap::new();
    for (index, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        let Some(separator) = line.find(|character| character == '=' || character == ':') else {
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
    value.parse().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("valor no válido para {key}: {value}"),
        )
    })
}

fn parse_bool(values: &HashMap<String, String>, key: &str, default: bool) -> io::Result<bool> {
    let Some(value) = values.get(key) else {
        return Ok(default);
    };
    match value.to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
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
    fn defaults_preserve_the_current_server_configuration() {
        assert_eq!(
            ServerProperties::parse("").unwrap(),
            ServerProperties::default()
        );
    }

    #[test]
    fn rejects_enabling_compatibility_until_adapters_exist() {
        let java = ServerProperties {
            enable_java_compatibility: true,
            ..ServerProperties::default()
        };
        let error = java
            .validate_compatibility_options()
            .expect_err("el adaptador Java todavía no está implementado");
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);

        let bedrock = ServerProperties {
            enable_bedrock_compatibility: true,
            ..ServerProperties::default()
        };
        let error = bedrock
            .validate_compatibility_options()
            .expect_err("el adaptador Bedrock todavía no está implementado");
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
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
}

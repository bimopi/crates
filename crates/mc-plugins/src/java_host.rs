//! Qué jars hay en `plugins/` y `mods/`, y cuáles no se pueden cargar.
//!
//! Paper: un jar con `plugin.yml`. Fabric: un jar con `fabric.mod.json` que no
//! traiga Mixin. El arranque de la JVM queda para cuando esos jars existan; sin
//! jars no se busca Java. Un mod con Mixin se rechaza porque no hay bytecode de
//! `net.minecraft` que parchear.

use std::fs;
use std::path::Path;

use crate::zip_jar;

/// Un jar que el servidor ha mirado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JarReport {
    pub file: String,
    pub kind: JarKind,
    /// Por qué no se carga. `None` si entra en el subconjunto.
    pub rejected: Option<String>,
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JarKind {
    Paper,
    Fabric,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanReport {
    pub jars: Vec<JarReport>,
}

impl ScanReport {
    pub fn accepted(&self) -> impl Iterator<Item = &JarReport> {
        self.jars.iter().filter(|jar| jar.rejected.is_none() && jar.kind != JarKind::Unknown)
    }

    /// Líneas para el registro del servidor.
    pub fn lines(&self) -> Vec<String> {
        if self.jars.is_empty() {
            return Vec::new();
        }
        self.jars
            .iter()
            .map(|jar| match (&jar.kind, &jar.rejected) {
                (JarKind::Paper, None) => format!("plugin de Paper {} ({})", jar.id, jar.file),
                (JarKind::Fabric, None) => format!("mod de Fabric {} ({})", jar.id, jar.file),
                (_, Some(reason)) => format!("no se carga {}: {reason}", jar.file),
                (JarKind::Unknown, None) => format!("no se carga {}: no es un plugin de Paper ni un mod de Fabric", jar.file),
            })
            .collect()
    }
}

/// Mira `plugins/` si `paper` y `mods/` si `fabric`. Un directorio apagado no se lee.
/// Un jar del otro tipo en la carpeta se rechaza.
pub fn scan_dirs(plugins: &Path, mods: &Path, paper: bool, fabric: bool) -> ScanReport {
    let mut jars = Vec::new();
    if paper {
        collect(plugins, JarKind::Paper, &mut jars);
    }
    if fabric {
        collect(mods, JarKind::Fabric, &mut jars);
    }
    ScanReport { jars }
}

fn collect(dir: &Path, expected: JarKind, jars: &mut Vec<JarReport>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.filter_map(|entry| entry.ok()).map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.ends_with(".jar") {
            continue;
        }
        match fs::read(&path) {
            Ok(bytes) => {
                let mut report = classify(name, &bytes);
                expect_kind(&mut report, expected);
                jars.push(report);
            }
            Err(error) => jars.push(JarReport {
                file: name.to_owned(),
                kind: JarKind::Unknown,
                rejected: Some(format!("no se pudo leer: {error}")),
                id: name.to_owned(),
            }),
        }
    }
}

/// La carpeta manda: `plugins/` solo admite Paper y `mods/` solo admite Fabric.
fn expect_kind(report: &mut JarReport, expected: JarKind) {
    if report.kind == expected || report.kind == JarKind::Unknown {
        return;
    }
    report.rejected = Some(match expected {
        JarKind::Paper => "es un mod de Fabric y plugins/ solo admite plugins de Paper".to_owned(),
        JarKind::Fabric => "es un plugin de Paper y mods/ solo admite mods de Fabric".to_owned(),
        JarKind::Unknown => return,
    });
}

pub fn classify(file: &str, bytes: &[u8]) -> JarReport {
    let entries = match zip_jar::entries(bytes) {
        Ok(entries) => entries,
        Err(error) => {
            return JarReport {
                file: file.to_owned(),
                kind: JarKind::Unknown,
                rejected: Some(error),
                id: file.to_owned(),
            };
        }
    };
    let mixin = entries.iter().any(|entry| {
        let name = entry.name.replace('\\', "/");
        name.ends_with(".mixins.json") || name.ends_with(".refmap.json") || name.contains("org/spongepowered/asm/mixin/")
    });
    if let Some(entry) = entries.iter().find(|entry| entry.name.replace('\\', "/") == "fabric.mod.json") {
        let text = String::from_utf8_lossy(&entry.bytes);
        let id = json_string(&text, "id").unwrap_or_else(|| file.to_owned());
        let declares_mixins = json_mixins(&text);
        let rejected = if mixin || declares_mixins {
            Some("trae Mixin y este servidor no tiene las clases de Minecraft para reescribir".to_owned())
        } else {
            None
        };
        return JarReport {
            file: file.to_owned(),
            kind: JarKind::Fabric,
            rejected,
            id,
        };
    }
    if let Some(entry) = entries.iter().find(|entry| entry.name.replace('\\', "/") == "plugin.yml") {
        let text = String::from_utf8_lossy(&entry.bytes);
        let id = yaml_name(&text).unwrap_or_else(|| file.to_owned());
        return JarReport {
            file: file.to_owned(),
            kind: JarKind::Paper,
            rejected: None,
            id,
        };
    }
    JarReport {
        file: file.to_owned(),
        kind: JarKind::Unknown,
        rejected: None,
        id: file.to_owned(),
    }
}

fn json_string(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let at = text.find(&needle)?;
    let rest = &text[at + needle.len()..];
    let value = rest.split('"').nth(1)?;
    Some(value.to_owned())
}

/// `"mixins": [` con algo dentro que no sea el cierre inmediato.
fn json_mixins(text: &str) -> bool {
    let Some(at) = text.find("\"mixins\"") else {
        return false;
    };
    let rest = &text[at..];
    let Some(open) = rest.find('[') else {
        return false;
    };
    let inside = rest[open + 1..].trim_start();
    !inside.starts_with(']')
}

fn yaml_name(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("name:") else {
            continue;
        };
        let name = rest.trim().trim_matches('"').trim_matches('\'');
        if !name.is_empty() {
            return Some(name.to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip_jar::stored_jar;

    #[test]
    fn un_plugin_de_paper_entra_y_un_mod_con_mixin_no() {
        let paper = stored_jar(&[("plugin.yml", b"name: Hola\nversion: 1\nmain: hola.Hola\n")]);
        let fabric = stored_jar(&[(
            "fabric.mod.json",
            br#"{"id":"hola","entrypoints":{"main":["hola.Hola"]}}"#,
        )]);
        let mixin = stored_jar(&[
            ("fabric.mod.json", br#"{"id":"roto","mixins":["roto.mixins.json"]}"#),
            ("roto.mixins.json", b"{}"),
        ]);
        assert_eq!(classify("hola.jar", &paper).kind, JarKind::Paper);
        assert!(classify("hola.jar", &paper).rejected.is_none());
        assert_eq!(classify("hola.jar", &paper).id, "Hola");
        let fabric = classify("hola.jar", &fabric);
        assert_eq!(fabric.kind, JarKind::Fabric);
        assert!(fabric.rejected.is_none());
        assert_eq!(fabric.id, "hola");
        let mixin = classify("roto.jar", &mixin);
        assert!(mixin.rejected.is_some());
    }

    #[test]
    fn la_carpeta_y_el_interruptor_deciden() {
        let paper = stored_jar(&[("plugin.yml", b"name: Hola\nversion: 1\nmain: hola.Hola\n")]);
        let fabric = stored_jar(&[(
            "fabric.mod.json",
            br#"{"id":"hola","entrypoints":{"main":["hola.Hola"]}}"#,
        )]);
        let mut in_plugins = classify("mod.jar", &fabric);
        expect_kind(&mut in_plugins, JarKind::Paper);
        assert!(in_plugins.rejected.unwrap().contains("plugins/"));
        let mut in_mods = classify("hola.jar", &paper);
        expect_kind(&mut in_mods, JarKind::Fabric);
        assert!(in_mods.rejected.unwrap().contains("mods/"));

        let root = std::env::temp_dir().join(format!("crate-scan-{}", std::process::id()));
        let plugins = root.join("plugins");
        let mods = root.join("mods");
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(plugins.join("hola.jar"), &paper).unwrap();
        std::fs::write(plugins.join("mod.jar"), &fabric).unwrap();
        std::fs::write(mods.join("paper.jar"), &paper).unwrap();
        let off = scan_dirs(&plugins, &mods, false, false);
        assert!(off.jars.is_empty());
        let only_paper = scan_dirs(&plugins, &mods, true, false);
        assert_eq!(only_paper.accepted().count(), 1);
        assert!(only_paper.jars.iter().any(|jar| jar.file == "mod.jar" && jar.rejected.is_some()));
        assert!(only_paper.jars.iter().all(|jar| jar.file != "paper.jar"));
        let only_fabric = scan_dirs(&plugins, &mods, false, true);
        assert!(only_fabric.jars.iter().all(|jar| jar.rejected.is_some()));
        let _ = std::fs::remove_dir_all(&root);
    }
}

// Panel de arranque: la cara del creeper y los datos del mundo en un solo bloque.
// El archivo de registro guarda el mismo texto, sin códigos de color.

/// Cara 8×8 del creeper. Los huecos son los ojos y la boca.
const FACE: [&str; 5] = [
"                                             ▄▄",
"         ▀▀                                 ██   ██",
"███▄███▄ ██  ████▄ ▄█▀█▄ ▄████ ████▄  ▀▀█▄ ▀██▀ ▀██▀▀", 
"██ ██ ██ ██  ██ ██ ██▄█▀ ██    ██ ▀▀ ▄█▀██  ██   ██",  
"██ ██ ██ ██▄ ██ ██ ▀█▄▄▄ ▀████ ██    ▀█▄██  ██   ██"
];

/// Una dimensión tal como se resume en el panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldLine {
    pub name: &'static str,
    pub edits: usize,
    pub from_text: usize,
    pub imported: usize,
}

/// Lo que el panel necesita. Se rellena al cargar y se completa al abrir el puerto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub log_file: String,
    pub data_root: String,
    pub world_file: String,
    pub seed: i64,
    pub loot: String,
    pub content: String,
    pub address: String,
    pub version: String,
    pub protocol: String,
    pub brand: String,
    pub worlds: Vec<WorldLine>,
}

/// Imprime el panel y lo copia al registro, sin color.
pub fn announce(card: &Card) {
    println!();
    for (face, text) in layout(card) {
        let shown = shown_row(face, &text);
        if shown.is_empty() {
            println!();
        } else {
            println!("{shown}");
        }
        let plain = plain_row(face, &text);
        if !plain.is_empty() {
            write("INFO", &plain);
        }
    }
    println!();
}

/// Líneas del panel como quedan en `latest.log`. Solo la usa el test.
#[cfg(test)]
fn plain_lines(card: &Card) -> Vec<String> {
    layout(card)
        .into_iter()
        .map(|(face, text)| plain_row(face, &text))
        .collect()
}

#[derive(Clone)]
enum Row {
    Title(String),
    Plain(String),
    Field(&'static str, String),
    Gap,
}

/// Dos bandas: el dibujo con el nombre arriba, y los datos debajo, sin la columna vacía.
fn layout(card: &Card) -> Vec<(Option<&'static str>, Row)> {
    let titles = [
        Row::Title("Crate".to_owned()),
        Row::Plain(format!("Minecraft {}", card.version)),
    ];
    let mut rows: Vec<_> = FACE
        .iter()
        .copied()
        .enumerate()
        .map(|(index, face)| (Some(face), titles.get(index).cloned().unwrap_or(Row::Gap)))
        .collect();
    rows.push((None, Row::Gap));
    rows.push((None, Row::Plain(format!("escuchando en {}", card.address))));
    rows.push((None, Row::Plain(card.brand.clone())));
    rows.push((None, Row::Field("mundo", card.world_file.clone())));
    rows.push((None, Row::Field("semilla", card.seed.to_string())));
    rows.push((None, Row::Field("datos", card.data_root.clone())));
    rows.push((None, Row::Field("registro", card.log_file.clone())));
    rows.push((None, Row::Field("botín", card.loot.clone())));
    rows.push((None, Row::Field("juego", card.content.clone())));
    rows.push((None, Row::Field("red", card.protocol.clone())));
    rows.push((None, Row::Gap));
    for world in &card.worlds {
        rows.push((None, Row::Field(world.name, world_detail(world))));
    }
    rows
}

/// Ancho de la columna del dibujo: la fila más larga, para que el texto caiga alineado.
fn art_width() -> usize {
    FACE.iter().map(|row| row.chars().count()).max().unwrap_or(0)
}

/// Una fila del dibujo, rellena a la derecha. Sin dibujo, el mismo hueco en blanco.
fn art_cell(row: Option<&str>) -> String {
    let text = row.unwrap_or("");
    let pad = art_width().saturating_sub(text.chars().count());
    format!("{text}{}", " ".repeat(pad))
}

fn world_detail(world: &WorldLine) -> String {
    let mut text = format!("{} ediciones", world.edits);
    if world.from_text > 0 {
        text.push_str(&format!(" · {} del texto", world.from_text));
    }
    if world.imported > 0 {
        text.push_str(&format!(" · {} chunks de Anvil", world.imported));
    }
    text
}

fn shown_row(face: Option<&str>, row: &Row) -> String {
    compose(face, &paint_row(row), true)
}

fn plain_row(face: Option<&str>, row: &Row) -> String {
    compose(face, &row_text(row), false)
}

/// El dibujo solo acompaña al nombre. Los datos salen debajo, en el margen.
fn compose(face: Option<&str>, text: &str, color: bool) -> String {
    match face {
        Some(art) => {
            let cell = art_cell(Some(art));
            let cell = if color { paint(&cell, "92") } else { cell };
            if text.is_empty() {
                format!("  {cell}")
            } else {
                format!("  {cell}   {text}")
            }
        }
        None if text.is_empty() => String::new(),
        None => format!("  {text}"),
    }
}

fn row_text(row: &Row) -> String {
    match row {
        Row::Title(text) | Row::Plain(text) => text.clone(),
        Row::Field(label, value) => format!("{label:<10} {value}"),
        Row::Gap => String::new(),
    }
}

fn paint_row(row: &Row) -> String {
    match row {
        Row::Title(text) => paint(text, "1;97"),
        Row::Plain(text) => text.clone(),
        Row::Field(label, value) => format!("{} {value}", paint(&format!("{label:<10}"), "90")),
        Row::Gap => String::new(),
    }
}

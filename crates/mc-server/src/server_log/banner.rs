// Panel de arranque: la cara del creeper y los datos del mundo en un solo bloque.
// El archivo de registro guarda el mismo texto, sin códigos de color.

/// Cara 8×8 del creeper. Los huecos son los ojos y la boca.
const FACE: [&str; 8] = [
    "████████",
    "██ ██ ██",
    "██ ██ ██",
    "████████",
    "███  ███",
    "██ ██ ██",
    "██    ██",
    "████████",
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
        let shown = face
            .map(|row| paint(row, "92"))
            .unwrap_or_else(|| "        ".to_owned());
        println!("  {shown}   {}", paint_row(&text));
        write("INFO", &plain_row(face, &text));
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

enum Row {
    Title(String),
    Plain(String),
    Field(&'static str, String),
    Gap,
}

fn layout(card: &Card) -> Vec<(Option<&'static str>, Row)> {
    let mut rows = vec![
        Row::Title("Crate".to_owned()),
        Row::Plain(format!("Minecraft {}", card.version)),
        Row::Plain(format!("escuchando en {}", card.address)),
        Row::Plain(card.brand.clone()),
        Row::Field("mundo", card.world_file.clone()),
        Row::Field("datos", card.data_root.clone()),
        Row::Field("registro", card.log_file.clone()),
        Row::Field("botín", card.loot.clone()),
        Row::Field("juego", card.content.clone()),
        Row::Field("red", card.protocol.clone()),
        Row::Gap,
    ];
    for world in &card.worlds {
        rows.push(Row::Field(world.name, world_detail(world)));
    }
    rows.into_iter()
        .enumerate()
        .map(|(index, row)| (FACE.get(index).copied(), row))
        .collect()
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

fn plain_row(face: Option<&str>, row: &Row) -> String {
    format!("  {}   {}", face.unwrap_or("        "), row_text(row))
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

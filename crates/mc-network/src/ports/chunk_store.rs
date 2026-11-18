use std::io;

/// Terreno guardado de un chunk: los bloques ya generados (y decorados), sus biomas
/// y si la decoración ya pasó por él.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTerrain {
    /// Estados de bloque en el orden del paquete: `sección·4096 + y_local·256 + z·16 + x`.
    pub block_states: Vec<u16>,
    /// Bioma de cada celda de 4×4, en orden de filas de z.
    pub biomes: [String; 16],
    /// La etapa de decoración (árboles, menas...) ya se aplicó a este chunk.
    pub decorated: bool,
}

/// Lo que se guarda de un chunk: su terreno, si está en memoria, y las ediciones del
/// jugador (índice dentro del chunk en el orden del paquete y estado).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoredChunk {
    /// `None` al guardar: se conserva el terreno que ya hubiera en el almacén (el chunk
    /// no está en memoria, pero sus ediciones cambiaron).
    pub terrain: Option<StoredTerrain>,
    pub edits: Vec<(usize, i32)>,
}

/// Las ediciones de un chunk: su posición y el índice y el estado de cada celda.
pub type ChunkEdits = ((i32, i32), Vec<(usize, i32)>);

/// Almacén de chunks en disco. Lo implementa un adaptador (las regiones); el mundo
/// solo le pide guardar y leer. Los métodos toman `&self` para poder escribir sin
/// tener el mundo bloqueado: el adaptador se sincroniza por dentro.
pub trait ChunkStore: Send + Sync + std::fmt::Debug {
    /// El chunk guardado, si lo hay. Un registro roto se trata como ausente (el
    /// adaptador lo avisa) para que el chunk se regenere en vez de tumbar el servidor.
    fn load(&self, chunk: (i32, i32)) -> io::Result<Option<StoredChunk>>;
    /// Guarda un chunk. Con `terrain: None` se conserva el terreno ya guardado.
    fn save(&self, chunk: (i32, i32), data: &StoredChunk) -> io::Result<()>;
    /// Las ediciones de todos los chunks guardados, para cargarlas al arrancar.
    fn all_edits(&self) -> io::Result<Vec<ChunkEdits>>;
}

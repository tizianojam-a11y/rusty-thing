//! I mondi di Rusty-Cat: ognuno disegna il suo scenario con gli attrezzi di [`crate::art`]. I livelli li alternano.

mod alley;
mod harbour;
mod roofs;

use crate::art::Scene;

/// Lo scenario del mondo `world`: 0 il vicolo, 1 i tetti, 2 il porto.
pub fn scene(world: u8) -> Scene {
    match world {
        1 => roofs::scene(),
        2 => harbour::scene(),
        _ => alley::scene(),
    }
}

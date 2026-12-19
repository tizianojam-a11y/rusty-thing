//! I mondi di Rusty-Cat: ognuno disegna il suo scenario con gli attrezzi di [`crate::art`]. I livelli li alternano.

mod alley;

use crate::art::Scene;

/// Lo scenario del mondo `world`: 0 il vicolo, 1 i tetti, 2 il porto. Finché tetti e porto non sono disegnati, il vicolo.
pub fn scene(world: u8) -> Scene {
    match world {
        _ => alley::scene(),
    }
}

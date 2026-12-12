//! GPU-accelerated neuron map renderer for AnuMemory (Milestone 5).
//!
//! Scaffolded in the workspace during Milestone 1 so all three workspace
//! crates stay aligned from the beginning.

/// Represents a cached 2D neuron coordinate ready for instanced rendering.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct NeuronPoint {
    pub id: i64,
    pub x: f32,
    pub y: f32,
    pub partition_index: u8,
}

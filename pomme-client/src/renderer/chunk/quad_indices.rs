//! Eternal: one index buffer every terrain section draws through, after
//! Sodium's `SharedQuadIndexBuffer`.
//!
//! The mesher lays each section's vertices out four to a quad in draw order
//! (see `mesher::linear_quads`), so quad `q`'s indices are always
//! `4q + [0 1 2 2 3 0]`, and a draw's `vertex_offset` rebases them onto the
//! section. Sections no longer store indices of their own, which were about a
//! quarter of terrain memory and upload bandwidth.

use crate::renderer::rhi;

/// Each quad's two triangles over its four vertices.
pub const PATTERN: [u32; 6] = [0, 1, 2, 2, 3, 0];
/// Quads the buffer starts with room for: more than a full section of
/// cubes shows faces.
const INITIAL_QUADS: u32 = 1 << 15;
const INDEX_SIZE: u64 = size_of::<u32>() as u64;

/// The indices for quads `0..quads`.
pub fn pattern(quads: u32) -> Vec<u32> {
    (0..quads)
        .flat_map(|q| PATTERN.map(|i| 4 * q + i))
        .collect()
}

pub struct QuadIndices {
    /// `None` once destroyed.
    buffer: Option<rhi::backend::Buffer>,
    quads: u32,
    device_local: bool,
}

impl QuadIndices {
    /// In device memory, filled through a staging copy, where the arenas are
    /// (`device_local`); else host memory, written directly.
    pub fn new(device: &rhi::backend::Device, device_local: bool) -> Self {
        Self {
            buffer: Some(make(device, device_local, INITIAL_QUADS)),
            quads: INITIAL_QUADS,
            device_local,
        }
    }

    /// Grows to reach `quads`, waiting the GPU out first: a section that big
    /// is rare, and the old buffer may be bound in a frame in flight.
    pub fn ensure(&mut self, device: &rhi::backend::Device, quads: u32) {
        if quads <= self.quads {
            return;
        }
        let quads = quads.next_power_of_two();
        tracing::debug!("Growing the shared quad index buffer to {quads} quads");
        device.wait_idle();
        let grown = make(device, self.device_local, quads);
        if let Some(old) = self.buffer.replace(grown) {
            old.destroy(device);
        }
        self.quads = quads;
    }

    pub fn handle(&self) -> rhi::backend::BufferHandle {
        self.buffer
            .as_ref()
            .expect("the quad index buffer is drawn from only while it lives")
            .handle()
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        if let Some(buffer) = self.buffer.take() {
            buffer.destroy(device);
        }
    }
}

fn make(device: &rhi::backend::Device, device_local: bool, quads: u32) -> rhi::backend::Buffer {
    let indices = pattern(quads);
    let bytes: &[u8] = bytemuck::cast_slice(&indices);
    let size = u64::from(quads) * PATTERN.len() as u64 * INDEX_SIZE;
    if !device_local {
        let mut buffer = rhi::backend::Buffer::new(
            device,
            "quad_indices",
            size,
            rhi::BufferUsages::INDEX,
            rhi::MemoryLocation::Host,
        );
        buffer.write(bytes);
        return buffer;
    }
    let buffer = rhi::backend::Buffer::new(
        device,
        "quad_indices",
        size,
        rhi::BufferUsages::INDEX | rhi::BufferUsages::COPY_DST,
        rhi::MemoryLocation::Device,
    );
    let mut upload = rhi::backend::Buffer::new(
        device,
        "quad_indices_upload",
        size,
        rhi::BufferUsages::COPY_SRC,
        rhi::MemoryLocation::Host,
    );
    upload.write(bytes);
    device.submit(|encoder| {
        encoder.copy_buffer(
            upload.handle(),
            buffer.handle(),
            &[rhi::BufferCopy {
                src_offset: 0,
                dst_offset: 0,
                size,
            }],
        );
    });
    upload.destroy(device);
    buffer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_quad_draws_its_own_four_vertices() {
        assert_eq!(pattern(2), [0, 1, 2, 2, 3, 0, 4, 5, 6, 6, 7, 4]);
    }
}

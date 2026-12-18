//! Eternal: one index buffer every terrain section draws through, after
//! Sodium's `SharedQuadIndexBuffer`.
//!
//! The mesher lays each section's vertices out four to a quad in draw order
//! (see `mesher::linear_quads`), so quad `q`'s indices are always
//! `4q + [0 1 2 2 3 0]`, and a draw's `vertex_offset` rebases them onto the
//! section. Sections no longer store indices of their own, which were about a
//! quarter of terrain memory and upload bandwidth.

use eternal_rhi as rhi;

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
    /// Eternal: copies filling device-local buffers that the GPU may still
    /// be running, each with its staging buffer, freed once it has.
    uploads: Vec<Upload>,
}

/// A fill the CPU didn't wait for.
struct Upload {
    staging: rhi::backend::Buffer,
    submission: rhi::backend::Submission,
}

impl QuadIndices {
    /// In device memory, filled through a staging copy, where the arenas are
    /// (`device_local`); else host memory, written directly.
    pub fn new(device: &rhi::backend::Device, device_local: bool) -> Self {
        let mut uploads = Vec::new();
        let buffer = make(device, device_local, INITIAL_QUADS, &mut uploads);
        Self {
            buffer: Some(buffer),
            quads: INITIAL_QUADS,
            device_local,
            uploads,
        }
    }

    /// Grows to reach `quads`. Returns the buffer it replaced, which a frame
    /// in flight may still bind: the caller frees it once none do.
    ///
    /// Eternal: growing never waits for the GPU. The new buffer's fill is
    /// queued ahead of every later frame, which its closing barrier orders
    /// before their index reads, so it is drawn from at once.
    #[must_use]
    pub fn ensure(
        &mut self,
        device: &rhi::backend::Device,
        quads: u32,
    ) -> Option<rhi::backend::Buffer> {
        self.free_finished(device);
        if quads <= self.quads {
            return None;
        }
        let quads = quads.next_power_of_two();
        tracing::debug!("Growing the shared quad index buffer to {quads} quads");
        let grown = make(device, self.device_local, quads, &mut self.uploads);
        self.quads = quads;
        self.buffer.replace(grown)
    }

    pub fn handle(&self) -> rhi::backend::BufferHandle {
        self.buffer
            .as_ref()
            .expect("the quad index buffer is drawn from only while it lives")
            .handle()
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        for upload in self.uploads.drain(..) {
            upload.submission.destroy(device);
            upload.staging.destroy(device);
        }
        if let Some(buffer) = self.buffer.take() {
            buffer.destroy(device);
        }
    }

    /// Frees the staging of every fill the GPU has run.
    fn free_finished(&mut self, device: &rhi::backend::Device) {
        if self.uploads.is_empty() {
            return;
        }
        let (done, running): (Vec<_>, Vec<_>) = self
            .uploads
            .drain(..)
            .partition(|upload| upload.submission.is_done(device));
        self.uploads = running;
        for upload in done {
            upload.submission.destroy(device);
            upload.staging.destroy(device);
        }
    }
}

/// A buffer holding the indices of `quads` quads. A device-local one is
/// filled by a copy queued now and left in `uploads`.
fn make(
    device: &rhi::backend::Device,
    device_local: bool,
    quads: u32,
    uploads: &mut Vec<Upload>,
) -> rhi::backend::Buffer {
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
    let mut staging = rhi::backend::Buffer::new(
        device,
        "quad_indices_upload",
        size,
        rhi::BufferUsages::COPY_SRC,
        rhi::MemoryLocation::staging(),
    );
    staging.write(bytes);
    let submission = device
        .try_submit_unwaited(|encoder| {
            encoder.copy_buffer(
                staging.handle(),
                buffer.handle(),
                &[rhi::BufferCopy {
                    src_offset: 0,
                    dst_offset: 0,
                    size,
                }],
            );
            // Later frames are later in submission order, so this barrier
            // covers their index reads without a semaphore.
            encoder.transition_buffers(rhi::BufferUse::CopyDst, rhi::BufferUse::DrawInput);
        })
        .unwrap_or_else(|error| panic!("{error}"));
    uploads.push(Upload {
        staging,
        submission,
    });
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

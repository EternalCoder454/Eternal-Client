//! Eternal: what the shader keys ask of the renderer about the selected pack.

use super::Renderer;

/// Where the selected shader pack stands.
#[derive(Debug, PartialEq, Eq)]
pub enum PackStatus {
    /// Drawing with the pack.
    Ready,
    /// Opened or compiling; the world draws without it for now.
    Pending,
    /// It could not be opened or built.
    Failed(String),
}

impl Renderer {
    /// Forgets the last failure, before a reload or a switch-on.
    pub fn clear_pack_error(&mut self) {
        self.pack_error = None;
    }

    /// Eternal: what the last resource reload gave up, once.
    pub fn take_resource_warning(&mut self) -> Option<String> {
        self.resource_warning.take()
    }

    /// Records why the pack could not be opened.
    pub fn note_pack_error(&mut self, error: String) {
        self.pack_error = Some(error);
    }

    pub fn pack_status(&self) -> PackStatus {
        if let Some(error) = &self.pack_error {
            return PackStatus::Failed(error.clone());
        }
        match &self.shader_pack {
            Some((_, Some(_))) => PackStatus::Ready,
            _ => PackStatus::Pending,
        }
    }
}

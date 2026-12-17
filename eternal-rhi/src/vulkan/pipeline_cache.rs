//! Eternal: a Vulkan pipeline cache kept on disk between runs, so a start
//! after the first takes its pipelines from the cache instead of having the
//! driver compile every shader again (what Sodium's and Iris's users get
//! from the driver's own shader cache, where there is one, and every driver
//! gets from this). A cache from another GPU or driver is left unread.

use std::path::PathBuf;
use std::sync::OnceLock;

use pyronyx::vk;

static DIR: OnceLock<PathBuf> = OnceLock::new();

/// `VkPipelineCacheHeaderVersionOne`'s length.
const HEADER_LEN: usize = 32;

/// Where the cache lives; set once at startup, before the device exists.
pub fn set_dir(dir: PathBuf) {
    let _ = DIR.set(dir);
}

fn path() -> Option<PathBuf> {
    DIR.get().map(|dir| dir.join("vulkan_pipelines.bin"))
}

/// Whether `data` begins with the header this device writes: version one,
/// its vendor, its device and its cache UUID.
fn header_matches(data: &[u8], vendor: u32, device: u32, uuid: &[u8; 16]) -> bool {
    let word = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().expect("four bytes"));
    data.len() >= HEADER_LEN
        && word(0) as usize >= HEADER_LEN
        && word(4) == 1
        && word(8) == vendor
        && word(12) == device
        && data[16..32] == uuid[..]
}

/// The device's cache, filled from disk when the saved one is this GPU's.
pub(super) fn load(
    raw: &vk::Device,
    properties: &vk::PhysicalDeviceProperties,
) -> vk::PipelineCache {
    let saved = path()
        .and_then(|path| std::fs::read(path).ok())
        .filter(|data| {
            header_matches(
                data,
                properties.vendor_id,
                properties.device_id,
                &properties.pipeline_cache_uuid,
            )
        })
        .unwrap_or_default();
    let info = vk::PipelineCacheCreateInfo {
        initial_data_size: saved.len(),
        initial_data: saved.as_ptr().cast(),
        ..Default::default()
    };
    raw.create_pipeline_cache(&info, None)
        .or_else(|_| raw.create_pipeline_cache(&vk::PipelineCacheCreateInfo::default(), None))
        .inspect(|_| {
            if !saved.is_empty() {
                tracing::info!(
                    "Pipeline cache: {} KiB from the last run",
                    saved.len() / 1024
                );
            }
        })
        .unwrap_or(vk::PipelineCache::null())
}

/// Writes the cache out, through a temporary file so a crash halfway leaves
/// the last one whole.
pub(super) fn save(raw: &vk::Device, cache: vk::PipelineCache) {
    if cache == vk::PipelineCache::null() {
        return;
    }
    let (Some(path), Ok(data)) = (path(), raw.get_pipeline_cache_data(cache)) else {
        return;
    };
    if data.len() <= HEADER_LEN {
        return;
    }
    // Eternal: a temporary file per process, so two games closing together
    // can't interleave one file; the last rename wins with a whole cache.
    let temp = path.with_extension(format!("tmp{}", std::process::id()));
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&temp, &data))
        .and_then(|()| std::fs::rename(&temp, &path));
    if let Err(e) = written {
        tracing::warn!(
            "Couldn't save the pipeline cache to {}: {e}",
            path.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_devices_cache_is_read() {
        let uuid = [7; 16];
        let mut data = Vec::new();
        for word in [32u32, 1, 0x1002, 0x744c] {
            data.extend(word.to_le_bytes());
        }
        data.extend(uuid);
        data.extend([0; 100]);
        assert!(header_matches(&data, 0x1002, 0x744c, &uuid));
        assert!(!header_matches(&data, 0x10de, 0x744c, &uuid));
        assert!(!header_matches(&data, 0x1002, 0x744c, &[8; 16]));
        assert!(!header_matches(&data[..20], 0x1002, 0x744c, &uuid));
    }
}

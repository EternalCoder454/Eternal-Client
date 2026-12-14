//! Game textures as GPUI images.
//!
//! A [`sprite`] is a 1x1 placeholder image whose id maps to a tag the host
//! chose. GPUI lays it out, clips and orders it like any image; when it is
//! painted the host draws its own texture for the tag in its place
//! (nine-sliced, nearest-filtered, from the game's sprite atlas).

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use gpui::{ImageId, RenderImage};
use parking_lot::Mutex;

static TAGS: LazyLock<Mutex<HashMap<ImageId, u32>>> = LazyLock::new(Mutex::default);
static IMAGES: LazyLock<Mutex<HashMap<u32, Arc<RenderImage>>>> = LazyLock::new(Mutex::default);

/// The image standing for `tag`, made once per tag.
pub fn sprite(tag: u32) -> Arc<RenderImage> {
    IMAGES
        .lock()
        .entry(tag)
        .or_insert_with(|| {
            let pixel = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 255]));
            let image = Arc::new(RenderImage::new([image::Frame::new(pixel)]));
            TAGS.lock().insert(image.id, tag);
            image
        })
        .clone()
}

pub(crate) fn tag(id: ImageId) -> Option<u32> {
    TAGS.lock().get(&id).copied()
}

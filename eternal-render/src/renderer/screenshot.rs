use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use super::{rhi, util};

/// A capture whose GPU copy was recorded during a given frame; its host
/// readback runs once that frame's fence signals (see
/// `Renderer::render_frame`), so the staging buffer is provably done being
/// written by then.
struct PendingCapture {
    frame: usize,
    buffer: rhi::backend::Buffer,
    width: u32,
    height: u32,
    bgra: bool,
    target: Option<PathBuf>,
    /// Eternal: a world's 64x64 `icon.png`, not a screenshot.
    icon: bool,
}

/// Vanilla F2 (`Screenshot.grab`): copies the presented swapchain image into a
/// host buffer, then encodes a PNG off-thread.
pub struct ScreenshotCapture {
    armed: bool,
    /// Where the armed capture goes instead of `screenshots/<timestamp>.png`.
    target: Option<PathBuf>,
    /// Eternal: the armed capture is a world icon.
    icon: bool,
    pending: Vec<PendingCapture>,
    /// Encodes spawned but not yet drained from `result_rx`.
    in_flight: u32,
    game_dir: PathBuf,
    result_tx: Sender<Result<String, String>>,
    result_rx: Receiver<Result<String, String>>,
}

impl ScreenshotCapture {
    pub fn new(game_dir: PathBuf) -> Self {
        let (result_tx, result_rx) = channel();
        Self {
            armed: false,
            target: None,
            icon: false,
            pending: Vec::new(),
            in_flight: 0,
            game_dir,
            result_tx,
            result_rx,
        }
    }

    /// Arm a one-shot capture; recorded on the next presented frame.
    pub fn arm(&mut self) {
        self.armed = true;
    }

    /// [`ScreenshotCapture::arm`], writing the PNG to `path`.
    #[cfg(feature = "test-harness")]
    pub fn arm_to(&mut self, path: PathBuf) {
        self.armed = true;
        self.target = Some(path);
    }

    /// Eternal: vanilla `GameRenderer.takeAutoScreenshot`: the next frame's
    /// middle, square, shrunk to 64x64 and written to `path` as a world's
    /// icon. Nothing is said in chat.
    pub fn arm_icon(&mut self, path: PathBuf) {
        self.armed = true;
        self.target = Some(path);
        self.icon = true;
    }

    /// Eternal: a capture waits for the next presented frame.
    pub fn armed(&self) -> bool {
        self.armed
    }

    /// A capture is somewhere between armed and written to disk; drives the
    /// HUD saving indicator.
    pub fn saving(&self) -> bool {
        self.armed || !self.pending.is_empty() || self.in_flight > 0
    }

    /// Drain completed captures: `Ok(bare filename)` or `Err(message)`.
    /// World icons count as done here but say nothing.
    pub fn drain_results(&mut self) -> Vec<Result<String, String>> {
        let results: Vec<_> = self.result_rx.try_iter().collect();
        self.in_flight = self.in_flight.saturating_sub(results.len() as u32);
        results
            .into_iter()
            .filter(|r| !matches!(r, Ok(name) if name.is_empty()))
            .collect()
    }

    /// If armed, record the image->buffer copy into `encoder` after the final
    /// render pass, while the image is ready to present, and hand it back to
    /// present after. Eternal: `held` is how the image is held then
    /// (presenting, or a copy's source for an offscreen frame).
    #[allow(clippy::too_many_arguments)]
    pub fn record_if_armed(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        image: rhi::backend::TextureHandle,
        held: rhi::TextureUse,
        extent: rhi::Extent,
        bgra: bool,
        copyable: bool,
    ) {
        if !self.armed {
            return;
        }
        self.armed = false;
        let icon = std::mem::take(&mut self.icon);
        // Eternal: a driver whose window images can't be copied from.
        if !copyable {
            if icon {
                self.target = None;
                return;
            }
            self.in_flight += 1;
            let _ = self.result_tx.send(Err(
                "This graphics driver can't copy the screen for a screenshot".into(),
            ));
            return;
        }

        let size = u64::from(extent.width) * u64::from(extent.height) * 4;
        let buffer = rhi::backend::Buffer::new(
            device,
            "screenshot_readback",
            size,
            rhi::BufferUsages::COPY_DST,
            rhi::MemoryLocation::Readback,
        );
        encoder.transition_textures(&[rhi::backend::TextureTransition::color(
            image,
            held,
            rhi::TextureUse::CopySrc,
        )]);

        encoder.copy_texture_to_buffer(
            image,
            buffer.handle(),
            &util::layer_copies(extent.width, extent.height, 1, 0),
        );

        encoder.transition_textures(&[rhi::backend::TextureTransition::color(
            image,
            rhi::TextureUse::CopySrc,
            held,
        )]);
        // Makes the copy visible to the mapped host read that follows the frame
        // fence; without the HOST stage that read races the copy.
        encoder.transition_buffers(rhi::BufferUse::CopyDst, rhi::BufferUse::HostRead);

        self.pending.push(PendingCapture {
            frame,
            buffer,
            width: extent.width,
            height: extent.height,
            bgra,
            target: self.target.take(),
            icon,
        });
    }

    /// Read back and encode any capture recorded for this frame index (its
    /// fence has just signalled). Called from the per-frame fence wait, not
    /// idle-wait.
    pub fn collect_ready(&mut self, frame: usize, device: &rhi::backend::Device) {
        let mut i = 0;
        while i < self.pending.len() {
            let cap = &mut self.pending[i];
            let px_bytes = cap.width as usize * cap.height as usize * 4;
            let pixels =
                (cap.frame == frame).then(|| cap.buffer.read(|bytes| bytes[..px_bytes].to_vec()));
            match pixels {
                Some(pixels) => {
                    let cap = self.pending.remove(i);
                    self.spawn_encode(cap, pixels, device);
                }
                None => i += 1,
            }
        }
    }

    fn spawn_encode(
        &mut self,
        cap: PendingCapture,
        pixels: Vec<u8>,
        device: &rhi::backend::Device,
    ) {
        self.in_flight += 1;
        cap.buffer.destroy(device);

        let tx = self.result_tx.clone();
        let (w, h, bgra) = (cap.width, cap.height, cap.bgra);
        let dir = self.game_dir.join("screenshots");
        let target = cap.target;
        if cap.icon {
            std::thread::spawn(move || {
                if let Some(path) = target
                    && let Err(e) = write_icon(&pixels, w, h, bgra, &path)
                {
                    tracing::warn!("Couldn't save the world's icon: {e}");
                }
                let _ = tx.send(Ok(String::new()));
            });
            return;
        }
        std::thread::spawn(move || {
            // Eternal: "Saved screenshot" as soon as the file is written; the
            // clipboard copy (a second PNG encode on Linux) comes after.
            match encode_and_write(&pixels, w, h, bgra, &dir, target) {
                Ok((name, clipboard)) => {
                    let _ = tx.send(Ok(name));
                    if let Some(rgb) = clipboard {
                        copy_to_clipboard(&rgb, w, h);
                    }
                }
                Err(error) => {
                    let _ = tx.send(Err(error));
                }
            }
        });
    }

    /// Free any buffers still awaiting readback (renderer teardown, after
    /// idle).
    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        for cap in self.pending.drain(..) {
            cap.buffer.destroy(device);
        }
    }
}

/// Vanilla `GameRenderer.takeAutoScreenshot`: the frame's centred square,
/// averaged down to 64x64.
fn write_icon(
    pixels: &[u8],
    width: u32,
    height: u32,
    bgra: bool,
    path: &Path,
) -> Result<(), String> {
    const SIZE: usize = 64;
    let (w, h) = (width as usize, height as usize);
    let side = w.min(h);
    if side < SIZE {
        return Err("the frame is too small".into());
    }
    let (x0, y0) = ((w - side) / 2, (h - side) / 2);
    let mut rgb = vec![0u8; SIZE * SIZE * 3];
    for oy in 0..SIZE {
        let (sy0, sy1) = (y0 + oy * side / SIZE, y0 + (oy + 1) * side / SIZE);
        for ox in 0..SIZE {
            let (sx0, sx1) = (x0 + ox * side / SIZE, x0 + (ox + 1) * side / SIZE);
            let mut sum = [0u32; 3];
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let i = (sy * w + sx) * 4;
                    let px = &pixels[i..i + 4];
                    let (r, g, b) = if bgra {
                        (px[2], px[1], px[0])
                    } else {
                        (px[0], px[1], px[2])
                    };
                    sum[0] += u32::from(r);
                    sum[1] += u32::from(g);
                    sum[2] += u32::from(b);
                }
            }
            let n = ((sy1 - sy0) * (sx1 - sx0)).max(1) as u32;
            let o = (oy * SIZE + ox) * 3;
            for c in 0..3 {
                rgb[o + c] = (sum[c] / n) as u8;
            }
        }
    }
    // Written beside, then moved in, so the world list never reads half.
    let temp = path.with_extension("png.tmp");
    write_png(&temp, &rgb, SIZE as u32, SIZE as u32)?;
    std::fs::rename(&temp, path).map_err(|e| e.to_string())
}

fn encode_and_write(
    pixels: &[u8],
    width: u32,
    height: u32,
    bgra: bool,
    dir: &Path,
    target: Option<PathBuf>,
) -> Result<(String, Option<Vec<u8>>), String> {
    // Vanilla screenshots are opaque RGB; drop alpha and reorder BGRA if
    // needed.
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for px in pixels.as_chunks::<4>().0 {
        if bgra {
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        } else {
            rgb.extend_from_slice(&[px[0], px[1], px[2]]);
        }
    }

    let (path, name, by_hand) = match target {
        Some(path) => {
            let name = path.display().to_string();
            (path, name, false)
        }
        None => {
            let (path, name) = next_filename(dir)?;
            (path, name, true)
        }
    };
    write_png(&path, &rgb, width, height)?;
    // Eternal: an F2 screenshot lands on the clipboard too (by the caller,
    // after the save is announced).
    Ok((name, by_hand.then_some(rgb)))
}

/// Eternal: puts the screenshot on the system clipboard as an image. The
/// clipboard stays alive for the game's life: on X11 the data is served
/// from this process, and would go with it.
#[cfg(not(mobile))]
fn copy_to_clipboard(rgb: &[u8], width: u32, height: u32) {
    static CLIPBOARD: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);
    let mut rgba = Vec::with_capacity(rgb.len() / 3 * 4);
    for px in rgb.as_chunks::<3>().0 {
        rgba.extend_from_slice(&[px[0], px[1], px[2], 0xFF]);
    }
    let image = arboard::ImageData {
        width: width as usize,
        height: height as usize,
        bytes: rgba.into(),
    };
    let mut clipboard = CLIPBOARD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if clipboard.is_none() {
        match arboard::Clipboard::new() {
            Ok(new) => *clipboard = Some(new),
            Err(error) => {
                tracing::warn!("Couldn't copy the screenshot: {error}");
                return;
            }
        }
    }
    if let Some(Err(error)) = clipboard.as_mut().map(|cb| cb.set_image(image)) {
        tracing::warn!("Couldn't copy the screenshot: {error}");
    }
}

#[cfg(mobile)]
fn copy_to_clipboard(_rgb: &[u8], _width: u32, _height: u32) {}

/// `Screenshot.getFile`: `<game dir>/screenshots/<timestamp>.png`; on
/// collision the counter starts at 2 (`name.png`, `name_2.png`, ...).
fn next_filename(dir: &Path) -> Result<(PathBuf, String), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;

    let stamp = timestamp();
    let mut n = 1u32;
    loop {
        let name = if n == 1 {
            format!("{stamp}.png")
        } else {
            format!("{stamp}_{n}.png")
        };
        let path = dir.join(&name);
        if !path.exists() {
            return Ok((path, name));
        }
        n += 1;
    }
}

fn timestamp() -> String {
    let now = eternal_world::local_time::now();
    now.format(time::macros::format_description!(
        "[year]-[month]-[day]_[hour].[minute].[second]"
    ))
    .unwrap_or_else(|_| "screenshot".into())
}

fn write_png(path: &Path, rgb: &[u8], width: u32, height: u32) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    // Eternal: still lossless. `Best` took 4.7 s for a 4K screenshot and
    // `Fast` (fdeflate) 43 ms, for files about a third bigger.
    encoder.set_compression(png::Compression::Fast);
    encoder.set_adaptive_filter(png::AdaptiveFilterType::Adaptive);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgb).map_err(|e| e.to_string())?;
    Ok(())
}

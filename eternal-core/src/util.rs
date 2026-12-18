//! Small shared utilities.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Java's `Math.signum` / `Mth.sign` per component: 0 stays 0, where Rust's
/// `signum` gives 1.
pub fn java_signum(v: glam::DVec3) -> glam::DVec3 {
    v.map(|c| if c == 0.0 { 0.0 } else { c.signum() })
}

/// Vanilla `Vec3.normalize`: zero below a length of `1.0E-5f`.
pub fn java_normalize(v: glam::DVec3) -> glam::DVec3 {
    let length = v.length();
    if length < f64::from(1.0e-5_f32) {
        glam::DVec3::ZERO
    } else {
        v / length
    }
}

/// Vanilla `Mth.clampedLerp`.
pub fn clamped_lerp(factor: f32, min: f32, max: f32) -> f32 {
    if factor < 0.0 {
        min
    } else if factor > 1.0 {
        max
    } else {
        min + factor * (max - min)
    }
}

/// Java `java.util.Random` (`LegacyRandomSource`) reimplementation: a 48-bit
/// LCG matching the JVM bit-for-bit so seeded sequences line up with vanilla.
///
/// TODO: `renderer/pipelines/{weather,sky}.rs` and `renderer/chunk/mesher.rs`
/// each carry a private copy of this; unify them onto this type.
pub struct JavaRandom {
    seed: u64,
}

impl JavaRandom {
    const MULTIPLIER: u64 = 0x5DEECE66D;
    const INCREMENT: u64 = 0xB;
    const MASK: u64 = (1 << 48) - 1;

    pub fn new(seed: i64) -> Self {
        let mut rng = Self { seed: 0 };
        rng.set_seed(seed);
        rng
    }

    /// A time-seeded instance, for vanilla's unseeded `RandomSource.create()`
    /// uses where the exact sequence doesn't matter.
    pub fn from_time() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as i64 + d.as_secs() as i64)
            .unwrap_or(0);
        Self::new(nanos)
    }

    /// Matches `Random.setSeed`: scrambles with the multiplier before use.
    pub fn set_seed(&mut self, seed: i64) {
        self.seed = (seed as u64 ^ Self::MULTIPLIER) & Self::MASK;
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = self
            .seed
            .wrapping_mul(Self::MULTIPLIER)
            .wrapping_add(Self::INCREMENT)
            & Self::MASK;
        (self.seed >> (48 - bits)) as i32
    }

    /// Matches `Random.nextLong`.
    pub fn next_long(&mut self) -> i64 {
        (i64::from(self.next(32)) << 32).wrapping_add(i64::from(self.next(32)))
    }

    /// Matches `Random.nextFloat`: `next(24) / 2^24`, in `[0, 1)`.
    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1u32 << 24) as f32
    }

    /// Matches `Random.nextInt(int)`, in `[0, bound)`.
    pub fn next_int(&mut self, bound: i32) -> i32 {
        assert!(bound > 0);
        if bound & (bound - 1) == 0 {
            return ((bound as i64).wrapping_mul(self.next(31) as i64) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let val = bits % bound;
            // Java relies on int overflow here to reject biased samples.
            if bits.wrapping_sub(val).wrapping_add(bound - 1) >= 0 {
                return val;
            }
        }
    }
}

/// `f` over `items` on every core, the results in `items`' order. For work
/// that waits on the disk: cold file opens wait on it and the virus scanner,
/// not the CPU.
pub fn parallel_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = crate::cores::available_parallelism().min(16);
    let chunk = items.len().div_ceil(threads).max(1);
    let f = &f;
    std::thread::scope(|scope| {
        let workers: Vec<_> = items
            .chunks(chunk)
            .map(|chunk| scope.spawn(move || chunk.iter().map(f).collect::<Vec<_>>()))
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("parallel_map worker panicked"))
            .collect()
    })
}

/// Writes `bytes` to a temp sibling and renames it over `path`, so a reader
/// only ever sees the old or the new file, never a truncated one. No fsync,
/// like vanilla `Options.save`.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // Write through a symlink instead of replacing it with a plain file.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // Per-process name so two clients on one game dir don't truncate each
    // other's in-flight temp file.
    let mut tmp = target.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let result = fs::File::create(&tmp)
        .and_then(|mut file| file.write_all(bytes))
        .and_then(|()| rename_retrying(&tmp, &target));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Eternal: `fs::rename`, retried on Windows while another program holds
/// the target open for a moment: antivirus scanners and the search indexer
/// open files just written, and replacing one then fails with access denied
/// or a sharing violation. About half a second in all, then the error.
pub fn rename_retrying(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        const ACCESS_DENIED: i32 = 5;
        const SHARING_VIOLATION: i32 = 32;
        const LOCK_VIOLATION: i32 = 33;
        let mut wait = std::time::Duration::from_millis(10);
        for _ in 0..6 {
            match fs::rename(from, to) {
                Err(error)
                    if matches!(
                        error.raw_os_error(),
                        Some(ACCESS_DENIED | SHARING_VIOLATION | LOCK_VIOLATION)
                    ) =>
                {
                    std::thread::sleep(wait);
                    wait *= 2;
                }
                result => return result,
            }
        }
    }
    fs::rename(from, to)
}

/// `rx`'s next message from a worker thread, `None` while none waits. The
/// thread only ends early by panicking, so this panics with `gone` then and
/// the game goes down with it.
pub fn try_recv_live<T>(rx: &crossbeam_channel::Receiver<T>, gone: &str) -> Option<T> {
    match rx.try_recv() {
        Ok(message) => Some(message),
        Err(crossbeam_channel::TryRecvError::Empty) => None,
        Err(crossbeam_channel::TryRecvError::Disconnected) => panic!("{gone}"),
    }
}

/// The mean of the largest `1/per` of `sorted` (ascending), at least one
/// value: the "1% low" of frame times when `per` is 100.
pub fn slowest_mean(sorted: &[f32], per: usize) -> f32 {
    let slowest = &sorted[sorted.len() - sorted.len().div_ceil(per)..];
    slowest.iter().sum::<f32>() / slowest.len() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_temp_dir(label: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("pomme_{label}_{}_{}", std::process::id(), nonce))
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn write_atomic_replaces_and_leaves_no_temp() {
        let dir = test_temp_dir("write_atomic");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("options.json");
        write_atomic(&path, b"first").unwrap();
        write_atomic(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(entries(&dir), ["options.json"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_atomic_failure_removes_temp() {
        let dir = test_temp_dir("write_atomic_failure");
        // Renaming a file over a directory fails on every OS.
        let target = dir.join("options.json");
        fs::create_dir_all(&target).unwrap();
        assert!(write_atomic(&target, b"x").is_err());
        assert_eq!(entries(&dir), ["options.json"]);
        let _ = fs::remove_dir_all(&dir);
    }
}

/// Vanilla `Mth.SIN`'s scale: 65536 samples per turn.
const SIN_SCALE: f64 = 10_430.378_350_470_453;

/// Vanilla `Mth.SIN`: 65536 samples of one turn, in its own division form.
static SIN: std::sync::LazyLock<Box<[f32]>> = std::sync::LazyLock::new(|| {
    (0..65536)
        .map(|i| (f64::from(i) / SIN_SCALE).sin() as f32)
        .collect()
});

/// Vanilla `Mth.sin`, the table lookup.
pub fn mth_sin(angle: f32) -> f32 {
    let index = ((f64::from(angle) * SIN_SCALE) as i64 & 0xFFFF) as usize;
    SIN[index]
}

/// Vanilla `Mth.cos`, the table lookup a quarter turn on.
pub fn mth_cos(angle: f32) -> f32 {
    let index = ((f64::from(angle) * SIN_SCALE + 16_384.0) as i64 & 0xFFFF) as usize;
    SIN[index]
}

/// Vanilla `Mth.wrapDegrees` for floats: into [-180, 180).
pub fn wrap_degrees(deg: f32) -> f32 {
    let mut d = deg % 360.0;
    if d >= 180.0 {
        d -= 360.0;
    }
    if d < -180.0 {
        d += 360.0;
    }
    d
}

/// A [0, 1] value as a 16-bit unorm.
pub fn unorm_to_u16(x: f32) -> u16 {
    (x.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
}

/// A texture coordinate pair as 16-bit unorms.
pub fn pack_uv(u: f32, v: f32) -> [u16; 2] {
    [unorm_to_u16(u), unorm_to_u16(v)]
}

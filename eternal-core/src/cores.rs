//! Eternal: keeping the game on a hybrid CPU's performance cores.
//!
//! On Intel's hybrid CPUs (P-cores and E-cores) Linux kept moving the main
//! thread onto E-cores: a thread that sleeps thousands of times a second
//! looks light to the scheduler. Measured on an 8P+16E CPU, busy lobby
//! (2026-12-18): 900 fps with a 1% low of 215 left alone, 1,940 fps with
//! a 1% low of 1,290 on the P-cores.
//!
//! [`keep_on_performance_cores`] runs first thing in `main`, so every thread
//! spawned after it starts on the P-cores too; the background workers that
//! lower their own priority call [`release_to_all_cores`], so meshing and
//! distant terrain still use every core. Elsewhere (Windows schedules
//! foreground games onto P-cores itself, and non-hybrid CPUs have nothing to
//! choose) both do nothing. `ETERNAL_PERF_OFF=core_pin` turns it off, to
//! compare.
//!
//! Measured (2026-12-18, 8P+16E, Linux, gamescope headless; the PC ran at
//! about half its afternoon speed, so compare pairs only): busy lobby 944
//! -> 1,925 fps, 1% low 222 -> 1,222; flying over new terrain 3,890 ->
//! 5,030, 1% low 710 -> 1,000. The one loss: singleplayer standing still at
//! 2,400 fps, 1% low 450, fell to about 1,800 (1% low up to 540). There the
//! game waits each frame for the compositor to hand back an image, and the
//! compositor, which the game can't move, ran on the E-cores; with the
//! compositor on the P-cores too it ran at 3,600 fps, 1% low 830. Sending
//! the background workers to the E-cores only did no better than letting
//! them use every core, and crowds the compositor, so they use every core.

/// The CPUs the kernel lists as performance cores on a hybrid CPU.
#[cfg(target_os = "linux")]
const PERFORMANCE_CPUS: &str = "/sys/devices/cpu_core/cpus";

/// Bits in glibc's `cpu_set_t`: 1024 CPUs.
#[cfg(target_os = "linux")]
const MASK_WORDS: usize = 16;

#[cfg(target_os = "linux")]
type Mask = [u64; MASK_WORDS];

/// The process's CPUs before [`keep_on_performance_cores`] narrowed them,
/// which [`release_to_all_cores`] restores; unset when nothing was narrowed.
#[cfg(target_os = "linux")]
static ORIGINAL: std::sync::OnceLock<Mask> = std::sync::OnceLock::new();

/// The performance cores the game was kept on, as the kernel lists them.
static PINNED: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The performance cores [`keep_on_performance_cores`] kept the game on, as
/// a kernel CPU list, for the log.
pub fn pinned() -> Option<&'static str> {
    PINNED.get().map(String::as_str)
}

#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn sched_getaffinity(pid: i32, cpusetsize: usize, mask: *mut u64) -> i32;
    fn sched_setaffinity(pid: i32, cpusetsize: usize, mask: *const u64) -> i32;
}

/// The CPUs in a kernel CPU list such as `0-7,16,18-19`; `None` when it
/// doesn't parse.
#[cfg(any(target_os = "linux", test))]
fn parse_cpu_list(list: &str) -> Option<Vec<usize>> {
    let mut cpus = Vec::new();
    for part in list.trim().split(',').filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b): (usize, usize) = (a.parse().ok()?, b.parse().ok()?);
                if b < a {
                    return None;
                }
                cpus.extend(a..=b);
            }
            None => cpus.push(part.parse().ok()?),
        }
    }
    Some(cpus)
}

/// `mask` narrowed to `cpus`, or `None` when that leaves nothing or changes
/// nothing.
#[cfg(any(target_os = "linux", test))]
fn narrowed(mask: &[u64; 16], cpus: &[usize]) -> Option<[u64; 16]> {
    let mut keep = [0u64; 16];
    for &cpu in cpus.iter().filter(|&&cpu| cpu < 16 * 64) {
        keep[cpu / 64] |= 1 << (cpu % 64);
    }
    let out: [u64; 16] = std::array::from_fn(|i| mask[i] & keep[i]);
    (out.iter().any(|&w| w != 0) && out != *mask).then_some(out)
}

/// Keeps the calling thread, and every thread it spawns from now on, on
/// the CPU's performance cores, if it has both kinds. The cores it was
/// narrowed to, as a kernel CPU list, or `None` when nothing changed.
#[cfg(target_os = "linux")]
pub fn keep_on_performance_cores() -> Option<String> {
    let off = std::env::var("ETERNAL_PERF_OFF").unwrap_or_default();
    if off.split(',').any(|name| name.trim() == "core_pin") {
        return None;
    }
    let list = std::fs::read_to_string(PERFORMANCE_CPUS).ok()?;
    let cpus = parse_cpu_list(&list)?;
    let mut mask: Mask = [0; MASK_WORDS];
    // SAFETY: `mask` is a `cpu_set_t`-sized buffer the kernel fills.
    if unsafe { sched_getaffinity(0, size_of::<Mask>(), mask.as_mut_ptr()) } != 0 {
        return None;
    }
    let pinned = narrowed(&mask, &cpus)?;
    // SAFETY: as above; `pid` 0 is the calling thread.
    if unsafe { sched_setaffinity(0, size_of::<Mask>(), pinned.as_ptr()) } != 0 {
        return None;
    }
    let _ = ORIGINAL.set(mask);
    let _ = PINNED.set(list.trim().to_owned());
    Some(list.trim().to_owned())
}

#[cfg(not(target_os = "linux"))]
pub fn keep_on_performance_cores() -> Option<String> {
    None
}

/// Lets the calling thread run on every core the process had before
/// [`keep_on_performance_cores`], for background workers that lower their
/// own priority.
#[cfg(target_os = "linux")]
pub fn release_to_all_cores() {
    if let Some(mask) = ORIGINAL.get() {
        // SAFETY: a `cpu_set_t`-sized mask; `pid` 0 is the calling thread.
        unsafe {
            sched_setaffinity(0, size_of::<Mask>(), mask.as_ptr());
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn release_to_all_cores() {}

/// `std::thread::available_parallelism`, but counting every core the
/// process had before [`keep_on_performance_cores`]: the standard one counts
/// only the calling thread's cores, so a pool sized from a kept thread
/// would get half its workers.
pub fn available_parallelism() -> usize {
    #[cfg(target_os = "linux")]
    if let Some(mask) = ORIGINAL.get() {
        return mask
            .iter()
            .map(|w| w.count_ones() as usize)
            .sum::<usize>()
            .max(1);
    }
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_lists_parse_as_the_kernel_writes_them() {
        assert_eq!(parse_cpu_list("0-3\n"), Some(vec![0, 1, 2, 3]));
        assert_eq!(parse_cpu_list("0-1,4,6-7"), Some(vec![0, 1, 4, 6, 7]));
        assert_eq!(parse_cpu_list("5"), Some(vec![5]));
        assert_eq!(parse_cpu_list("3-1"), None);
        assert_eq!(parse_cpu_list("x"), None);
    }

    #[test]
    fn a_mask_narrows_to_the_listed_cpus_it_holds() {
        let mut all = [0u64; 16];
        all[0] = u64::from(u32::MAX);
        let p = narrowed(&all, &(0..16).collect::<Vec<_>>()).unwrap();
        assert_eq!(p[0], 0xffff);
        // Already narrow: nothing to change.
        assert_eq!(narrowed(&p, &(0..16).collect::<Vec<_>>()), None);
        // No overlap (a `taskset` onto E-cores only): left alone.
        let mut e = [0u64; 16];
        e[0] = 0xffff_0000;
        assert_eq!(narrowed(&e, &(0..16).collect::<Vec<_>>()), None);
    }
}

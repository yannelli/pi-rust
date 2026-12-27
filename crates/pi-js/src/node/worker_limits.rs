//! A worker's `resourceLimits` as Node reports them. Values left unset take V8's default heap
//! sizes for this machine's memory (`ResourceConstraints::ConfigureDefaults` in V8 12.4).

use std::sync::OnceLock;

const KB: u64 = 1024;
const MB: u64 = 1024 * KB;
const GB: u64 = 1024 * MB;
/// V8's heap page size (`kPageSizeBits` is 18).
const PAGE: u64 = 256 * KB;
/// Node's smallest worker stack (`kStackBufferSize`) and its default.
const MIN_STACK: f64 = 192.0 * 1024.0;
const DEFAULT_STACK_MB: f64 = 4.0;

#[cfg(all(target_pointer_width = "64", not(target_os = "android")))]
const POINTER_MULTIPLIER: u64 = 2;
#[cfg(not(all(target_pointer_width = "64", not(target_os = "android"))))]
const POINTER_MULTIPLIER: u64 = 1;
const HEAP_LIMIT_MULTIPLIER: u64 = POINTER_MULTIPLIER;
const MIN_SEMI_SPACE: u64 = 512 * KB * POINTER_MULTIPLIER;

/// Keep the requested limit visible even when V8 would use its minimum semi-space.
pub(super) fn gc_interval(bytes: usize) -> usize {
    if bytes == 0 { 0 } else { bytes.max(MIN_SEMI_SPACE as usize) }
}

/// Indexes into the limits array, in Node's order.
pub(crate) const YOUNG: usize = 0;
pub(crate) const OLD: usize = 1;
pub(crate) const CODE_RANGE: usize = 2;
pub(crate) const STACK: usize = 3;

fn round_up(value: u64, to: u64) -> u64 {
    value.div_ceil(to) * to
}

/// `Heap::YoungGenerationSizeFromOldGenerationSize`: two semi-spaces plus the new large object space.
fn young_from_old(old: u64) -> u64 {
    let low_memory = old <= 128 * MB * HEAP_LIMIT_MULTIPLIER;
    let ratio = if low_memory { 256 } else { 128 } * HEAP_LIMIT_MULTIPLIER / POINTER_MULTIPLIER;
    let semi_space = (old / ratio).clamp(MIN_SEMI_SPACE, 8 * MB * POINTER_MULTIPLIER);
    round_up(semi_space, PAGE) * 3
}

/// The default young and old generation sizes in bytes for `physical` bytes of memory.
fn default_generations(physical: u64) -> (u64, u64) {
    if physical == 0 {
        return (0, 0);
    }
    let huge = HEAP_LIMIT_MULTIPLIER >= 2 && physical / GB >= 15;
    let max_old = 1024 * HEAP_LIMIT_MULTIPLIER * MB * if huge { 2 } else { 1 };
    let old = (physical / 4 * HEAP_LIMIT_MULTIPLIER).min(max_old).max(128 * HEAP_LIMIT_MULTIPLIER * MB);
    let old = round_up(old, PAGE);
    let heap = old + young_from_old(old);
    // `Heap::GenerationSizesFromHeapSize`: the largest old generation that fits with its young one.
    let (mut lower, mut upper, mut sizes) = (0, heap, (0, 0));
    while lower + 1 < upper {
        let old = lower + (upper - lower) / 2;
        let young = young_from_old(old);
        if old + young <= heap {
            sizes = (young, old);
            lower = old;
        } else {
            upper = old;
        }
    }
    sizes
}

/// The memory Node sizes the heap for: the machine's, or its cgroup's limit when lower.
fn physical_memory() -> u64 {
    let total = super::os::total_memory() as u64;
    match constrained_memory() {
        Some(limit) if limit > 0 => total.min(limit),
        _ => total,
    }
}

#[cfg(target_os = "linux")]
fn constrained_memory() -> Option<u64> {
    let read = |path: String| std::fs::read_to_string(path).ok()?.trim().parse::<u64>().ok();
    let groups = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    if let Some(path) = groups.lines().find_map(|line| line.strip_prefix("0::")) {
        let base = format!("/sys/fs/cgroup{}", path.trim_end_matches('/'));
        let high = read(format!("{base}/memory.high"));
        let max = read(format!("{base}/memory.max"));
        return high.into_iter().chain(max).min();
    }
    let path = groups.lines().find_map(|line| line.split_once(":memory:").map(|(_, path)| path))?;
    read(format!("/sys/fs/cgroup/memory{}/memory.limit_in_bytes", path.trim_end_matches('/')))
        .filter(|&limit| limit < 0x7FFF_FFFF_FFFF_F000)
}

#[cfg(not(target_os = "linux"))]
fn constrained_memory() -> Option<u64> {
    None
}

fn defaults() -> (u64, u64) {
    static DEFAULTS: OnceLock<(u64, u64)> = OnceLock::new();
    *DEFAULTS.get_or_init(|| default_generations(physical_memory()))
}

/// The limits Node stores when the worker is created: what was given (-1 when unset), with the
/// stack size settled.
pub(crate) fn requested(mut limits: [f64; 4]) -> [f64; 4] {
    limits[STACK] = match limits[STACK] {
        stack if stack > 0.0 && stack * MB as f64 >= MIN_STACK => stack,
        stack if stack > 0.0 => MIN_STACK / MB as f64,
        _ => DEFAULT_STACK_MB,
    };
    limits
}

/// The limits the worker runs with, as `worker.resourceLimits` reports them once it started.
pub(crate) fn effective(requested: [f64; 4]) -> [f64; 4] {
    let (young, old) = defaults();
    let pick = |value: f64, default: u64| if value > 0.0 { value } else { default as f64 / MB as f64 };
    [
        pick(requested[YOUNG], young),
        pick(requested[OLD], old),
        if requested[CODE_RANGE] > 0.0 { requested[CODE_RANGE] } else { 0.0 },
        requested[STACK],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_young_generation_keeps_minimum_gc_interval() {
        assert_eq!(gc_interval(0), 0);
        assert_eq!(gc_interval(349), (512 * KB * POINTER_MULTIPLIER) as usize);
        assert_eq!(gc_interval(4 << 20), 4 << 20);
    }

    #[test]
    fn v8_default_heap_sizes() {
        let mb = |(young, old): (u64, u64)| (young / MB, old / MB);
        if POINTER_MULTIPLIER == 2 {
            assert_eq!(mb(default_generations(64 * GB)), (48, 4096));
            assert_eq!(mb(default_generations(8 * GB)), (48, 2048));
            assert_eq!(mb(default_generations(2 * GB)), (24, 1024));
            assert_eq!(mb(default_generations(512 * MB)), (3, 256));
        }
        assert_eq!(default_generations(0), (0, 0));
    }
}

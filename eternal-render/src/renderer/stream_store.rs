//! Eternal: non-temporal ("streaming") stores into the frame's mapped
//! buffers.
//!
//! Per-frame vertex data lives in cached system memory (`HostStream`) that
//! the CPU writes whole each frame and seldom reads again. A plain store
//! first reads its cache line in (read for ownership) and leaves it in cache
//! for the GPU to snoop out; a non-temporal store of a whole line skips the
//! read and goes straight to memory as one write. The bytes are the same.
//! Streamed stores are weakly ordered against later stores, so the thread
//! that made them runs [`store_fence`] before the memory is handed on.

use bytemuck::Pod;

/// A cache line's size on every x86_64 the client runs on.
pub(crate) const LINE: usize = 64;

/// One cache line's bytes, aligned as one.
#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub(crate) struct Line(pub(crate) [u8; LINE]);

/// The 64 bytes at `dst` as `words`, little-endian, in four 16-byte
/// non-temporal stores. Built from values in registers, so nothing goes
/// through the stack: world text's glyph quads are exactly one line.
///
/// # Safety
///
/// `dst` is 16-byte aligned and valid for 64 bytes of writes.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
pub(crate) unsafe fn stream_words(dst: *mut u8, words: [i32; 16]) {
    use std::arch::x86_64::{__m128i, _mm_setr_epi32, _mm_stream_si128};
    let [
        w0,
        w1,
        w2,
        w3,
        w4,
        w5,
        w6,
        w7,
        w8,
        w9,
        w10,
        w11,
        w12,
        w13,
        w14,
        w15,
    ] = words;
    let lanes = dst.cast::<__m128i>();
    // SAFETY: the caller's; SSE2 is part of x86_64's baseline.
    unsafe {
        _mm_stream_si128(lanes, _mm_setr_epi32(w0, w1, w2, w3));
        _mm_stream_si128(lanes.add(1), _mm_setr_epi32(w4, w5, w6, w7));
        _mm_stream_si128(lanes.add(2), _mm_setr_epi32(w8, w9, w10, w11));
        _mm_stream_si128(lanes.add(3), _mm_setr_epi32(w12, w13, w14, w15));
    }
}

/// `line` copied to `dst` in four 16-byte non-temporal stores (plain ones
/// off x86_64).
///
/// # Safety
///
/// `dst` is 64-byte aligned and valid for 64 bytes of writes.
#[inline(always)]
unsafe fn stream_line(dst: *mut u8, line: &Line) {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{__m128i, _mm_load_si128, _mm_stream_si128};
        let src = line.0.as_ptr().cast::<__m128i>();
        let lanes = dst.cast::<__m128i>();
        // SAFETY: `line` is 64-byte aligned, so each of its four lanes is
        // aligned for the loads; `dst` is the caller's; SSE2 is baseline.
        unsafe {
            _mm_stream_si128(lanes, _mm_load_si128(src));
            _mm_stream_si128(lanes.add(1), _mm_load_si128(src.add(1)));
            _mm_stream_si128(lanes.add(2), _mm_load_si128(src.add(2)));
            _mm_stream_si128(lanes.add(3), _mm_load_si128(src.add(3)));
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    // SAFETY: the caller's.
    unsafe {
        dst.cast::<Line>().write(*line);
    };
}

/// Makes this thread's streamed stores visible before later ones: run it
/// after them, before the buffer goes to the GPU or another thread.
#[inline]
pub(crate) fn store_fence() {
    #[cfg(target_arch = "x86_64")]
    #[allow(unused_unsafe)]
    // SAFETY: SSE is part of x86_64's baseline.
    unsafe {
        std::arch::x86_64::_mm_sfence();
    };
}

/// Lines of [`LineWriter`]'s stage: room for a batch of records plus the
/// part line left over from the last.
const STAGE_LINES: usize = 20;
const STAGE_BYTES: usize = STAGE_LINES * LINE;

/// Eternal: records written in order into `dst` from its start, under
/// `stream` through a stage on the stack: each line of `dst` the records
/// fill whole goes out in non-temporal stores, so records of any size (an
/// entity instance is 76 bytes, off the line grid) stream. The bytes before
/// the first whole line and after the last go in plain stores: a
/// neighbouring range, filled on another thread, may share their lines.
/// Without `stream` (or off x86_64) each record is a plain store. Either
/// way `dst` ends up the same.
pub(crate) struct LineWriter<'a, T: Pod> {
    dst: &'a mut [T],
    /// Records written.
    len: usize,
    stream: bool,
    stage: [Line; STAGE_LINES],
    /// The byte of `dst` the stage's first byte stands for: on a line
    /// boundary in memory, so before `dst`'s start (negative) while `dst`
    /// starts mid-line.
    stage_at: isize,
    /// The stage's bytes before this aren't `dst`'s: only while `dst`'s
    /// first, part line is staged.
    valid_from: usize,
    /// The stage's bytes are written up to here.
    cursor: usize,
}

impl<'a, T: Pod> LineWriter<'a, T> {
    pub(crate) fn new(dst: &'a mut [T], stream: bool) -> Self {
        const {
            assert!(size_of::<T>() > 0 && size_of::<T>() <= STAGE_BYTES - LINE);
        }
        let skew = dst.as_ptr() as usize % LINE;
        Self {
            dst,
            len: 0,
            stream: stream && cfg!(target_arch = "x86_64"),
            stage: [Line([0; LINE]); STAGE_LINES],
            stage_at: -(skew as isize),
            valid_from: skew,
            cursor: skew,
        }
    }

    /// Writes `record` into the next slot; past `dst`'s end it panics, as
    /// indexing would.
    #[inline(always)]
    pub(crate) fn push(&mut self, record: T) {
        assert!(self.len < self.dst.len(), "LineWriter past its end");
        if !self.stream {
            self.dst[self.len] = record;
            self.len += 1;
            return;
        }
        // SAFETY: `cursor + size_of::<T>() <= STAGE_BYTES` between pushes:
        // it starts below `LINE`, `flush_lines` leaves it there, and a push
        // that leaves no room for the next flushes; `T` is plain data.
        unsafe {
            self.stage
                .as_mut_ptr()
                .cast::<u8>()
                .add(self.cursor)
                .cast::<T>()
                .write_unaligned(record);
        }
        self.cursor += size_of::<T>();
        self.len += 1;
        if self.cursor + size_of::<T>() > STAGE_BYTES {
            self.flush_lines();
        }
    }

    /// Writes out the stage's whole lines and moves the last, part line
    /// (if any) to its start.
    fn flush_lines(&mut self) {
        let whole = self.cursor / LINE;
        if whole == 0 {
            return;
        }
        for j in 0..whole {
            let at = self.stage_at + (j * LINE) as isize;
            if j == 0 && self.valid_from > 0 {
                // `dst` starts mid-line: the line's start isn't its own.
                self.copy_plain(self.valid_from, LINE);
            } else {
                // SAFETY: line `j` of the stage is whole and stands for
                // `dst`'s bytes `at..at + LINE`, inside `dst`: `at >= 0`
                // (only line 0 starts before `dst`, and it went plain above),
                // and `at + LINE <= stage_at + cursor`, the end of the
                // records written. `stage_at` keeps the stage on `dst`'s
                // lines in memory, so `dst + at` is 64-byte aligned.
                unsafe {
                    let dst = self.dst.as_mut_ptr().cast::<u8>();
                    stream_line(dst.offset(at), &self.stage[j]);
                }
            }
        }
        let rest = self.cursor - whole * LINE;
        if rest > 0 {
            self.stage[0] = self.stage[whole];
        }
        self.stage_at += (whole * LINE) as isize;
        self.valid_from = 0;
        self.cursor = rest;
    }

    /// The stage's bytes `from..to` written to `dst` in plain stores.
    fn copy_plain(&mut self, from: usize, to: usize) {
        let at = self.stage_at + from as isize;
        let dst = self.dst.as_mut_ptr().cast::<u8>();
        // SAFETY: `from >= valid_from` and `to <= cursor`, so the bytes
        // stand for `dst`'s `at..at + (to - from)`, inside the records
        // written; the stage and `dst` don't overlap.
        unsafe {
            std::ptr::copy_nonoverlapping(
                self.stage.as_ptr().cast::<u8>().add(from),
                dst.offset(at),
                to - from,
            );
        }
    }

    /// Writes out what is staged and fences this thread's streamed stores;
    /// the records written.
    pub(crate) fn finish(mut self) -> usize {
        if self.stream {
            self.flush_lines();
            // Under a line now: `dst`'s last, part line, in plain stores.
            if self.cursor > self.valid_from {
                self.copy_plain(self.valid_from, self.cursor);
            }
            store_fence();
        }
        self.len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 76-byte record, as an entity instance is, and a 12-byte one.
    #[derive(Clone, Copy, PartialEq, Debug, bytemuck::Pod, bytemuck::Zeroable)]
    #[repr(C)]
    struct Big([u32; 19]);
    #[derive(Clone, Copy, PartialEq, Debug, bytemuck::Pod, bytemuck::Zeroable)]
    #[repr(C)]
    struct Small([u32; 3]);

    /// Records written from every 4-byte offset into a line-aligned buffer,
    /// streamed and plain, of many lengths; the bytes around them are left
    /// alone.
    fn check<T: Pod + PartialEq + std::fmt::Debug>(make: impl Fn(usize) -> T) {
        let words = size_of::<T>() / 4;
        for offset in 0..LINE / 4 {
            for count in [0, 1, 2, 3, 5, 15, 16, 17, 33, 100, 257] {
                let expected: Vec<T> = (0..count).map(&make).collect();
                for stream in [false, true] {
                    // Line-aligned room, with a guard record either side.
                    let mut lines = vec![Line([0xAB; LINE]); (count + 2) * words / 16 + 2];
                    // SAFETY: the lines are plain bytes, borrowed only
                    // through `bytes` from here.
                    let bytes: &mut [u8] = unsafe {
                        std::slice::from_raw_parts_mut(
                            lines.as_mut_ptr().cast(),
                            lines.len() * LINE,
                        )
                    };
                    let room: &mut [T] = bytemuck::cast_slice_mut(
                        &mut bytes[offset * 4..offset * 4 + (count + 2) * size_of::<T>()],
                    );
                    let guard = room[0];
                    let (head, rest) = room.split_at_mut(1);
                    let (body, tail) = rest.split_at_mut(count);
                    let mut writer = LineWriter::new(body, stream);
                    for record in &expected {
                        writer.push(*record);
                    }
                    assert_eq!(writer.finish(), count);
                    assert_eq!(body, &expected[..], "offset {offset} count {count}");
                    assert_eq!(head[0], guard);
                    assert_eq!(tail[0], guard);
                }
            }
        }
    }

    #[test]
    fn streamed_records_are_the_plain_ones() {
        check(|k| Big(std::array::from_fn(|i| (k * 19 + i) as u32 ^ 0x5A5A_0000)));
        check(|k| Small(std::array::from_fn(|i| (k * 3 + i) as u32 + 7)));
    }

    /// Fewer records than room: the rest of `dst` is left alone.
    #[test]
    fn a_short_fill_leaves_the_rest() {
        let mut lines = vec![Line([0; LINE]); 8];
        // SAFETY: as in `check`.
        let bytes: &mut [u8] = unsafe {
            std::slice::from_raw_parts_mut(lines.as_mut_ptr().cast(), lines.len() * LINE)
        };
        let room: &mut [Big] = bytemuck::cast_slice_mut(&mut bytes[4..4 + 6 * 76]);
        let mut writer = LineWriter::new(room, true);
        for k in 0..4 {
            writer.push(Big([k + 1; 19]));
        }
        writer.finish();
        for k in 0..4 {
            assert_eq!(room[k], Big([k as u32 + 1; 19]));
        }
        assert_eq!(room[4], Big([0; 19]));
        assert_eq!(room[5], Big([0; 19]));
    }
}

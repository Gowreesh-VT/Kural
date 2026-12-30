//! The only Kural code allowed on the real-time audio thread.
//! It copies samples into a ring buffer. It never blocks, allocates or takes a lock.
//!
//! One ring per track, with one writer (the audio thread) and one reader (a normal thread).
//! Each push also records when its audio was captured, so the reader can place it in time.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// Samples held: 2.7 s of 48 kHz stereo. A power of two.
pub const RING_CAP: usize = 1 << 18;
/// Blocks held. At 10 ms a block this is over 10 s. A power of two.
const BLOCK_CAP: usize = 1 << 10;

/// One push: how many samples, and the capture time the caller gave for them.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Block {
    pub time: u64,
    pub samples: usize,
}

pub struct Ring {
    samples: Box<[UnsafeCell<f32>]>,
    blocks: Box<[UnsafeCell<Block>]>,
    write: AtomicUsize,
    read: AtomicUsize,
    block_write: AtomicUsize,
    block_read: AtomicUsize,
    dropped: AtomicU64,
}

// SAFETY: a slot is written only while it is outside read..write, and read only while it is
// inside it. The Release/Acquire pairs on the counters hand each slot over.
unsafe impl Sync for Ring {}
unsafe impl Send for Ring {}

impl Default for Ring {
    fn default() -> Self {
        Self {
            samples: (0..RING_CAP).map(|_| UnsafeCell::new(0.0)).collect(),
            blocks: (0..BLOCK_CAP)
                .map(|_| UnsafeCell::new(Block::default()))
                .collect(),
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            block_write: AtomicUsize::new(0),
            block_read: AtomicUsize::new(0),
            dropped: AtomicU64::new(0),
        }
    }
}

impl Ring {
    pub fn new() -> Self {
        Self::default()
    }

    /// Audio thread only. Stores the whole block, or drops the whole block if it doesn't fit,
    /// so times and samples can't fall out of step.
    pub fn push(&self, time: u64, samples: &[f32]) -> bool {
        let w = self.write.load(Ordering::Relaxed);
        let r = self.read.load(Ordering::Acquire);
        let bw = self.block_write.load(Ordering::Relaxed);
        let br = self.block_read.load(Ordering::Acquire);
        if samples.len() > RING_CAP - w.wrapping_sub(r) || bw.wrapping_sub(br) == BLOCK_CAP {
            self.dropped
                .fetch_add(samples.len() as u64, Ordering::Relaxed);
            return false;
        }
        for (i, &s) in samples.iter().enumerate() {
            // SAFETY: this slot is free, and only this thread writes.
            unsafe { *self.samples[w.wrapping_add(i) & (RING_CAP - 1)].get() = s };
        }
        self.write
            .store(w.wrapping_add(samples.len()), Ordering::Release);
        // SAFETY: as above, for the block ring.
        unsafe {
            *self.blocks[bw & (BLOCK_CAP - 1)].get() = Block {
                time,
                samples: samples.len(),
            }
        };
        self.block_write
            .store(bw.wrapping_add(1), Ordering::Release);
        true
    }

    /// Normal thread only. Copies the oldest block into `out`. Returns `None` if there is
    /// nothing to read, or if `out` is too small (the block then stays in the ring).
    pub fn pop(&self, out: &mut [f32]) -> Option<Block> {
        let br = self.block_read.load(Ordering::Relaxed);
        if br == self.block_write.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: this block was published by the Release store in `push`.
        let block = unsafe { *self.blocks[br & (BLOCK_CAP - 1)].get() };
        if block.samples > out.len() {
            return None;
        }
        let r = self.read.load(Ordering::Relaxed);
        for (i, slot) in out[..block.samples].iter_mut().enumerate() {
            // SAFETY: the block's samples were published before the block was.
            *slot = unsafe { *self.samples[r.wrapping_add(i) & (RING_CAP - 1)].get() };
        }
        self.read
            .store(r.wrapping_add(block.samples), Ordering::Release);
        self.block_read.store(br.wrapping_add(1), Ordering::Release);
        Some(block)
    }

    /// Samples lost because the reader was too slow.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

// C interface, for the Swift capture code.

#[unsafe(no_mangle)]
pub extern "C" fn kural_ring_new() -> *mut Ring {
    Box::into_raw(Box::new(Ring::new()))
}

/// # Safety
/// `ring` must come from `kural_ring_new`, and nothing may use it afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kural_ring_free(ring: *mut Ring) {
    if !ring.is_null() {
        drop(unsafe { Box::from_raw(ring) });
    }
}

/// # Safety
/// `ring` must be alive and `samples` must point to `count` floats. Audio thread only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kural_ring_push(
    ring: *const Ring,
    time: u64,
    samples: *const f32,
    count: usize,
) -> bool {
    unsafe { (*ring).push(time, std::slice::from_raw_parts(samples, count)) }
}

/// Returns false if there is nothing to read.
///
/// # Safety
/// `ring` must be alive, `out` must have room for `capacity` floats, and `block` must be
/// writable. One normal thread only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kural_ring_pop(
    ring: *const Ring,
    out: *mut f32,
    capacity: usize,
    block: *mut Block,
) -> bool {
    let out = unsafe { std::slice::from_raw_parts_mut(out, capacity) };
    match unsafe { (*ring).pop(out) } {
        Some(b) => {
            unsafe { *block = b };
            true
        }
        None => false,
    }
}

/// # Safety
/// `ring` must be alive.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kural_ring_dropped(ring: *const Ring) -> u64 {
    unsafe { (*ring).dropped() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_and_times_across_the_wrap() {
        let ring = Ring::new();
        let mut out = vec![0.0; 1000];
        for i in 0..2000u64 {
            let sent: Vec<f32> = (0..700).map(|j| (i * 700 + j) as f32).collect();
            assert!(ring.push(i, &sent));
            let block = ring.pop(&mut out).unwrap();
            assert_eq!((block.time, block.samples), (i, 700));
            assert_eq!(out[..700], sent[..]);
        }
        assert!(ring.pop(&mut out).is_none());
        assert_eq!(ring.dropped(), 0);
    }

    #[test]
    fn a_full_ring_drops_whole_blocks_and_counts_them() {
        let ring = Ring::new();
        let half = vec![1.0; RING_CAP / 2];
        assert!(ring.push(0, &half));
        assert!(ring.push(1, &half));
        assert!(!ring.push(2, &[1.0; 480]));
        assert_eq!(ring.dropped(), 480);
        assert!(ring.pop(&mut [0.0; 10]).is_none(), "too small to read into");
        let mut out = vec![0.0; RING_CAP];
        assert_eq!(ring.pop(&mut out).unwrap().time, 0);
        assert!(ring.push(3, &[1.0; 480]));
    }

    #[test]
    fn works_between_two_threads() {
        let ring = Ring::new();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for i in 0..20_000u64 {
                    while !ring.push(i, &[i as f32; 480]) {
                        std::thread::yield_now();
                    }
                }
            });
            let mut out = [0.0; 480];
            let mut next = 0u64;
            while next < 20_000 {
                if let Some(block) = ring.pop(&mut out) {
                    assert_eq!(block.time, next);
                    assert!(out.iter().all(|&s| s == next as f32));
                    next += 1;
                } else {
                    std::thread::yield_now();
                }
            }
        });
    }
}

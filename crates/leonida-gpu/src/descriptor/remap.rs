//! An LRU remap of the title's sparse view-heap slot indices onto a dense
//! physical range, for the optional view-heap compaction
//! (`LEONIDA_VIEW_HEAP_COMPACT`, off by default).
//!
//! The title sizes its view heap larger than the host can address on some
//! cards (NVIDIA caps a shader-visible heap at 1,000,000 descriptors). The
//! title writes views across its whole index range, but only a small working
//! set is live at any instant. With compaction on, a title slot that is touched
//! (written by the title, or read by a draw) is given a dense physical slot and
//! kept while it stays in use; the least-recently-touched title slot is evicted
//! when the cache is full, its physical slot reused and its remap entry pointed
//! at the host heap's null slot. The working set is far below the capacity, so a
//! live slot is never evicted; only slots nothing has touched for a long time
//! are, and those read null, which is what the title's own heap would show for
//! them once they fall out of use.
//!
//! This is the pure allocator. The GPU side keeps a remap-table buffer the
//! shaders read (`title index -> physical slot`), and applies [`Change`]s to it.

use std::collections::HashMap;
use std::collections::VecDeque;

/// No node / end of a list.
const NONE: u32 = u32::MAX;

/// A physical slot in the LRU list.
struct Node {
    /// The title slot this physical slot currently holds (`NONE`: unused).
    title: u32,
    /// Toward the head (least recently used); `NONE` at the head.
    prev: u32,
    /// Toward the tail (most recently used); `NONE` at the tail.
    next: u32,
}

/// What a [`Remap::touch`] changed in the remap table, for the GPU side to
/// write into the buffer the shaders read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct Change {
    /// The title slot now at `physical`.
    pub title: u32,
    /// Its physical slot.
    pub physical: u32,
    /// A title slot evicted to make room (its remap entry must be pointed at
    /// the null slot and its physical slot's descriptor made null), if any.
    pub evicted: Option<u32>,
}

/// An LRU map of title view-heap slots onto `0..capacity` physical slots.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct Remap {
    capacity: u32,
    null_physical: u32,
    nodes: Vec<Node>,
    of_title: HashMap<u32, u32>,
    free: Vec<u32>,
    head: u32,
    tail: u32,
    /// Eviction fencing (off by default). When on, an evicted physical slot is
    /// not reused until the GPU has retired the frame that could still be
    /// reading its descriptor: the slot's host-heap descriptor is overwritten
    /// only once that frame finishes. Without this, a genuinely-overflowing
    /// heavy scene (working set over `capacity`) reuses a slot a submitted
    /// frame still reads and loses the device. The headroom this needs comes
    /// out of `capacity`; a frame whose own working set exceeds the safe slots
    /// gets a null slot (a missing surface) rather than a reused one (device
    /// loss).
    fenced: bool,
    /// The current frame epoch, set by the GPU side before its touches
    /// ([`Remap::set_epoch`]). An evicted slot is tagged with it.
    epoch: u64,
    /// The last epoch the GPU has retired ([`Remap::retire`]). A cooling slot
    /// tagged `e` is safe to reuse once `completed >= e`.
    completed: u64,
    /// Evicted physical slots waiting for their epoch to retire, oldest first.
    /// Drained into `free` by [`Remap::retire`] and opportunistically on touch.
    cooling: VecDeque<(u32, u64)>,
}

#[cfg_attr(not(test), allow(dead_code))]
impl Remap {
    /// A remap over `capacity` physical slots; a title slot with no physical
    /// slot reads `null_physical` (the host heap's null slot).
    pub(crate) fn new(capacity: u32, null_physical: u32) -> Self {
        let mut nodes = Vec::with_capacity(capacity as usize);
        let mut free = Vec::with_capacity(capacity as usize);
        for p in 0..capacity {
            nodes.push(Node { title: NONE, prev: NONE, next: NONE });
            // Hand out low physical slots first.
            free.push(capacity - 1 - p);
        }
        Self {
            capacity,
            null_physical,
            nodes,
            of_title: HashMap::new(),
            free,
            head: NONE,
            tail: NONE,
            fenced: false,
            epoch: 0,
            completed: 0,
            cooling: VecDeque::new(),
        }
    }

    /// Turns eviction fencing on (off by default). See the `fenced` field.
    pub(crate) fn set_fenced(&mut self, fenced: bool) {
        self.fenced = fenced;
    }

    /// Whether eviction fencing is on.
    pub(crate) fn is_fenced(&self) -> bool {
        self.fenced
    }

    /// Sets the current frame epoch; evictions from now on are tagged with it.
    /// The GPU side calls this with its frame counter before a frame's touches.
    pub(crate) fn set_epoch(&mut self, epoch: u64) {
        self.epoch = epoch;
    }

    /// Marks every frame up to and including `completed` retired by the GPU, so
    /// physical slots evicted during those frames may be reused: drains them
    /// from `cooling` back into `free`. Idempotent and monotonic (a `completed`
    /// below the current one does nothing).
    pub(crate) fn retire(&mut self, completed: u64) {
        if completed > self.completed {
            self.completed = completed;
        }
        self.drain_cooled();
    }

    /// Moves cooling slots whose epoch has retired back to the free list.
    fn drain_cooled(&mut self) {
        while let Some(&(p, e)) = self.cooling.front() {
            if e > self.completed {
                break;
            }
            self.cooling.pop_front();
            self.free.push(p);
        }
    }

    /// The physical slot a title slot maps to now, or `null_physical` if it has
    /// none (never touched, or evicted).
    pub(crate) fn physical(&self, title: u32) -> u32 {
        self.of_title.get(&title).copied().unwrap_or(self.null_physical)
    }

    /// The title slot currently held at physical slot `physical`, if any — the
    /// reverse of [`Remap::physical`], without touching the LRU. For the
    /// buffer/texture maintenance passes, which receive physical slots and need
    /// the title slot to read the title heap's descriptor.
    pub(crate) fn title_at(&self, physical: u32) -> Option<u32> {
        let title = self.nodes.get(physical as usize)?.title;
        (title != NONE).then_some(title)
    }

    /// Marks title slot `title` used: gives it a physical slot if it has none
    /// (evicting the least-recently-used title slot when the cache is full) and
    /// moves it to the most-recently-used end. Returns the change to apply to
    /// the remap table, or `None` if `capacity` is 0.
    pub(crate) fn touch(&mut self, title: u32) -> Option<Change> {
        if self.capacity == 0 {
            return None;
        }
        if let Some(&physical) = self.of_title.get(&title) {
            self.move_to_mru(physical);
            return Some(Change { title, physical, evicted: None });
        }
        if self.fenced {
            // Reclaim any slots whose evicting frame has retired first.
            self.drain_cooled();
        }
        let (physical, evicted) = if let Some(p) = self.free.pop() {
            (p, None)
        } else if self.fenced {
            // Fenced: evict the least-recently-used slot to cooling (its
            // descriptor must not be overwritten until its frame retires) and
            // take a safe free slot instead. If none is free — the frame's own
            // working set exceeds the safe capacity — the title gets the null
            // slot (a missing surface), never an in-flight slot (device loss).
            let evicted = self.evict_head_to_cooling();
            match self.free.pop() {
                Some(p) => (p, evicted),
                None => return Some(Change { title, physical: self.null_physical, evicted }),
            }
        } else {
            // Unfenced (default): evict the head and reuse its slot at once.
            let p = self.head;
            debug_assert!(p != NONE, "a full cache has a head");
            let evicted = self.nodes[p as usize].title;
            self.unlink(p);
            self.of_title.remove(&evicted);
            (p, Some(evicted))
        };
        self.nodes[physical as usize].title = title;
        self.of_title.insert(title, physical);
        self.push_mru(physical);
        Some(Change { title, physical, evicted })
    }

    /// Evicts the least-recently-used physical slot to the cooling queue tagged
    /// with the current epoch (it is not reused until that epoch retires) and
    /// returns the title slot it held, or `None` if the list is empty.
    fn evict_head_to_cooling(&mut self) -> Option<u32> {
        let p = self.head;
        if p == NONE {
            return None;
        }
        let evicted = self.nodes[p as usize].title;
        self.unlink(p);
        self.of_title.remove(&evicted);
        self.cooling.push_back((p, self.epoch));
        Some(evicted)
    }

    /// Unlinks physical slot `p` from the LRU list (it keeps its `title`).
    fn unlink(&mut self, p: u32) {
        let (prev, next) = (self.nodes[p as usize].prev, self.nodes[p as usize].next);
        if prev != NONE {
            self.nodes[prev as usize].next = next;
        } else {
            self.head = next;
        }
        if next != NONE {
            self.nodes[next as usize].prev = prev;
        } else {
            self.tail = prev;
        }
        self.nodes[p as usize].prev = NONE;
        self.nodes[p as usize].next = NONE;
    }

    /// Appends physical slot `p` at the most-recently-used (tail) end.
    fn push_mru(&mut self, p: u32) {
        self.nodes[p as usize].prev = self.tail;
        self.nodes[p as usize].next = NONE;
        if self.tail != NONE {
            self.nodes[self.tail as usize].next = p;
        } else {
            self.head = p;
        }
        self.tail = p;
    }

    /// Moves physical slot `p` to the most-recently-used end.
    fn move_to_mru(&mut self, p: u32) {
        if self.tail == p {
            return;
        }
        self.unlink(p);
        self.push_mru(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The LRU order of title slots from least to most recently used, read by
    /// walking the list; for the tests only.
    fn order(r: &Remap) -> Vec<u32> {
        let mut out = Vec::new();
        let mut p = r.head;
        while p != NONE {
            out.push(r.nodes[p as usize].title);
            p = r.nodes[p as usize].next;
        }
        out
    }

    #[test]
    fn a_touched_slot_gets_a_physical_slot_and_is_remembered() {
        let mut r = Remap::new(4, 100);
        assert_eq!(r.physical(7), 100, "untouched reads the null slot");
        let c = r.touch(7).unwrap();
        assert_eq!(c, Change { title: 7, physical: 0, evicted: None });
        assert_eq!(r.physical(7), 0);
        // Re-touching keeps the same physical slot and evicts nothing.
        assert_eq!(r.touch(7).unwrap(), Change { title: 7, physical: 0, evicted: None });
    }

    #[test]
    fn distinct_slots_take_distinct_physical_slots_until_full() {
        let mut r = Remap::new(3, 99);
        let p: Vec<u32> = (10..13).map(|t| r.touch(t).unwrap().physical).collect();
        assert_eq!(p.len(), 3);
        let mut sorted = p.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 3, "three distinct physical slots");
        assert_eq!(order(&r), vec![10, 11, 12], "least to most recent");
    }

    #[test]
    fn a_full_cache_evicts_the_least_recently_used() {
        let mut r = Remap::new(3, 99);
        for t in 10..13 {
            r.touch(t);
        }
        // Touch 10 so 11 is now the least recent.
        r.touch(10);
        assert_eq!(order(&r), vec![11, 12, 10]);
        // A new slot evicts 11.
        let c = r.touch(20).unwrap();
        assert_eq!(c.evicted, Some(11));
        assert_eq!(r.physical(11), 99, "evicted reads the null slot");
        assert_eq!(r.physical(20), c.physical);
        // 11's physical slot was reused.
        assert_eq!(order(&r), vec![12, 10, 20]);
    }

    #[test]
    fn re_touching_a_live_slot_keeps_it_from_eviction() {
        let mut r = Remap::new(3, 50);
        r.touch(1);
        // Keep 1 hot (touched right before each new slot), so it is always the
        // most recently used and never the one evicted.
        for k in 2..20 {
            r.touch(1);
            let c = r.touch(k).unwrap();
            assert_ne!(c.evicted, Some(1), "the hot slot is never evicted");
        }
        assert_ne!(r.physical(1), 50, "the re-touched slot stays mapped");
    }

    #[test]
    fn fenced_does_not_reuse_an_evicted_slot_until_its_epoch_retires() {
        let mut r = Remap::new(3, 99);
        r.set_fenced(true);
        r.set_epoch(1);
        let p: Vec<u32> = (10..13).map(|t| r.touch(t).unwrap().physical).collect();
        // Cache full with slots touched in frame 1. A new slot in frame 2 must
        // evict an LRU slot to cooling but NOT reuse its physical slot (frame 1
        // not retired): the new title gets the null slot.
        r.set_epoch(2);
        let c = r.touch(20).unwrap();
        assert_eq!(c.evicted, Some(10), "LRU evicted");
        assert_eq!(c.physical, 99, "no safe slot yet, so the null slot");
        assert_eq!(r.physical(20), 99, "20 is unmapped this frame");
        assert!(!p.contains(&99));
        // The eviction was tagged with frame 2; once frame 2 retires the cooled
        // slot (10's) returns to free and 20 maps.
        r.retire(2);
        r.set_epoch(3);
        let c = r.touch(20).unwrap();
        assert_ne!(c.physical, 99, "now a real slot");
        assert_eq!(c.evicted, None, "a free slot was available, nothing evicted");
    }

    #[test]
    fn fenced_never_hands_out_a_slot_still_in_flight() {
        // Over many frames, a slot handed out for a new title must never be one
        // evicted in a frame that has not yet retired.
        let cap = 8u32;
        let mut r = Remap::new(cap, 1000);
        r.set_fenced(true);
        let mut in_flight: Vec<(u32, u64)> = Vec::new(); // (physical, evict epoch)
        for frame in 1..200u64 {
            r.set_epoch(frame);
            // Retire everything up to two frames back (two frames in flight).
            if frame >= 2 {
                r.retire(frame - 2);
                in_flight.retain(|&(_, e)| e > frame - 2);
            }
            // Touch a sliding window of distinct titles, more than fits.
            for k in 0..cap + 4 {
                let title = frame as u32 * 1000 + k;
                let c = r.touch(title).unwrap();
                if let Some(p) = (c.physical != 1000).then_some(c.physical) {
                    assert!(
                        !in_flight.iter().any(|&(q, _)| q == p),
                        "frame {frame}: slot {p} handed out while still in flight"
                    );
                }
                if c.evicted.is_some() && c.physical == 1000 {
                    // An eviction with no reuse means a slot went to cooling.
                }
            }
            // Record every slot currently mapped as in-flight for this frame.
            for (&_t, &p) in r.of_title.iter() {
                in_flight.push((p, frame));
            }
        }
    }

    #[test]
    fn fenced_recovers_once_frames_retire() {
        let mut r = Remap::new(4, 50);
        r.set_fenced(true);
        r.set_epoch(1);
        for t in 0..4 {
            assert_ne!(r.touch(t).unwrap().physical, 50, "fills with real slots");
        }
        // Frame 2: four new titles. Each evicts a frame-1 slot to cooling but no
        // slot is safe to reuse yet, so each gets null. The evictions are tagged
        // frame 2.
        r.set_epoch(2);
        for t in 10..14 {
            assert_eq!(r.touch(t).unwrap().physical, 50, "no safe slot in flight");
        }
        // Frame 2 retires: every cooled slot returns to free.
        r.retire(2);
        r.set_epoch(3);
        for k in 0..4 {
            assert_ne!(r.touch(200 + k).unwrap().physical, 50, "slots freed");
        }
    }

    #[test]
    fn unfenced_touch_is_unchanged_by_the_fencing_fields() {
        // The default (unfenced) path must match the pre-fencing behaviour.
        let mut r = Remap::new(3, 99);
        for t in 10..13 {
            r.touch(t);
        }
        r.touch(10);
        let c = r.touch(20).unwrap();
        assert_eq!(c.evicted, Some(11), "immediate reuse, no cooling");
        assert_eq!(r.physical(20), c.physical);
        assert!(r.cooling.is_empty(), "unfenced never cools");
    }

    #[test]
    fn capacity_zero_remaps_nothing() {
        let mut r = Remap::new(0, 0);
        assert_eq!(r.touch(5), None);
        assert_eq!(r.physical(5), 0);
    }

    #[test]
    fn eviction_order_is_a_strict_lru_over_many_slots() {
        let cap = 64u32;
        let mut r = Remap::new(cap, 1000);
        for t in 0..cap {
            r.touch(t);
        }
        // Touch evens, making odds the least recent.
        for t in (0..cap).step_by(2) {
            r.touch(t);
        }
        // The next `cap/2` new slots must evict exactly the odds, in order.
        for (k, t) in (0..cap).step_by(2).enumerate() {
            let evicted = r.touch(cap + k as u32).unwrap().evicted;
            assert_eq!(evicted, Some(2 * k as u32 + 1), "odds evicted in order");
            let _ = t;
        }
        // Every even is still mapped; every original odd reads null.
        for t in (0..cap).step_by(2) {
            assert_ne!(r.physical(t), 1000, "even {t} kept");
            assert_eq!(r.physical(t + 1), 1000, "odd {} evicted", t + 1);
        }
    }
}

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
        let (physical, evicted) = if let Some(p) = self.free.pop() {
            (p, None)
        } else {
            // Evict the head (least recently used).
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

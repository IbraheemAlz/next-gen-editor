//! Stable sorting that is compiled once, for the size of the engine file.
//!
//! `slice::sort_by` compiles its whole merge sort for every element type and
//! every comparison: 4.5 KB each, 140 times in this workspace. Here one sort
//! orders the POSITIONS of the elements and asks a `dyn` comparison about
//! them; what is compiled per type only puts the elements where they belong.
//! The result is that of the standard sort. The comparison costs an indirect
//! call, so a sort in the innermost loop of layout may keep the standard one.

use std::cmp::Ordering;

/// `items.sort_by(compare)`.
pub fn by<T>(items: &mut [T], mut compare: impl FnMut(&T, &T) -> Ordering) {
    if items.len() < 2 {
        return;
    }
    let order = positions(items.len(), &mut |a, b| compare(&items[a], &items[b]));
    arrange(items, order);
}

/// `items.sort_by_key(key)`.
pub fn by_key<T, K: Ord>(items: &mut [T], mut key: impl FnMut(&T) -> K) {
    by(items, |a, b| key(a).cmp(&key(b)));
}

/// `items.sort()`.
pub fn natural<T: Ord>(items: &mut [T]) {
    by(items, T::cmp);
}

/// The positions `0..len` in the order `compare` asks for, equal ones as they
/// stood.
#[inline(never)]
fn positions(len: usize, compare: &mut dyn FnMut(usize, usize) -> Ordering) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    order.sort_by(|a, b| compare(*a, *b));
    order
}

/// Moves `items[order[i]]` to `i`, for every `i`. A place already filled has
/// had its first element swapped on: follow where it went.
fn arrange<T>(items: &mut [T], mut order: Vec<usize>) {
    for i in 0..order.len() {
        let mut from = order[i];
        while from < i {
            from = order[from];
        }
        order[i] = from;
        items.swap(i, from);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every length up to where the standard sort changes its method and
    /// beyond, keys that repeat: the same order, equal elements included.
    #[test]
    fn the_order_is_that_of_the_standard_sort() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for len in (0..70).chain([255, 1000, 5000]) {
            for keys in [1, 3, 17, u64::MAX] {
                let items: Vec<(u64, String)> =
                    (0..len).map(|i| (next() % keys, i.to_string())).collect();
                let mut expected = items.clone();
                expected.sort_by_key(|(key, _)| *key);
                let mut sorted = items.clone();
                by_key(&mut sorted, |(key, _)| *key);
                assert_eq!(sorted, expected);
                let mut sorted = items.clone();
                by(&mut sorted, |a, b| b.0.cmp(&a.0));
                expected = items.clone();
                expected.sort_by_key(|(key, _)| std::cmp::Reverse(*key));
                assert_eq!(sorted, expected);
                let mut sorted = items.clone();
                natural(&mut sorted);
                expected = items;
                expected.sort();
                assert_eq!(sorted, expected);
            }
        }
    }
}

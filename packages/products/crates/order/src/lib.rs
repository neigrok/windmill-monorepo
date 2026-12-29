use std::cmp::Ordering;

// As `values.sort_by`, which is written out anew for each type: here the library's sort is written once, over places.
pub fn sort_by<T>(values: &mut [T], compare: impl Fn(&T, &T) -> Ordering) {
    let swaps = swaps_into_order(values.len(), &|one, other| {
        compare(&values[one], &values[other])
    });

    for (one, other) in swaps {
        values.swap(one, other);
    }
}

pub fn sort_by_key<T, K: Ord>(values: &mut [T], key: impl Fn(&T) -> K) {
    sort_by(values, |one, other| key(one).cmp(&key(other)));
}

#[inline(never)]
fn swaps_into_order(
    count: usize,
    compare: &dyn Fn(usize, usize) -> Ordering,
) -> Vec<(usize, usize)> {
    let mut places: Vec<usize> = (0..count).collect();
    places.sort_by(|one, other| compare(*one, *other));

    // Each round of values that take each other's places is walked once, so there are fewer swaps than values.
    let mut swaps = Vec::new();
    for start in 0..count {
        let mut here = start;
        while places[here] != start {
            let next = places[here];
            swaps.push((here, next));
            places[here] = here;
            here = next;
        }
        places[here] = here;
    }

    swaps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_stand_as_the_standard_library_sorts_them_and_those_that_tie_keep_their_order() {
        let mut state = 7_u64;
        let mut drawn = || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            state >> 33
        };

        for count in 0..200 {
            let names: Vec<(u64, u64)> = (0..count).map(|name| (drawn() % 20, name)).collect();

            let mut sorted = names.clone();
            sort_by_key(&mut sorted, |(key, _)| *key);

            let mut expected = names;
            expected.sort_by_key(|(key, _)| *key);
            assert_eq!(sorted, expected);
        }
    }

    // A walk that went back over the places before it would take 500 billion steps here.
    #[test]
    fn the_last_of_a_million_values_goes_first_in_fewer_swaps_than_there_are_values() {
        let keys: Vec<usize> = (1..1_000_000).chain([0]).collect();

        let swaps = swaps_into_order(keys.len(), &|one, other| keys[one].cmp(&keys[other]));

        assert_eq!(swaps.len(), 999_999);
    }

    #[test]
    fn values_in_order_are_not_moved() {
        let keys = [1, 2, 2, 3];

        let swaps = swaps_into_order(keys.len(), &|one, other| keys[one].cmp(&keys[other]));

        assert_eq!(swaps, []);
    }
}

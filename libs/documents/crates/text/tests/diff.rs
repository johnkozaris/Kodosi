use text::diff;

fn common(old: &[u8], new: &[u8]) -> usize {
    let mut table = vec![vec![0; new.len() + 1]; old.len() + 1];
    for (row, one) in old.iter().enumerate() {
        for (column, other) in new.iter().enumerate() {
            table[row + 1][column + 1] = if one == other {
                table[row][column] + 1
            } else {
                table[row][column + 1].max(table[row + 1][column])
            };
        }
    }
    table[old.len()][new.len()]
}

#[test]
fn a_diff_keeps_as_many_lines_as_the_texts_share_and_its_stretches_make_the_new_text() {
    let mut seed = 7_u64;
    let mut next = |below: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        u8::try_from((seed >> 33) % below).unwrap()
    };
    for _ in 0..200 {
        let old = Vec::from_fn(usize::from(next(30)), |_| next(4));
        let new = Vec::from_fn(usize::from(next(30)), |_| next(4));
        let kept = diff::kept(&old, &new);
        assert_eq!(kept.len(), common(&old, &new), "{old:?} {new:?}");
        assert!(kept.iter().all(|(at, to)| old[*at] == new[*to]));
        assert!(
            kept.windows(2)
                .all(|pair| pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1)
        );
        let mut rebuilt: Vec<u8> = Vec::new();
        let mut at = 0;
        for (from, to) in diff::changed(&old, &new) {
            rebuilt.extend(&old[at..from.start]);
            rebuilt.extend(&new[to]);
            at = from.end;
        }
        rebuilt.extend(&old[at..]);
        assert_eq!(rebuilt, new);
    }
}

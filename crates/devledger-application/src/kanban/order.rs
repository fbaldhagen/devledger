/// Puts `item` at `index` in `order`, removing it from wherever it was.
/// An index past the end puts it last. Everything else keeps its relative
/// order. Stores use this for every move, so the rule exists once.
pub fn place<T: PartialEq>(order: &mut Vec<T>, item: T, index: usize) {
    order.retain(|other| *other != item);
    let index = index.min(order.len());
    order.insert(index, item);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(order: &[char], item: char, index: usize) -> String {
        let mut order = order.to_vec();
        place(&mut order, item, index);
        order.into_iter().collect()
    }

    #[test]
    fn moves_within_the_list() {
        let abcd = ['a', 'b', 'c', 'd'];
        assert_eq!(placed(&abcd, 'a', 2), "bcad");
        assert_eq!(placed(&abcd, 'd', 0), "dabc");
        assert_eq!(placed(&abcd, 'b', 1), "abcd");
        assert_eq!(placed(&abcd, 'c', 3), "abdc");
        assert_eq!(placed(&abcd, 'b', 0), "bacd");
    }

    #[test]
    fn an_index_past_the_end_means_last() {
        assert_eq!(placed(&['a', 'b', 'c'], 'a', 99), "bca");
        assert_eq!(placed(&['a', 'b', 'c'], 'b', 3), "acb");
    }

    #[test]
    fn a_new_item_is_inserted() {
        assert_eq!(placed(&['a', 'b'], 'x', 1), "axb");
        assert_eq!(placed(&[], 'x', 5), "x");
    }

    #[test]
    fn no_item_is_ever_duplicated_or_lost() {
        for item in ['a', 'b', 'c'] {
            for index in 0..5 {
                let mut result: Vec<char> = placed(&['a', 'b', 'c'], item, index).chars().collect();
                result.sort_unstable();
                assert_eq!(result, ['a', 'b', 'c']);
            }
        }
    }
}

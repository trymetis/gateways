use proptest::prelude::*;

use super::*;

type OneToThree = Bounded<u8, 1, 3>;

#[test]
fn an_empty_list_is_refused_with_its_minimum() {
    assert_eq!(
        OneToThree::try_from(vec![]),
        Err(BoundedError::TooFew { min: 1 })
    );
}

#[test]
fn a_list_over_the_maximum_is_refused_with_its_maximum() {
    assert_eq!(
        OneToThree::try_from(vec![4, 5, 6, 7]),
        Err(BoundedError::TooMany { max: 3 })
    );
}

proptest! {
    #[test]
    fn a_list_within_the_bounds_keeps_its_items(items in proptest::collection::vec(any::<u8>(), 1..=3)) {
        let bounded = OneToThree::try_from(items.clone()).unwrap();
        prop_assert_eq!(bounded.into_vec(), items);
    }
}

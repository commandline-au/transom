//! Lists that are read again while they show (the taskbar's buttons, Wi-Fi
//! networks, printers, processes): the rows on the screen are kept and only
//! what changed in them is drawn again. A new model makes every row again,
//! and a click that was under way on one is lost with it, as are the
//! keyboard's place and an animation.

use slint::{Model, ModelRc, VecModel};

/// `rows` in the list `now`: in the rows there are, when they are the same
/// things in the same order (`same`; some may have come or gone at the
/// end). Otherwise a new list: a click under way must not land on whatever
/// has taken the place of what was clicked.
pub fn update<T: Clone + PartialEq + 'static>(now: ModelRc<T>, rows: Vec<T>, same: impl Fn(&T, &T) -> bool) -> ModelRc<T> {
    let kept = now.as_any().downcast_ref::<VecModel<T>>().is_some_and(|list| {
        if !list.iter().zip(&rows).all(|(a, b)| same(&a, b)) {
            return false;
        }
        while list.row_count() > rows.len() {
            list.remove(list.row_count() - 1);
        }
        for (i, r) in rows.iter().enumerate() {
            match list.row_data(i) {
                Some(old) if old == *r => {}
                Some(_) => list.set_row_data(i, r.clone()),
                None => list.push(r.clone()),
            }
        }
        true
    });
    if kept {
        now
    } else {
        ModelRc::new(VecModel::from(rows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(v: &[(i32, &str)]) -> Vec<(i32, String)> {
        v.iter().map(|(n, t)| (*n, t.to_string())).collect()
    }
    fn rows(m: &ModelRc<(i32, String)>) -> Vec<(i32, String)> {
        m.iter().collect()
    }

    #[test]
    fn rows_are_kept_while_they_are_the_same_things() {
        let same = |a: &(i32, String), b: &(i32, String)| a.0 == b.0;
        let first = update(ModelRc::default(), list(&[(1, "a"), (2, "b")]), same);
        assert_eq!(rows(&first), list(&[(1, "a"), (2, "b")]));
        // Changed, one more, one fewer: the same list.
        for next in [list(&[(1, "a"), (2, "c")]), list(&[(1, "a"), (2, "c"), (3, "d")]), list(&[(1, "x")])] {
            let m = update(first.clone(), next.clone(), same);
            assert!(m == first);
            assert_eq!(rows(&m), next);
        }
        // Something else in the first one's place: a new list.
        let m = update(first.clone(), list(&[(2, "x")]), same);
        assert!(m != first);
        assert_eq!(rows(&m), list(&[(2, "x")]));
    }
}

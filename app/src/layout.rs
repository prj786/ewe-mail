//! The page's breakpoints and the widths that follow from them (app.css):
//! below 980 px of window one pane at a time (the open conversation takes the
//! list's place), below 720 px the rail is icons only; the list is 11 ×
//! `control-md`; a conversation is at most 2 × `panel-lg` wide. The HTML
//! body is painted at the paper's exact inside width, computed here from the
//! window's width (the view lays out the same sums).

/// `@media (max-width: 980px)`: one pane at a time.
pub fn one_pane(window_width: f32) -> bool {
    window_width <= 980.0
}

/// `@media (max-width: 720px)`: the rail is icons only.
pub fn compact(window_width: f32) -> bool {
    window_width <= 720.0
}

/// The rail's width: 7 × `control-md`, or `control-2xl` when compact.
pub fn rail_width(window_width: f32) -> f32 {
    let s = ewe::theme::tokens().size;
    if compact(window_width) {
        s.control_2xl
    } else {
        7.0 * s.control_md
    }
}

/// The list's width in two panes.
pub fn list_width() -> f32 {
    11.0 * ewe::theme::tokens().size.control_md
}

/// The reading pane's width (inside the pane's border).
pub fn detail_width(window_width: f32) -> f32 {
    let t = ewe::theme::tokens();
    let pane = window_width - rail_width(window_width) - t.size.space_s - 2.0 * t.shape.border_1;
    let w = if one_pane(window_width) {
        pane
    } else {
        pane - list_width()
    };
    w.max(1.0)
}

/// A message card's width: the conversation's padding taken off, at most
/// 2 × `panel-lg`.
pub fn thread_width(window_width: f32) -> f32 {
    let t = ewe::theme::tokens();
    (detail_width(window_width) - 2.0 * t.size.space_md)
        .min(2.0 * t.size.panel_lg)
        .max(1.0)
}

/// The HTML body's paint width: the paper's inside (the card's border, the
/// body's side padding and the paper's border taken off).
pub fn body_width(window_width: f32) -> f32 {
    let t = ewe::theme::tokens();
    (thread_width(window_width) - 4.0 * t.shape.border_1 - 2.0 * t.size.space_md)
        .floor()
        .max(64.0)
}

/// CSS's flex shrinking along one column: `items` are (flex basis, minimum
/// size) of the shrinkable items, `fixed` everything that does not shrink
/// (gaps, margins, frozen items), `room` the column's height. Each item
/// gives up a share of the overflow in proportion to its basis; one that
/// reaches its minimum stops there and the rest share what is left (the
/// spec's "resolve the flexible lengths"). No overflow: the bases.
pub fn shrink(items: &[(f32, f32)], fixed: f32, room: f32) -> Vec<f32> {
    let mut size: Vec<f32> = items.iter().map(|(b, _)| *b).collect();
    let mut frozen = vec![false; items.len()];
    loop {
        let used: f32 = fixed + size.iter().sum::<f32>();
        let over = used - room;
        if over <= 0.01 {
            return size;
        }
        let basis: f32 = items
            .iter()
            .zip(&frozen)
            .filter(|(_, f)| !**f)
            .map(|((b, _), _)| *b)
            .sum();
        if basis <= 0.0 {
            return size;
        }
        let mut clamped = false;
        for (i, (b, min)) in items.iter().enumerate() {
            if frozen[i] {
                continue;
            }
            let want = size[i] - over * b / basis;
            if want <= *min {
                size[i] = *min;
                frozen[i] = true;
                clamped = true;
            } else {
                size[i] = want;
            }
        }
        if !clamped {
            return size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinking_shares_the_overflow_by_basis_and_stops_at_the_minimum() {
        assert_eq!(
            shrink(&[(32.0, 24.0), (28.0, 20.0)], 0.0, 100.0),
            vec![32.0, 28.0]
        );
        // the rail at 760: brand, compose, the group (0.1.0's measured sizes)
        let s = shrink(&[(32.0, 24.0), (28.0, 20.0), (662.0, 0.0)], 116.0, 760.0);
        assert!((s[0] - 28.5).abs() < 0.2, "{s:?}");
        assert!((s[1] - 25.0).abs() < 0.2, "{s:?}");
        assert!((s[2] - 590.5).abs() < 0.3, "{s:?}");
        // an item at its minimum leaves the rest to the others
        let s = shrink(&[(10.0, 9.0), (100.0, 0.0)], 0.0, 50.0);
        assert_eq!(s[0], 9.0);
        assert!((s[1] - 41.0).abs() < 0.01);
    }
}

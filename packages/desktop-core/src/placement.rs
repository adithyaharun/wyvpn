#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Down,
    Up,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub side: Side,
    pub top: f64,
    pub left: f64,
    pub max_height: f64,
}

const GAP: f64 = 4.0;
const MARGIN: f64 = 8.0;

// f64::clamp panics when min > max, which happens in a viewport smaller than the menu.
fn clamp(value: f64, min: f64, max: f64) -> f64 {
    min.max(value.min(max))
}

pub fn place_menu(anchor: Anchor, menu: Size, viewport: Size) -> Placement {
    let finite = [
        anchor.top,
        anchor.bottom,
        anchor.left,
        menu.width,
        menu.height,
        viewport.width,
        viewport.height,
    ]
    .iter()
    .all(|value| value.is_finite());
    if !finite {
        return Placement {
            side: Side::Down,
            top: MARGIN,
            left: MARGIN,
            max_height: 0.0,
        };
    }
    let below = viewport.height - anchor.bottom - GAP - MARGIN;
    let above = anchor.top - GAP - MARGIN;
    let side = if menu.height <= below || below >= above {
        Side::Down
    } else {
        Side::Up
    };
    let max_height = match side {
        Side::Down => below,
        Side::Up => above,
    }
    .max(0.0);
    let height = menu.height.min(max_height);
    let top = match side {
        Side::Down => anchor.bottom + GAP,
        Side::Up => anchor.top - GAP - height,
    };
    Placement {
        side,
        top: clamp(top, MARGIN, viewport.height - MARGIN - height),
        left: clamp(anchor.left, MARGIN, viewport.width - MARGIN - menu.width),
        max_height,
    }
}

pub fn is_within(inner: Rect, outer: Rect) -> bool {
    inner.top >= outer.top
        && inner.bottom <= outer.bottom
        && inner.left >= outer.left
        && inner.right <= outer.right
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWPORT: Size = Size {
        width: 400.0,
        height: 600.0,
    };
    const MENU: Size = Size {
        width: 140.0,
        height: 80.0,
    };
    const TALL: Size = Size {
        width: 140.0,
        height: 500.0,
    };

    fn anchor(top: f64, bottom: f64, left: f64) -> Anchor {
        Anchor { top, bottom, left }
    }

    fn rect(top: f64, bottom: f64, left: f64, right: f64) -> Rect {
        Rect {
            top,
            bottom,
            left,
            right,
        }
    }

    #[test]
    fn opens_below_the_button_when_there_is_room() {
        assert_eq!(
            place_menu(anchor(100.0, 128.0, 16.0), MENU, VIEWPORT),
            Placement {
                side: Side::Down,
                top: 132.0,
                left: 16.0,
                max_height: 460.0
            }
        );
    }

    #[test]
    fn opens_above_the_button_when_it_is_near_the_bottom() {
        assert_eq!(
            place_menu(anchor(540.0, 568.0, 16.0), MENU, VIEWPORT),
            Placement {
                side: Side::Up,
                top: 456.0,
                left: 16.0,
                max_height: 528.0
            }
        );
    }

    #[test]
    fn takes_the_roomier_side_below_and_scrolls_when_neither_side_fits() {
        assert_eq!(
            place_menu(anchor(200.0, 228.0, 16.0), TALL, VIEWPORT),
            Placement {
                side: Side::Down,
                top: 232.0,
                left: 16.0,
                max_height: 360.0
            }
        );
    }

    #[test]
    fn takes_the_roomier_side_above_and_stays_inside_the_viewport() {
        assert_eq!(
            place_menu(anchor(380.0, 408.0, 16.0), TALL, VIEWPORT),
            Placement {
                side: Side::Up,
                top: 8.0,
                left: 16.0,
                max_height: 368.0
            }
        );
    }

    #[test]
    fn keeps_the_menu_inside_the_left_and_right_edges() {
        let right = place_menu(anchor(100.0, 128.0, 330.0), MENU, VIEWPORT);
        let left = place_menu(anchor(100.0, 128.0, -20.0), MENU, VIEWPORT);
        assert_eq!(right.left, 252.0);
        assert_eq!(left.left, 8.0);
    }

    #[test]
    fn stays_at_the_margin_when_the_viewport_is_smaller_than_the_menu() {
        let small = Size {
            width: 100.0,
            height: 50.0,
        };
        let placed = place_menu(anchor(10.0, 20.0, 16.0), MENU, small);
        assert_eq!(placed.side, Side::Down);
        assert_eq!(placed.left, 8.0);
        assert_eq!(placed.top, 24.0);
        assert_eq!(placed.max_height, 18.0);
    }

    #[test]
    fn falls_back_to_the_margin_for_non_finite_input() {
        let safe = Placement {
            side: Side::Down,
            top: 8.0,
            left: 8.0,
            max_height: 0.0,
        };
        assert_eq!(
            place_menu(anchor(f64::NAN, 128.0, 16.0), MENU, VIEWPORT),
            safe
        );
        let infinite = Size {
            width: f64::INFINITY,
            height: 600.0,
        };
        assert_eq!(place_menu(anchor(100.0, 128.0, 16.0), MENU, infinite), safe);
    }

    #[test]
    fn accepts_a_box_fully_inside_edges_included() {
        let list = rect(50.0, 550.0, 0.0, 400.0);
        assert!(is_within(rect(50.0, 78.0, 16.0, 152.0), list));
        assert!(is_within(rect(522.0, 550.0, 0.0, 400.0), list));
    }

    #[test]
    fn rejects_a_box_partly_or_fully_scrolled_out() {
        let list = rect(50.0, 550.0, 0.0, 400.0);
        assert!(!is_within(rect(40.0, 68.0, 16.0, 152.0), list));
        assert!(!is_within(rect(540.0, 568.0, 16.0, 152.0), list));
        assert!(!is_within(rect(-100.0, -72.0, 16.0, 152.0), list));
    }
}

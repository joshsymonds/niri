use std::collections::BTreeSet;

use super::*;

fn params(id: usize, is_floating: bool, hide_in_overview: bool) -> TestWindowParams {
    TestWindowParams {
        is_floating,
        rules: Some(ResolvedWindowRules {
            hide_in_overview: hide_in_overview.then_some(true),
            ..ResolvedWindowRules::default()
        }),
        ..TestWindowParams::new(id)
    }
}

/// Ids of every window that a hit test finds somewhere on output 1.
fn windows_hit_on_output(layout: &Layout<TestWindow>) -> BTreeSet<usize> {
    let output = layout.outputs().next().unwrap().clone();
    let mut ids = BTreeSet::new();
    for x in (0..1280).step_by(4) {
        for y in (0..720).step_by(4) {
            let pos = Point::from((f64::from(x), f64::from(y)));
            if let Some((win, _)) = layout.interactive_moved_window_under(&output, pos) {
                ids.insert(*win.id());
            }
            if let Some((win, _)) = layout.window_under(&output, pos) {
                ids.insert(*win.id());
            }
        }
    }
    ids
}

#[track_caller]
fn assert_hit(layout: &Layout<TestWindow>, expected: &[usize]) {
    let expected: BTreeSet<usize> = expected.iter().copied().collect();
    assert_eq!(windows_hit_on_output(layout), expected);
}

#[test]
fn floating_window_cannot_be_hit_in_overview() {
    // Window 2 is a floating window covering the whole output, on top of tiled window 1.
    let mut big = params(2, true, true);
    big.bbox = Rectangle::from_size(Size::from((1280, 720)));

    let mut layout = check_ops([
        Op::AddOutput(1),
        Op::AddWindow {
            params: params(1, false, false),
        },
        Op::AddWindow { params: big },
        Op::CompleteAnimations,
    ]);

    // Outside the overview, the floating window is on top of everything.
    assert_hit(&layout, &[2]);

    // As soon as the overview starts opening, the hidden window can't be hit, and hits go to the
    // window underneath it.
    check_ops_on_layout(&mut layout, [Op::ToggleOverview]);
    assert!(layout.overview_progress.is_some());
    assert_hit(&layout, &[1]);

    // Fully open.
    check_ops_on_layout(&mut layout, [Op::CompleteAnimations]);
    assert_hit(&layout, &[1]);

    // Still hidden while the overview animates closed.
    check_ops_on_layout(&mut layout, [Op::ToggleOverview]);
    assert!(layout.overview_progress.is_some());
    assert_hit(&layout, &[1]);

    // Back to normal once the overview is closed.
    check_ops_on_layout(&mut layout, [Op::CompleteAnimations]);
    assert!(layout.overview_progress.is_none());
    assert_hit(&layout, &[2]);
}

#[test]
fn tiled_window_cannot_be_hit_in_overview() {
    let mut layout = check_ops([
        Op::AddOutput(1),
        Op::AddWindow {
            params: params(1, false, true),
        },
        Op::AddWindow {
            params: params(2, false, false),
        },
        Op::FocusColumnFirst,
        Op::CompleteAnimations,
    ]);
    assert_hit(&layout, &[1, 2]);

    check_ops_on_layout(&mut layout, [Op::ToggleOverview, Op::CompleteAnimations]);
    assert_hit(&layout, &[2]);

    check_ops_on_layout(&mut layout, [Op::ToggleOverview, Op::CompleteAnimations]);
    assert_hit(&layout, &[1, 2]);
}

#[test]
fn window_cannot_be_hit_during_overview_gesture() {
    let mut layout = check_ops([
        Op::AddOutput(1),
        Op::AddWindow {
            params: params(1, false, true),
        },
        Op::AddWindow {
            params: params(2, true, false),
        },
        Op::CompleteAnimations,
    ]);
    assert_hit(&layout, &[1, 2]);

    check_ops_on_layout(
        &mut layout,
        [
            Op::OverviewGestureBegin,
            Op::OverviewGestureUpdate {
                delta: 100.,
                timestamp: Duration::from_millis(10),
            },
        ],
    );
    assert!(layout.overview_progress.is_some());
    assert_hit(&layout, &[2]);
}

#[test]
fn interactively_moved_window_cannot_be_hit_in_overview() {
    let mut layout = check_ops([
        Op::AddOutput(1),
        Op::AddWindow {
            params: params(1, true, true),
        },
        Op::InteractiveMoveBegin {
            window: 1,
            output_idx: 1,
            px: 640.,
            py: 360.,
        },
        Op::InteractiveMoveUpdate {
            window: 1,
            dx: 100.,
            dy: 0.,
            output_idx: 1,
            px: 740.,
            py: 360.,
        },
    ]);
    assert!(matches!(
        layout.interactive_move,
        Some(InteractiveMoveState::Moving(_))
    ));
    assert_hit(&layout, &[1]);

    check_ops_on_layout(&mut layout, [Op::ToggleOverview]);
    assert!(layout.overview_progress.is_some());
    assert!(matches!(
        layout.interactive_move,
        Some(InteractiveMoveState::Moving(_))
    ));
    assert_hit(&layout, &[]);
}

#[test]
fn hide_in_overview_false_is_unaffected() {
    let mut layout = check_ops([
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams {
                rules: Some(ResolvedWindowRules {
                    hide_in_overview: Some(false),
                    ..ResolvedWindowRules::default()
                }),
                ..TestWindowParams::new(1)
            },
        },
        Op::AddWindow {
            params: params(2, true, false),
        },
        Op::ToggleOverview,
        Op::CompleteAnimations,
    ]);
    assert_hit(&layout, &[1, 2]);

    check_ops_on_layout(&mut layout, [Op::ToggleOverview, Op::CompleteAnimations]);
    assert_hit(&layout, &[1, 2]);
}

#[test]
fn render_above_fullscreen_window_cannot_be_hit_in_overview() {
    // Window 2 floats above fullscreen window 1, which has focus, so window 2 is hit-tested through
    // the render-above-fullscreen path rather than the regular floating one.
    let mut above = params(2, true, true);
    above.rules.as_mut().unwrap().render_above_fullscreen = Some(true);

    let mut layout = check_ops([
        Op::AddOutput(1),
        Op::AddWindow { params: above },
        Op::AddWindow {
            params: params(1, false, false),
        },
        Op::FullscreenWindow(1),
        Op::Communicate(1),
        Op::FocusWindow(1),
        Op::CompleteAnimations,
    ]);
    let ws = layout.active_workspace().unwrap();
    assert!(!ws.is_floating_visible());
    assert_hit(&layout, &[1, 2]);

    check_ops_on_layout(&mut layout, [Op::ToggleOverview]);
    assert_hit(&layout, &[1]);

    check_ops_on_layout(&mut layout, [Op::CompleteAnimations]);
    assert_hit(&layout, &[1]);

    check_ops_on_layout(&mut layout, [Op::ToggleOverview, Op::CompleteAnimations]);
    assert_hit(&layout, &[1, 2]);
}

#[test]
fn tab_indicator_leaves_out_hidden_window_in_overview() {
    let mut layout = check_ops([
        Op::AddOutput(1),
        Op::AddWindow {
            params: params(1, false, true),
        },
        Op::AddWindow {
            params: params(2, false, false),
        },
        Op::AddWindow {
            params: params(3, false, false),
        },
        Op::ConsumeOrExpelWindowLeft { id: None },
        Op::FocusColumnFirst,
        Op::ConsumeOrExpelWindowRight { id: None },
        Op::ToggleColumnTabbedDisplay,
        Op::CompleteAnimations,
    ]);

    let tab_count = |layout: &mut Layout<TestWindow>| {
        layout.update_render_elements(None);
        let ws = layout.active_workspace().unwrap();
        let mut cols = ws.scrolling().columns();
        let col = cols.next().unwrap();
        assert!(cols.next().is_none());
        col.rendered_tab_count()
    };

    // Outside the overview every window has a tab.
    assert_eq!(tab_count(&mut layout), 3);

    // In the overview the hidden window has none, and neither its tab nor its tile can be hit.
    check_ops_on_layout(&mut layout, [Op::ToggleOverview, Op::CompleteAnimations]);
    assert_eq!(tab_count(&mut layout), 2);
    assert_hit(&layout, &[2, 3]);

    check_ops_on_layout(&mut layout, [Op::ToggleOverview, Op::CompleteAnimations]);
    assert_eq!(tab_count(&mut layout), 3);
}

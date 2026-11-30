use proptest::prelude::*;
use proptest_derive::Arbitrary;

use super::*;

fn create_thumbnail() -> Thumbnail {
    Thumbnail {
        id: MappedId::next(),
        timestamp: None,
        on_current_output: false,
        on_current_workspace: false,
        app_id: None,
        size: Size::new(100, 100),
        clock: Clock::with_time(Duration::ZERO),
        config: niri_config::MruPreviews::default(),
        open_animation: None,
        move_animation: None,
        title_texture: Default::default(),
        background: RefCell::new(FocusRing::new(Default::default())),
        border: RefCell::new(FocusRing::new(Default::default())),
    }
}

#[test]
fn remove_last_window_out_of_two() {
    let ops = [Op::Backward, Op::Remove(1)];

    let thumbnails = vec![create_thumbnail(), create_thumbnail()];
    let current_id = thumbnails.first().map(|t| t.id);
    let mut mru = WindowMru {
        thumbnails,
        current_id,
        scope: MruScope::All,
        app_id_filter: None,
    };

    check_ops(&mut mru, &ops);
}

fn arbitrary_scope() -> impl Strategy<Value = MruScope> {
    prop_oneof![
        Just(MruScope::All),
        Just(MruScope::Output),
        Just(MruScope::Workspace),
    ]
}

fn arbitrary_filter() -> impl Strategy<Value = MruFilter> {
    prop_oneof![Just(MruFilter::All), Just(MruFilter::AppId)]
}

fn arbitrary_app_id() -> impl Strategy<Value = Option<String>> {
    prop_oneof![Just(None), Just(Some(1)), Just(Some(2))]
        .prop_map(|id| id.map(|id| format!("app-{id}")))
}

prop_compose! {
    fn arbitrary_thumbnail()(
        timestamp: Option<Duration>,
        on_current_output: bool,
        on_current_workspace: bool,
        app_id in arbitrary_app_id(),
    ) -> Thumbnail {
        let mut thumbnail = create_thumbnail();
        thumbnail.timestamp = timestamp;
        thumbnail.on_current_workspace = on_current_workspace;
        thumbnail.on_current_output = on_current_output;
        thumbnail.app_id = app_id;
        thumbnail
    }
}

prop_compose! {
    fn arbitrary_mru()(
        thumbnails in proptest::collection::vec(arbitrary_thumbnail(), 1..10),
    ) -> WindowMru {
        let current_id = thumbnails.first().map(|t| t.id);
        WindowMru {
            thumbnails,
            current_id,
            scope: MruScope::All,
            app_id_filter: None,
        }
    }
}

#[derive(Debug, Clone, Arbitrary)]
enum Op {
    Forward,
    Backward,
    First,
    Last,
    SetScope(#[proptest(strategy = "arbitrary_scope()")] MruScope),
    SetFilter(#[proptest(strategy = "arbitrary_filter()")] MruFilter),
    Remove(#[proptest(strategy = "1..10usize")] usize),
}

impl Op {
    fn apply(&self, mru: &mut WindowMru) {
        match self {
            Op::Forward => mru.forward(),
            Op::Backward => mru.backward(),
            Op::First => mru.first(),
            Op::Last => mru.last(),
            Op::SetScope(scope) => {
                mru.set_scope(*scope);
            }
            Op::SetFilter(filter) => {
                mru.set_filter(*filter);
            }
            Op::Remove(idx) => {
                if *idx < mru.thumbnails.len() {
                    mru.remove_by_idx(*idx);
                }
            }
        }
    }
}

fn check_ops(mru: &mut WindowMru, ops: &[Op]) {
    for op in ops {
        op.apply(mru);
        mru.verify_invariants();
    }
}

proptest! {
    #[test]
    fn random_operations_dont_panic(
        mut mru in arbitrary_mru(),
        ops: Vec<Op>,
    ) {
        check_ops(&mut mru, &ops);
    }
}

mod hide_in_recent_windows {
    use std::collections::BTreeSet;

    use wayland_client::protocol::wl_surface::WlSurface;

    use super::*;
    use crate::tests::client::ClientId;
    use crate::tests::fixture::Fixture;

    const CONFIG: &str = r#"
window-rule {
    match app-id="^mirror-"
    hide-in-recent-windows true
}

window-rule {
    match title="^panel$"
    hide-in-recent-windows true
}
"#;

    fn set_up() -> (Fixture, ClientId) {
        let config = Config::parse_mem(CONFIG).unwrap();
        let mut f = Fixture::with_config(config);
        f.add_output(1, (1920, 1080));
        let id = f.add_client();
        (f, id)
    }

    fn create_window(f: &mut Fixture, id: ClientId, app_id: &str, title: &str) -> WlSurface {
        let window = f.client(id).create_window();
        let surface = window.surface.clone();
        window.set_app_id(app_id);
        window.set_title(title);
        window.commit();
        f.roundtrip(id);

        let window = f.client(id).window(&surface);
        window.attach_new_buffer();
        window.ack_last_and_commit();
        f.roundtrip(id);

        surface
    }

    fn title_of(mapped: &Mapped) -> String {
        with_toplevel_role(mapped.toplevel(), |role| role.title.clone()).unwrap()
    }

    fn id_of(f: &mut Fixture, title: &str) -> MappedId {
        f.niri()
            .layout
            .windows()
            .map(|(_, mapped)| mapped)
            .find(|mapped| title_of(mapped) == title)
            .unwrap()
            .id()
    }

    /// Gives the windows focus timestamps in the order of `titles`, oldest first.
    fn set_focus_order(f: &mut Fixture, titles: &[&str]) {
        for (secs, title) in (1..).zip(titles) {
            let mapped = f
                .niri()
                .layout
                .workspaces_mut()
                .flat_map(|ws| ws.windows_mut())
                .find(|mapped| title_of(mapped) == *title)
                .unwrap();
            mapped.set_focus_timestamp(Duration::from_secs(secs));
        }
    }

    fn titles(f: &mut Fixture, wmru: &WindowMru) -> Vec<String> {
        let niri = f.niri();
        wmru.thumbnails()
            .map(|t| {
                let (_, mapped) = niri.layout.windows().find(|(_, m)| m.id() == t.id).unwrap();
                title_of(mapped)
            })
            .collect()
    }

    #[test]
    fn hidden_windows_are_left_out() {
        let (mut f, id) = set_up();
        create_window(&mut f, id, "browser", "web");
        create_window(&mut f, id, "mirror-glass", "glass");
        create_window(&mut f, id, "editor", "code");
        // Hidden by title even though its app id has a visible window.
        create_window(&mut f, id, "editor", "panel");
        set_focus_order(&mut f, &["web", "glass", "code", "panel"]);

        let wmru = WindowMru::new(f.niri());
        wmru.verify_invariants();
        assert_eq!(titles(&mut f, &wmru), ["code", "web"]);
        assert_eq!(wmru.current_id, Some(id_of(&mut f, "code")));
    }

    #[test]
    fn hidden_windows_are_left_out_of_app_id_cycling() {
        let (mut f, id) = set_up();
        create_window(&mut f, id, "editor", "code");
        create_window(&mut f, id, "editor", "code 2");
        create_window(&mut f, id, "editor", "panel");
        create_window(&mut f, id, "mirror-glass", "glass");
        create_window(&mut f, id, "mirror-glass", "glass 2");
        create_window(&mut f, id, "browser", "web");
        // The hidden windows are the most recently focused ones.
        set_focus_order(
            &mut f,
            &["web", "code 2", "code", "glass 2", "panel", "glass"],
        );

        // Filtering by the app id of the current window picks the most recent visible window.
        let mut wmru = WindowMru::new(f.niri());
        assert_eq!(wmru.set_filter(MruFilter::AppId), Some(None));
        wmru.verify_invariants();
        assert_eq!(wmru.app_id_filter.as_deref(), Some("editor"));
        assert_eq!(titles(&mut f, &wmru), ["code", "code 2"]);

        // Cycling within the app id alternates between the visible windows and never lands on the
        // hidden one.
        let code = id_of(&mut f, "code");
        let code_2 = id_of(&mut f, "code 2");
        for expected in [code_2, code, code_2, code] {
            wmru.forward();
            assert_eq!(wmru.current_id, Some(expected));
        }
        for expected in [code_2, code] {
            wmru.backward();
            assert_eq!(wmru.current_id, Some(expected));
        }
    }

    #[test]
    fn rule_is_reevaluated_when_title_changes() {
        let (mut f, id) = set_up();
        create_window(&mut f, id, "browser", "web");
        let surface = create_window(&mut f, id, "editor", "code");
        set_focus_order(&mut f, &["web", "code"]);

        let wmru = WindowMru::new(f.niri());
        let all: BTreeSet<_> = titles(&mut f, &wmru).into_iter().collect();
        assert_eq!(all, BTreeSet::from(["code".to_owned(), "web".to_owned()]));

        let window = f.client(id).window(&surface);
        window.set_title("panel");
        window.commit();
        f.double_roundtrip(id);

        let wmru = WindowMru::new(f.niri());
        assert_eq!(titles(&mut f, &wmru), ["web"]);
    }

    #[test]
    fn switching_from_hidden_focused_window_selects_most_recent_window() {
        let (mut f, id) = set_up();
        create_window(&mut f, id, "browser", "web");
        create_window(&mut f, id, "editor", "code");
        create_window(&mut f, id, "mirror-glass", "glass");
        set_focus_order(&mut f, &["web", "code", "glass"]);

        // The hidden window has focus, so it isn't the first entry in the switcher. Opening the
        // switcher must select the most recent window rather than skip past it.
        let glass = f
            .niri()
            .layout
            .windows()
            .find(|(_, m)| title_of(m) == "glass")
            .map(|(_, m)| m.window.clone())
            .unwrap();
        f.niri().layout.activate_window(&glass);
        assert_eq!(
            f.niri().layout.focus().map(|m| m.id()),
            Some(id_of(&mut f, "glass"))
        );

        f.niri_state().do_action(
            Action::MruAdvance {
                direction: MruDirection::Forward,
                scope: None,
                filter: None,
            },
            false,
        );

        let current = f.niri().window_mru_ui.current_window_id();
        assert_eq!(current, Some(id_of(&mut f, "code")));
    }

    #[test]
    fn switching_from_visible_focused_window_selects_next_window() {
        let (mut f, id) = set_up();
        create_window(&mut f, id, "browser", "web");
        create_window(&mut f, id, "mirror-glass", "glass");
        create_window(&mut f, id, "editor", "code");
        set_focus_order(&mut f, &["web", "glass", "code"]);

        let code = f
            .niri()
            .layout
            .windows()
            .find(|(_, m)| title_of(m) == "code")
            .map(|(_, m)| m.window.clone())
            .unwrap();
        f.niri().layout.activate_window(&code);

        f.niri_state().do_action(
            Action::MruAdvance {
                direction: MruDirection::Forward,
                scope: None,
                filter: None,
            },
            false,
        );

        let current = f.niri().window_mru_ui.current_window_id();
        assert_eq!(current, Some(id_of(&mut f, "web")));
    }
}

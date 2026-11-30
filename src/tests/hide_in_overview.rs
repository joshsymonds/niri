use niri_config::Config;
use smithay::backend::renderer::element::{Element as _, Id};
use wayland_client::protocol::wl_surface::WlSurface;

use super::client::ClientId;
use super::*;
use crate::render_helpers::{RenderCtx, RenderTarget};
use crate::utils::with_toplevel_role;

const CONFIG: &str = r#"
window-rule {
    match app-id="^mirror-"
    open-floating true
    hide-in-overview true
}

window-rule {
    match title="^hidden$"
    hide-in-overview true
}

window-rule {
    match app-id="^mirror-"
    render-above-fullscreen true
}
"#;

fn set_up() -> (Fixture, ClientId) {
    let config = Config::parse_mem(CONFIG).unwrap();
    let mut f = Fixture::with_config(config);
    f.niri_state().backend.headless().add_renderer().unwrap();
    f.add_output(1, (1920, 1080));
    let id = f.add_client();

    // Freeze the clock so that animations only advance when the test says so.
    f.niri().clock.set_rate(0.0);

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
    window.set_size(300, 200);
    window.ack_last_and_commit();
    f.double_roundtrip(id);

    surface
}

/// Render element id of the server-side surface of the window with this title.
fn surface_id(f: &mut Fixture, title: &str) -> Id {
    let (_, mapped) = f
        .niri()
        .layout
        .windows()
        .find(|(_, mapped)| {
            with_toplevel_role(mapped.toplevel(), |role| role.title.clone()).as_deref()
                == Some(title)
        })
        .unwrap();
    Id::from_wayland_resource(mapped.toplevel().wl_surface())
}

/// Ids of all elements rendered for output 1.
fn render(f: &mut Fixture) -> Vec<Id> {
    let output = f.niri_output(1);
    let state = f.niri_state();
    state.niri.update_render_elements(Some(&output));

    let niri = &state.niri;
    state
        .backend
        .with_primary_renderer(|renderer| {
            let mut ids = Vec::new();
            let ctx = RenderCtx {
                renderer,
                target: RenderTarget::Output,
                xray: None,
            };
            niri.render(ctx, &output, false, &mut |elem| {
                ids.push(elem.id().clone());
            });
            ids
        })
        .unwrap()
}

fn toggle_overview(f: &mut Fixture) {
    f.niri().layout.toggle_overview();
}

#[test]
fn egl_hidden_window_is_not_rendered_in_overview() {
    let (mut f, id) = set_up();
    create_window(&mut f, id, "editor", "code");
    create_window(&mut f, id, "mirror-glass", "glass");
    create_window(&mut f, id, "editor", "hidden");
    f.niri_complete_animations();

    let code = surface_id(&mut f, "code");
    let glass = surface_id(&mut f, "glass");
    let hidden = surface_id(&mut f, "hidden");
    assert!(f.niri().layout.windows().any(|(_, m)| m.is_floating()));

    // Outside the overview every window is drawn.
    let ids = render(&mut f);
    assert!(ids.contains(&code));
    assert!(ids.contains(&glass));
    assert!(ids.contains(&hidden));

    // While the overview animates open, the hidden windows are already gone.
    toggle_overview(&mut f);
    let ids = render(&mut f);
    assert!(ids.contains(&code));
    assert!(!ids.contains(&glass));
    assert!(!ids.contains(&hidden));

    // Fully open.
    f.niri_complete_animations();
    let ids = render(&mut f);
    assert!(ids.contains(&code));
    assert!(!ids.contains(&glass));
    assert!(!ids.contains(&hidden));

    // Still gone while the overview animates closed.
    toggle_overview(&mut f);
    let ids = render(&mut f);
    assert!(ids.contains(&code));
    assert!(!ids.contains(&glass));
    assert!(!ids.contains(&hidden));

    // Back once the overview is closed.
    f.niri_complete_animations();
    let ids = render(&mut f);
    assert!(ids.contains(&code));
    assert!(ids.contains(&glass));
    assert!(ids.contains(&hidden));
}

#[test]
fn egl_rule_is_reevaluated_when_title_changes() {
    let (mut f, id) = set_up();
    create_window(&mut f, id, "editor", "code");
    let surface = create_window(&mut f, id, "editor", "notes");
    toggle_overview(&mut f);
    f.niri_complete_animations();

    let notes = surface_id(&mut f, "notes");
    assert!(render(&mut f).contains(&notes));

    let window = f.client(id).window(&surface);
    window.set_title("hidden");
    window.commit();
    f.double_roundtrip(id);
    assert!(!render(&mut f).contains(&notes));

    let window = f.client(id).window(&surface);
    window.set_title("notes");
    window.commit();
    f.double_roundtrip(id);
    assert!(render(&mut f).contains(&notes));
}

/// Closes a hidden window while the overview is open, then a visible one.
fn check_closing_hidden_window(app_id: &str, title: &str, floating: bool) {
    let (mut f, id) = set_up();
    let hidden = create_window(&mut f, id, app_id, title);
    let notes = create_window(&mut f, id, "editor", "notes");
    let is_floating = |f: &mut Fixture, title: &str| {
        f.niri()
            .layout
            .windows()
            .find(|(_, m)| {
                with_toplevel_role(m.toplevel(), |role| role.title.clone()).as_deref()
                    == Some(title)
            })
            .unwrap()
            .1
            .is_floating()
    };
    assert_eq!(is_floating(&mut f, title), floating);
    toggle_overview(&mut f);
    f.niri_complete_animations();
    let before = render(&mut f);

    // Close the hidden window. The clock is frozen, so its close animation stays on screen.
    let window = f.client(id).window(&hidden);
    window.attach_null();
    window.commit();
    f.double_roundtrip(id);
    assert_eq!(f.niri().layout.windows().count(), 1);
    assert!(f.niri().layout.are_animations_ongoing(None));

    // Nothing new is drawn for the closing window.
    let after = render(&mut f);
    let new: Vec<_> = after.iter().filter(|id| !before.contains(id)).collect();
    assert!(new.is_empty(), "new elements rendered: {new:?}");

    // Whereas a visible window's close animation is drawn.
    let window = f.client(id).window(&notes);
    window.attach_null();
    window.commit();
    f.double_roundtrip(id);
    assert_eq!(f.niri().layout.windows().count(), 0);

    let closed = render(&mut f);
    assert!(
        closed.iter().any(|id| !after.contains(id)),
        "the visible window's close animation should render"
    );
}

#[test]
fn egl_render_above_fullscreen_window_is_not_rendered_in_overview() {
    let (mut f, id) = set_up();
    create_window(&mut f, id, "mirror-glass", "glass");
    let surface = create_window(&mut f, id, "editor", "code");

    // Fullscreen the tiled window. It keeps focus, so only render-above-fullscreen floating
    // windows are drawn on top of it.
    let window = f.client(id).window(&surface);
    window.set_fullscreen(None);
    window.commit();
    f.double_roundtrip(id);
    let window = f.client(id).window(&surface);
    window.set_size(1920, 1080);
    window.ack_last_and_commit();
    f.double_roundtrip(id);
    f.niri_complete_animations();

    let ws = f.niri().layout.active_workspace().unwrap();
    assert!(!ws.is_floating_visible());

    let code = surface_id(&mut f, "code");
    let glass = surface_id(&mut f, "glass");

    // Outside the overview, the floating window renders above the fullscreen one.
    let ids = render(&mut f);
    assert!(ids.contains(&code));
    assert!(ids.contains(&glass));

    // In the overview, it is hidden like any other hide-in-overview window.
    toggle_overview(&mut f);
    let ids = render(&mut f);
    assert!(ids.contains(&code));
    assert!(!ids.contains(&glass));

    f.niri_complete_animations();
    let ids = render(&mut f);
    assert!(ids.contains(&code));
    assert!(!ids.contains(&glass));

    toggle_overview(&mut f);
    f.niri_complete_animations();
    let ids = render(&mut f);
    assert!(ids.contains(&glass));
}

#[test]
fn egl_closing_hidden_floating_window_is_not_rendered_in_overview() {
    check_closing_hidden_window("mirror-glass", "glass", true);
}

#[test]
fn egl_closing_hidden_tiled_window_is_not_rendered_in_overview() {
    check_closing_hidden_window("editor", "hidden", false);
}

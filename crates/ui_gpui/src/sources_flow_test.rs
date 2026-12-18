//! Headless GPUI regression tests for `Route::Sources` scroll preservation,
//! setup metadata retention, focus hygiene, and single-pass refresh behavior.

use crate::app::TimbreApp;
use crate::app::state::sources_setup::{AuthFlow, AuthFlowKind};
use crate::app::state::{ActiveLinkFlow, Route};
use crate::host::{AppHost, SavedServer};
use crate::scale::px;
use crate::sources_test_host::{SourcesTestHost, sample_providers};
use gpui::{Entity, TestAppContext, VisualTestContext, point};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use timbre_client_kernel::{
    AuthMode, LinkPoll, LinkStart, ProviderSetup, ProviderSetupState, ServerId,
};

fn mount_sources(
    cx: &mut TestAppContext,
    count: usize,
) -> (
    Entity<TimbreApp>,
    Arc<SourcesTestHost>,
    &mut VisualTestContext,
) {
    let providers = sample_providers(count);
    let host = Arc::new(SourcesTestHost::new(providers.clone()));
    let shared = Arc::clone(&host) as Arc<dyn AppHost>;
    let (app, vcx) = cx.add_window_view(|window, cx| {
        let mut app = TimbreApp::new(shared, window, cx);
        app.state.reduce_motion = true;
        app.state.connection.connected_server = Some(SavedServer {
            server_id: ServerId::new("srv-test").expect("valid id"),
            name: "Local".to_owned(),
            base_url: "https://127.0.0.1:4533".to_owned(),
            auth_mode: AuthMode::ApiKey,
            username: Some("listener".to_owned()),
        });
        app.state.sources.providers = providers;
        app.state.route = Route::Sources;
        app
    });
    let _ = vcx.refresh();
    vcx.run_until_parked();
    (app, host, vcx)
}

fn paste_and_link(app: &Entity<TimbreApp>, vcx: &mut VisualTestContext, pid: &str, token: &str) {
    let id = pid.to_owned();
    vcx.update(|window, cx| {
        app.update(cx, |a, cx| a.action_start_sign_in(id, None, window, cx));
    });
    let _ = vcx.refresh();
    let link_focused =
        vcx.update(|window, cx| app.read(cx).provider_link_input.read(cx).is_focused(window));
    assert!(
        link_focused,
        "paste input should be focused when flow opens"
    );

    let tok = token.to_owned();
    vcx.update(|_, cx| {
        app.update(cx, |a, cx| {
            a.provider_link_input
                .update(cx, |i, cx| i.set_value(tok, cx));
            a.action_submit_pasted_secret(cx);
        });
    });
    vcx.run_until_parked();
    let _ = vcx.refresh();
}

#[gpui::test]
fn linking_a_source_preserves_scroll_setup_focus_and_avoids_duplicate_refresh(
    cx: &mut TestAppContext,
) {
    let (app, host, vcx) = mount_sources(cx, 10);

    // Open Configure on prov-07 and scroll down to the bottom of the form.
    vcx.update(|window, cx| {
        app.update(cx, |a, cx| {
            a.action_toggle_configure("prov-07".to_owned(), window, cx);
        });
    });
    vcx.run_until_parked();
    let _ = vcx.refresh();
    let scrolled_y = vcx.update(|_, cx| {
        let a = app.read(cx);
        let max_y = crate::scale::design(a.sources_scroll.max_offset().y);
        assert!(
            max_y > 600.0,
            "expected scrollable Configure section: {max_y}"
        );
        a.sources_scroll.set_offset(point(px(0.0), px(-max_y)));
        -max_y
    });
    let _ = vcx.refresh();

    // Submit pasted secret: server reply omits setup fields, yet scroll must
    // stay anchored, setup fields must not collapse, and only one refresh fires.
    paste_and_link(&app, vcx, "prov-07", "tok-07");

    let (y1, route1, linked, state1, cfg_len, root_focused, lists, syncs) =
        vcx.update(|window, cx| {
            let a = app.read(cx);
            let p = a.state.sources.provider("prov-07").expect("prov-07");
            (
                crate::scale::design(a.sources_scroll.offset().y),
                a.state.route.clone(),
                p.account_linked,
                p.setup.setup_state,
                p.setup.config_fields.len(),
                a.focus.is_focused(window),
                host.list_calls.load(Ordering::SeqCst),
                host.sync_calls.load(Ordering::SeqCst),
            )
        });
    assert_eq!(route1, Route::Sources);
    assert!(linked);
    assert_eq!(state1, ProviderSetupState::Linked);
    assert_eq!(cfg_len, 4);
    assert!(
        root_focused,
        "root focus should return after link input unmounts"
    );
    assert_eq!(
        lists, 1,
        "expected a single list_providers refresh after link"
    );
    assert_eq!(syncs, 1);
    assert!(
        (y1 - scrolled_y).abs() < 2.0,
        "scroll jumped from {scrolled_y} to {y1}"
    );

    // Connect a second provider immediately afterward without losing context.
    paste_and_link(&app, vcx, "prov-08", "tok-08");

    let (y2, route2, linked8, lists2) = vcx.update(|_, cx| {
        let a = app.read(cx);
        (
            crate::scale::design(a.sources_scroll.offset().y),
            a.state.route.clone(),
            a.state
                .sources
                .provider("prov-08")
                .is_some_and(|p| p.account_linked),
            host.list_calls.load(Ordering::SeqCst),
        )
    });
    assert_eq!(route2, Route::Sources);
    assert!(linked8);
    assert_eq!(lists2, 2);
    assert!(
        (y2 - scrolled_y).abs() < 2.0,
        "scroll jumped on second link: {scrolled_y} -> {y2}"
    );
}

#[gpui::test]
fn settling_background_flow_does_not_steal_configure_input_focus(cx: &mut TestAppContext) {
    let (app, _host, vcx) = mount_sources(cx, 8);

    // Open Configure on prov-05 and focus one of its text inputs.
    vcx.update(|window, cx| {
        app.update(cx, |a, cx| {
            a.action_toggle_configure("prov-05".to_owned(), window, cx);
        });
    });
    vcx.run_until_parked();
    let _ = vcx.refresh();

    let cancel = vcx.update(|window, cx| {
        app.update(cx, |a, cx| {
            let input_focus = a.setup_inputs[1].1.read(cx).focus_handle().clone();
            input_focus.focus(window, cx);
            let flow = AuthFlow::new(
                "prov-04".to_owned(),
                "Provider 04".to_owned(),
                AuthFlowKind::Loopback {
                    url: "https://auth.example/login".to_owned(),
                },
            );
            let cancel = Arc::clone(&flow.cancel);
            a.state.sources.setup.flow = Some(flow);
            cancel
        })
    });
    let _ = vcx.refresh();

    // Settle prov-04 in the background with a server reply lacking setup fields.
    vcx.update(|_, cx| {
        app.update(cx, |a, cx| {
            let mut reply = a
                .state
                .sources
                .provider("prov-04")
                .expect("prov-04")
                .clone();
            reply.account_linked = true;
            reply.setup = ProviderSetup::default();
            a.settle_flow(&cancel, Ok(LinkPoll::Linked(Box::new(reply))), cx);
        });
    });
    vcx.run_until_parked();
    let _ = vcx.refresh();

    let still_focused =
        vcx.update(|window, cx| app.read(cx).setup_inputs[1].1.read(cx).is_focused(window));
    assert!(
        still_focused,
        "background settle_flow should not steal focus from an open Configure input"
    );
}

#[gpui::test]
fn legacy_link_save_toggle_and_empty_refresh_preserve_sources_context(cx: &mut TestAppContext) {
    let (app, host, vcx) = mount_sources(cx, 10);

    // Open Configure on prov-06, scroll down, and complete legacy link on prov-06.
    vcx.update(|window, cx| {
        app.update(cx, |a, cx| {
            a.action_toggle_configure("prov-06".to_owned(), window, cx);
        });
    });
    vcx.run_until_parked();
    let _ = vcx.refresh();
    let scrolled_y = vcx.update(|_, cx| {
        let a = app.read(cx);
        let y = -500.0;
        a.sources_scroll.set_offset(point(px(0.0), px(y)));
        y
    });
    let _ = vcx.refresh();

    vcx.update(|_, cx| {
        app.update(cx, |a, cx| {
            a.state.sources.active_link = Some(ActiveLinkFlow {
                provider_id: "prov-06".to_owned(),
                display_name: "Provider 06".to_owned(),
                start: LinkStart::TokenPrompt {
                    instructions: "Paste".to_owned(),
                },
                submitting: false,
                error: None,
                copied_until: None,
            });
            a.provider_link_input
                .update(cx, |i, cx| i.set_value("legacy-tok", cx));
            a.action_complete_provider_link(cx);
        });
    });
    vcx.run_until_parked();
    let _ = vcx.refresh();

    let (y_legacy, lists_legacy, linked6) = vcx.update(|_, cx| {
        let a = app.read(cx);
        (
            crate::scale::design(a.sources_scroll.offset().y),
            host.list_calls.load(Ordering::SeqCst),
            a.state
                .sources
                .provider("prov-06")
                .is_some_and(|p| p.account_linked),
        )
    });
    assert!(linked6);
    assert_eq!(lists_legacy, 1);
    assert!((y_legacy - scrolled_y).abs() < 2.0);

    // Save config and toggle another source: scroll stays stable.
    vcx.update(|_, cx| {
        app.update(cx, |a, cx| {
            a.setup_inputs[1]
                .1
                .update(cx, |i, cx| i.set_value("updated", cx));
            a.action_save_provider_config(cx);
        });
    });
    vcx.run_until_parked();
    let _ = vcx.refresh();
    vcx.update(|_, cx| {
        app.update(cx, |a, cx| {
            a.action_toggle_provider_enabled("prov-07".to_owned(), cx);
        });
    });
    vcx.run_until_parked();
    let _ = vcx.refresh();
    let y_after_setup =
        vcx.update(|_, cx| crate::scale::design(app.read(cx).sources_scroll.offset().y));
    assert!((y_after_setup - scrolled_y).abs() < 2.0);

    // Unlink prov-06: only one extra list_providers refresh, badge clears.
    let before_unlink = host.list_calls.load(Ordering::SeqCst);
    vcx.update(|_, cx| {
        app.update(cx, |a, cx| {
            a.action_unlink_provider("prov-06".to_owned(), cx);
        });
    });
    vcx.run_until_parked();
    let _ = vcx.refresh();
    assert_eq!(host.list_calls.load(Ordering::SeqCst), before_unlink + 1);

    // Stale out-of-order refresh snapshots must be ignored.
    let stale_applied = vcx.update(|_, cx| {
        app.update(cx, |a, _| {
            let stale_seq = a.state.sources.providers_refresh_seq.wrapping_sub(1);
            a.state
                .sources
                .apply_providers_refresh(stale_seq, Vec::new())
        })
    });
    assert!(!stale_applied);

    // An empty list_providers reply while online must not kick the user off Sources.
    host.return_empty_list.store(true, Ordering::SeqCst);
    vcx.update(|_, cx| {
        app.update(cx, TimbreApp::action_refresh_providers);
    });
    vcx.run_until_parked();
    let _ = vcx.refresh();
    let route = vcx.update(|_, cx| app.read(cx).state.route.clone());
    assert_eq!(route, Route::Sources);
}

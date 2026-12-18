//! Headless tests of views that must not keep what belonged to the previous
//! account, page, or queue.

use crate::app::state::Route;
use crate::app::state::remote::{RemotePage, RemoteRef};
use crate::app::state::sources::MAX_ENTITIES;
use crate::player_recovery_test::mount;
use crate::unified_catalog_test::pitem;
use gpui::{ScrollStrategy, TestAppContext};
use timbre_client_kernel::{EntityKind, Mix, MixKind, MixSection, MixSectionState};

fn section(provider: &str) -> MixSection {
    MixSection {
        provider: provider.to_owned(),
        provider_name: provider.to_owned(),
        state: MixSectionState::Ok,
        error: None,
        mixes: vec![Mix {
            kind: MixKind::Playlist,
            item: pitem(&format!("{provider}~m1"), EntityKind::Playlist, "Mix"),
        }],
    }
}

#[gpui::test]
fn a_home_reply_requested_before_an_unlink_is_dropped(cx: &mut TestAppContext) {
    let (app, host, vcx) = mount(cx, &["a"]);
    host.mix_replies
        .lock()
        .expect("lock")
        .extend([vec![section("one"), section("two")], vec![section("two")]]);
    vcx.update(|_, cx| {
        app.update(cx, |a, cx| {
            a.state.route = Route::Home;
            a.state.home.loaded_stored = true;
            a.action_refresh_home(cx);
            a.state.home.account_changed("one");
        });
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let home = &app.read(cx).state.home;
        let shown: Vec<_> = home.sections.iter().map(|s| s.provider.as_str()).collect();
        assert_eq!(shown, ["two"]);
        assert!(home.oldest_fetched_at_ms.is_some());
    });
    assert!(host.mix_replies.lock().expect("lock").is_empty());
}

#[gpui::test]
fn another_collection_opens_at_its_top(cx: &mut TestAppContext) {
    let (app, _host, vcx) = mount(cx, &["a"]);
    vcx.simulate_resize(gpui::size(gpui::px(1_280.0), gpui::px(800.0)));
    let page = |id: &str| RemotePage::Collection {
        reference: RemoteRef {
            provider: "one".to_owned(),
            id: id.to_owned(),
        },
        title: "Mix".to_owned(),
        art_id: None,
    };
    let mut offsets = Vec::new();
    for id in ["one~pl1", "one~pl2"] {
        vcx.update(|window, cx| {
            app.update(cx, |a, cx| a.open_remote_page(page(id), Some(window), cx));
        });
        vcx.run_until_parked();
        let _ = vcx.refresh();
        vcx.run_until_parked();
        let top = |cx: &mut gpui::App| {
            let handle = app.read(cx).remote_collection_scroll.0.borrow();
            f32::from(handle.base_handle.offset().y)
        };
        offsets.push(vcx.update(|_, cx| top(cx)));
        vcx.update(|_, cx| {
            app.update(cx, |a, cx| {
                a.remote_collection_scroll
                    .scroll_to_item(60, ScrollStrategy::Top);
                cx.notify();
            });
        });
        vcx.run_until_parked();
        let scrolled = vcx.update(|_, cx| top(cx));
        assert!(scrolled < -100.0, "{id} did not scroll: {scrolled}");
    }
    assert_eq!(offsets, [0.0, 0.0]);
}

#[gpui::test]
fn browsing_does_not_evict_the_tracks_of_the_queue(cx: &mut TestAppContext) {
    let (app, _host, vcx) = mount(cx, &["one~playing", "one~next"]);
    vcx.update(|_, cx| {
        app.update(cx, |a, _| {
            let entity = |id: &str| pitem(id, EntityKind::Track, "Song").to_federated_entity();
            a.remember_entities(["one~playing", "one~next", "one~gone"].map(entity));
            a.remember_entities((0..MAX_ENTITIES).map(|i| entity(&format!("one~{i}"))));
            let known = &a.state.sources.entities_by_id;
            assert_eq!(known.len(), MAX_ENTITIES);
            assert!(known.contains_key("one~playing"));
            assert!(known.contains_key("one~next"));
            assert!(!known.contains_key("one~gone"));
        });
    });
}

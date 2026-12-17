//! Polls the window's GPU adapter so continuous animations can drop to the
//! software pace in `frame_clock` while gpui renders through WARP.

use crate::app::TimbreApp;
use crate::frame_clock::{SoftwareRender, software_render};
use crate::log_events::SOFTWARE_RENDER_CHANGED;
use gpui::{Context, Window};
use std::time::Duration;
use timbre_client_kernel::{Level, LogValue};

// gpui reads the vendor driver version by loading its API DLL on every
// `gpu_specs()` call, so the probe stays coarse.
const PROBE_INTERVAL: Duration = Duration::from_secs(10);

impl TimbreApp {
    pub(crate) fn start_render_probe(window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let alive = this.update_in(cx, |app, window, cx| {
                    app.refresh_render_mode(window, cx);
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor().timer(PROBE_INTERVAL).await;
            }
        })
        .detach();
    }

    fn refresh_render_mode(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(specs) = window.gpu_specs() else {
            return;
        };
        let software = specs.is_software_emulated;
        if software == software_render(cx) {
            return;
        }
        cx.set_global(SoftwareRender(software));
        self.host.logger().emit(
            if software { Level::Warn } else { Level::Info },
            SOFTWARE_RENDER_CHANGED,
            &[
                ("software", software.log_value()),
                ("adapter", specs.device_name.as_str().log_value()),
            ],
        );
        self.sync_leaf_views(cx);
    }
}

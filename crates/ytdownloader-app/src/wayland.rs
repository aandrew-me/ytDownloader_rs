use std::sync::OnceLock;

use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

// GPUI uses one display connection for the lifetime of the app.
static BACKDROP_BLUR: OnceLock<bool> = OnceLock::new();

struct Registry;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Registry {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

wayland_client::delegate_noop!(Registry: ignore XdgActivationV1);

pub fn supports_backdrop_blur() -> bool {
    BACKDROP_BLUR.get().copied().unwrap_or(false)
}

pub fn detect_backdrop_blur(window: &gpui_kit::Window) {
    BACKDROP_BLUR.get_or_init(|| {
        let Ok(handle) = window.display_handle() else {
            return false;
        };
        let RawDisplayHandle::Wayland(display) = handle.as_raw() else {
            return false;
        };
        // The live window owns the display. The temporary backend only borrows it.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        registry_queue_init::<Registry>(&connection).is_ok_and(|(globals, _)| {
            globals.contents().with_list(|globals| {
                globals.iter().any(|global| {
                    matches!(
                        global.interface.as_str(),
                        "ext_background_effect_manager_v1" | "org_kde_kwin_blur_manager"
                    )
                })
            })
        })
    });
}

/// Forward the desktop launcher's token on the same connection that owns the surface.
/// GPUI otherwise requests a fresh token based on input received by this window.
pub fn activate(window: &gpui_kit::Window, token: &str) -> Option<()> {
    if token.is_empty() || token.contains('\0') {
        return None;
    }
    let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
        return None;
    };
    let RawWindowHandle::Wayland(surface) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    // Both handles are borrowed from the live window. The foreign backend neither owns
    // the display nor takes over GPUI's proxies, and is dropped before returning.
    let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
    let surface_id =
        unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast()) }
            .ok()?;
    let connection = Connection::from_backend(backend);
    let surface = WlSurface::from_id(&connection, surface_id).ok()?;
    let (globals, queue) = registry_queue_init::<Registry>(&connection).ok()?;
    let activation: XdgActivationV1 = globals.bind(&queue.handle(), 1..=1, ()).ok()?;
    activation.activate(token.to_owned(), &surface);
    activation.destroy();
    connection.flush().ok()
}

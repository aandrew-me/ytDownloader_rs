//! Frame-rate-independent smooth vertical scrolling wrapper for GPUI scroll containers.

use std::panic::Location;
use std::time::Instant;

use gpui_kit::base::{InteractiveElementExt as _, ScrollBounce};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarAxis};
use gpui_kit::{
    App, Div, Element, ElementId, InteractiveElement, IntoElement, IsZero as _, Overflow,
    ParentElement, RenderOnce, ScrollEvent, ScrollHandle, Stateful, StatefulInteractiveElement as _,
    StyleRefinement, Styled, Window, div, point, prelude::FluentBuilder as _, px,
};

#[derive(Default)]
struct SmoothScrollState {
    handle: ScrollHandle,
    target_y: f32,
    current_y: f32,
    animating: bool,
    last_tick: Option<Instant>,
}

/// Extension trait adding smooth eased mouse-wheel scrolling with an overlaid scrollbar.
pub trait SmoothScrollElement: InteractiveElement + Styled + ParentElement + Element + Sized {
    #[track_caller]
    fn smooth_y_scrollbar(self) -> SmoothScroll<Self> {
        SmoothScroll {
            id: ElementId::CodeLocation(*Location::caller()),
            element: self,
        }
    }
}

impl SmoothScrollElement for Div {}
impl<E> SmoothScrollElement for Stateful<E>
where
    E: ParentElement + Styled + Element,
    Self: InteractiveElement,
{
}

#[derive(IntoElement)]
pub struct SmoothScroll<E: InteractiveElement + Styled + ParentElement + Element> {
    id: ElementId,
    element: E,
}

impl<E: InteractiveElement + Styled + ParentElement + Element> Styled for SmoothScroll<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.element.style()
    }
}

impl<E: InteractiveElement + Styled + ParentElement + Element> ParentElement for SmoothScroll<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui_kit::AnyElement>) {
        self.element.extend(elements)
    }
}

impl<E: InteractiveElement + Styled + ParentElement + Element> InteractiveElement for SmoothScroll<E> {
    fn interactivity(&mut self) -> &mut gpui_kit::Interactivity {
        self.element.interactivity()
    }

    fn track_focus(mut self, focus: &gpui_kit::FocusHandle) -> Self {
        self.element = self.element.track_focus(focus);
        self
    }
}

impl<E: InteractiveElement + Styled + ParentElement + Element + 'static> RenderOnce
    for SmoothScroll<E>
{
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state_entity = window.use_keyed_state(self.id.clone(), cx, |_, _| SmoothScrollState::default());

        let (handle, is_inspector_picking) = state_entity.update(cx, |st, cx| {
            let now = Instant::now();
            let max_y = (st.handle.max_offset().y / px(1.0)).max(0.0);

            if st.animating {
                let dt: f32 = st
                    .last_tick
                    .replace(now)
                    .map_or(1.0 / 60.0, |prev| now.duration_since(prev).as_secs_f32())
                    .clamp(0.001, 0.05);
                let (next_y, still_animating) = advance_scroll(st.current_y, st.target_y, max_y, dt);
                st.current_y = next_y;
                st.target_y = st.target_y.clamp(-max_y, 0.0);
                st.animating = still_animating;
                if still_animating {
                    window.request_animation_frame();
                } else {
                    st.last_tick = None;
                }
                let x = st.handle.offset().x;
                st.handle.set_offset(point(x, px(st.current_y)));
            } else {
                let cur = (st.handle.offset().y / px(1.0)).clamp(-max_y, 0.0);
                st.current_y = cur;
                st.target_y = cur;
                st.last_tick = None;
            }
            (st.handle.clone(), window.is_inspector_picking(cx))
        });

        let outer_style = take_outer_layout_style(&mut self.element);
        let root_id = self.id.clone();
        let area_id = (self.id.clone(), "smooth-area");
        let content_id = (self.id.clone(), "smooth-content");
        let scrollbar_id = (self.id.clone(), "smooth-bar");

        let state_for_wheel = state_entity.clone();
        let mut content = self
            .element
            .id(content_id)
            .flex_none()
            .w_full()
            .min_w_0()
            .h_auto()
            .min_h_full()
            .on_scroll(move |ev: &ScrollEvent, _window, cx| {
                // Convert discrete lines (~46px impulse) and smoothly ease offset across frames.
                let delta_px = ev.delta.pixel_delta(px(46.0));
                if delta_px.y.is_zero() {
                    return;
                }
                cx.stop_propagation();
                state_for_wheel.update(cx, |st, cx| {
                    let max_y = (st.handle.max_offset().y / px(1.0)).max(0.0);
                    if !st.animating {
                        st.current_y = st.handle.offset().y / px(1.0);
                        st.target_y = st.current_y;
                    }
                    st.target_y = (st.target_y + (delta_px.y / px(1.0))).clamp(-max_y, 0.0);
                    st.animating = true;
                    st.last_tick.get_or_insert_with(Instant::now);
                    cx.notify(); // triggers re-render; render path calls request_animation_frame
                });
            });
        content.style().max_size.height = None;

        let scroll_area = div()
            .id(area_id)
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .track_scroll(&handle)
            .overflow_y_scroll()
            .lock_scroll_axis()
            .child(content);

        let mut wrapper = div();
        *wrapper.style() = outer_style;

        wrapper
            .id(root_id)
            .size_full()
            .min_w_0()
            .min_h_0()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(ScrollBounce::new((self.id.clone(), "bounce"), &handle, scroll_area))
            .when(!is_inspector_picking, |this| {
                this.child(
                    div().absolute().inset_0().child(
                        Scrollbar::new(&handle)
                            .id(scrollbar_id)
                            .axis(ScrollbarAxis::Vertical)
                            .viewport_from_layout(),
                    ),
                )
            })
    }
}

fn take_outer_layout_style<E: Styled>(element: &mut E) -> StyleRefinement {
    let style = element.style();
    let extracted = StyleRefinement {
        size: style.size.clone(),
        min_size: style.min_size.clone(),
        max_size: style.max_size.clone(),
        flex_grow: style.flex_grow,
        flex_shrink: style.flex_shrink,
        flex_basis: style.flex_basis,
        align_self: style.align_self,
        ..Default::default()
    };
    let mut out = extracted;
    out.overflow.y = Some(Overflow::Hidden);
    out
}

fn advance_scroll(current_y: f32, target_y: f32, max_y: f32, dt: f32) -> (f32, bool) {
    let clamped_target = target_y.clamp(-max_y, 0.0);
    let alpha: f32 = 1.0 - (-16.0_f32 * dt).exp();
    let next = current_y + (clamped_target - current_y) * alpha;
    if (clamped_target - next).abs() < 0.45 {
        (clamped_target, false)
    } else {
        (next, true)
    }
}

#[cfg(test)]
mod tests {
    use super::advance_scroll;

    #[test]
    fn advance_scroll_clamps_and_converges() {
        let (mid, running) = advance_scroll(0.0, -500.0, 200.0, 1.0 / 60.0);
        assert!(running);
        assert!(mid < 0.0 && mid > -200.0);

        let (snapped, done) = advance_scroll(-199.7, -500.0, 200.0, 1.0 / 60.0);
        assert!(!done);
        assert_eq!(snapped, -200.0);
    }
}

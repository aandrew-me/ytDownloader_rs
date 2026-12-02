//! Frame-rate-independent smooth vertical scrolling wrapper for GPUI scroll containers.

use std::panic::Location;
use std::time::Instant;

use gpui_kit::base::{InteractiveElementExt as _, ScrollbarHandle};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarAxis};
use gpui_kit::{
    App, Div, Element, ElementId, InteractiveElement, IntoElement, OngoingScroll, ParentElement,
    RenderOnce, ScrollEvent, ScrollHandle, Stateful, StatefulInteractiveElement as _,
    StyleRefinement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

#[derive(Default)]
struct SmoothScrollState {
    target_y: f32,
    current_y: f32,
    animating: bool,
    last_tick: Option<Instant>,
    gesture: OngoingScroll,
}

pub fn smooth_scroll_listener<H: ScrollbarHandle + Clone>(
    id: ElementId,
    handle: &H,
    window: &mut Window,
    cx: &mut App,
) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + use<H> {
    let handle = handle.clone();
    let max_y = |handle: &H| {
        (handle.content_size().height - handle.viewport_bounds().size.height)
            .as_f32()
            .max(0.0)
    };
    let state = window.use_keyed_state(id, cx, |_, _| SmoothScrollState::default());
    state.update(cx, |st, cx| {
        let mut offset = handle.offset();
        let current_y = offset.y.as_f32();
        let max_y = max_y(&handle);
        if st.animating && (current_y - st.current_y).abs() < 0.01 && !cx.reduce_motion() {
            let now = cx.background_executor().now();
            let dt = st
                .last_tick
                .replace(now)
                .map_or(1.0 / 60.0, |prev| now.duration_since(prev).as_secs_f32());
            st.target_y = st.target_y.clamp(-max_y, 0.0);
            (st.current_y, st.animating) = advance_scroll(current_y, st.target_y, max_y, dt);
            offset.y = px(st.current_y);
            handle.set_offset(offset);
            if st.animating {
                window.request_animation_frame();
            }
        } else {
            st.animating = false;
        }
        if !st.animating {
            st.last_tick = None;
        }
    });

    move |event, _, cx| {
        let precise = event.delta.precise();
        let mut delta = event.delta.pixel_delta(px(46.0));
        let reduce_motion = cx.reduce_motion();
        state.update(cx, |st, cx| {
            if precise {
                st.gesture.filter(&mut delta, event.touch_phase);
            }
            let max_y = max_y(&handle);
            if delta.y == px(0.) || max_y <= 0.0 {
                return;
            }
            cx.stop_propagation();
            let mut offset = handle.offset();
            let current_y = offset.y.as_f32();
            if precise || reduce_motion {
                st.animating = false;
                st.last_tick = None;
                offset.y = px((current_y + delta.y.as_f32()).clamp(-max_y, 0.0));
                handle.set_offset(offset);
            } else {
                if !st.animating || (current_y - st.current_y).abs() >= 0.01 {
                    st.current_y = current_y;
                    st.target_y = current_y;
                    st.last_tick = None;
                }
                st.target_y = (st.target_y + delta.y.as_f32()).clamp(-max_y, 0.0);
                st.animating = st.target_y != current_y;
            }
            cx.notify();
        });
    }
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
        let handle = window
            .use_keyed_state((self.id.clone(), "handle"), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let on_scroll = smooth_scroll_listener(self.id.clone(), &handle, window, cx);
        let is_inspector_picking = window.is_inspector_picking(cx);

        let outer_style = take_outer_layout_style(&mut self.element);
        let root_id = self.id.clone();
        let area_id = (self.id.clone(), "smooth-area");
        let content_id = (self.id.clone(), "smooth-content");
        let scrollbar_id = (self.id.clone(), "smooth-bar");

        let mut content = self
            .element
            .id(content_id)
            .flex_none()
            .w_full()
            .min_w_0()
            .h_auto()
            .min_h_full()
            .on_scroll(on_scroll);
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
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(scroll_area)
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
    StyleRefinement {
        size: style.size.clone(),
        min_size: style.min_size.clone(),
        max_size: style.max_size.clone(),
        flex_grow: style.flex_grow,
        flex_shrink: style.flex_shrink,
        flex_basis: style.flex_basis,
        align_self: style.align_self,
        ..Default::default()
    }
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

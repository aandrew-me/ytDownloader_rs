//! Frame-rate-independent smooth vertical scrolling wrapper for GPUI scroll containers.

use std::cell::Cell;
use std::panic::Location;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::base::{InteractiveElementExt as _, ScrollbarHandle};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarAxis};
use gpui_kit::{
    App, Bounds, Div, Element, ElementId, InteractiveElement, IntoElement, OngoingScroll,
    ParentElement, Pixels, RenderOnce, ScrollEvent, ScrollHandle, Stateful,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};

const DEFAULT_WHEEL_LINE_HEIGHT: Pixels = px(46.);

#[derive(Default)]
struct SmoothScrollState {
    target_y: f32,
    current_y: f32,
    animating: bool,
    automatic: bool,
    last_tick: Option<Instant>,
    gesture: OngoingScroll,
}

#[derive(Clone, Default)]
pub struct AutoScroll {
    handle: ScrollHandle,
    reveal: Rc<Cell<Option<Reveal>>>,
}

#[derive(Clone, Copy)]
struct Reveal {
    from: Pixels,
    target: Pixels,
}

impl AutoScroll {
    pub fn handle(&self) -> &ScrollHandle {
        &self.handle
    }

    pub fn reveal(&self, viewport: Bounds<Pixels>, row: Bounds<Pixels>, window: &Window) {
        let from = self.handle.offset().y;
        self.reveal.set(Some(Reveal {
            from,
            target: from + reveal_delta(viewport, row),
        }));
        window.request_animation_frame();
    }

    pub fn on_scroll(
        &self,
        id: ElementId,
        enabled: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + use<> {
        scroll_listener(
            id,
            &self.handle,
            self.pending_reveal(enabled),
            DEFAULT_WHEEL_LINE_HEIGHT,
            window,
            cx,
        )
    }

    fn pending_reveal(&self, enabled: bool) -> Option<&Rc<Cell<Option<Reveal>>>> {
        if !enabled {
            self.reveal.set(None);
        }
        enabled.then_some(&self.reveal)
    }
}

pub fn smooth_scroll_listener<H: ScrollbarHandle + Clone>(
    id: ElementId,
    handle: &H,
    window: &mut Window,
    cx: &mut App,
) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + use<H> {
    scroll_listener(id, handle, None, DEFAULT_WHEEL_LINE_HEIGHT, window, cx)
}

fn scroll_listener<H: ScrollbarHandle + Clone>(
    id: ElementId,
    handle: &H,
    reveal: Option<&Rc<Cell<Option<Reveal>>>>,
    wheel_line_height: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + use<H> {
    let handle = handle.clone();
    let reveal = reveal.cloned();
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
        let reduce_motion = cx.reduce_motion();
        if let Some(request) = reveal.as_ref().and_then(|pending| pending.take())
            && request.from == offset.y
        {
            st.current_y = current_y;
            st.target_y = request.target.as_f32().clamp(-max_y, 0.0);
            st.automatic = true;
            st.animating = st.target_y != current_y;
            st.last_tick = None;
        }
        if st.animating
            && (current_y - st.current_y).abs() < 0.01
            && (!st.automatic || reveal.is_some())
            && (!reduce_motion || st.automatic)
        {
            let now = cx.background_executor().now();
            let dt = st
                .last_tick
                .replace(now)
                .map_or(1.0 / 60.0, |prev| now.duration_since(prev).as_secs_f32());
            st.target_y = st.target_y.clamp(-max_y, 0.0);
            (st.current_y, st.animating) = if reduce_motion {
                (st.target_y, false)
            } else {
                advance_scroll(current_y, st.target_y, max_y, dt)
            };
            offset.y = px(st.current_y);
            handle.set_offset(offset);
            if st.animating {
                window.request_animation_frame();
            }
        } else {
            st.animating = false;
        }
        if !st.animating {
            st.automatic = false;
            st.last_tick = None;
        }
    });

    move |event, _, cx| {
        let precise = event.delta.precise();
        let mut delta = event.delta.pixel_delta(wheel_line_height);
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
            if let Some(reveal) = &reveal {
                reveal.set(None);
            }
            if st.automatic {
                st.animating = false;
                st.automatic = false;
            }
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
pub trait SmoothScrollElement:
    InteractiveElement + Styled + ParentElement + Element + Sized
{
    #[track_caller]
    fn smooth_y_scrollbar(self) -> SmoothScroll<Self> {
        SmoothScroll {
            id: ElementId::CodeLocation(*Location::caller()),
            element: self,
            auto_scroll: None,
            wheel_line_height: DEFAULT_WHEEL_LINE_HEIGHT,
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
    auto_scroll: Option<(AutoScroll, bool)>,
    wheel_line_height: Pixels,
}

impl<E: InteractiveElement + Styled + ParentElement + Element> SmoothScroll<E> {
    pub fn with_auto_scroll(mut self, scroll: &AutoScroll, enabled: bool) -> Self {
        self.auto_scroll = Some((scroll.clone(), enabled));
        self
    }

    pub fn wheel_line_height(mut self, height: Pixels) -> Self {
        self.wheel_line_height = height;
        self
    }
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

impl<E: InteractiveElement + Styled + ParentElement + Element> InteractiveElement
    for SmoothScroll<E>
{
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
        let handle = self
            .auto_scroll
            .as_ref()
            .map(|(scroll, _)| scroll.handle().clone())
            .unwrap_or_else(|| {
                window
                    .use_keyed_state((self.id.clone(), "handle"), cx, |_, _| ScrollHandle::new())
                    .read(cx)
                    .clone()
            });
        let enabled_reveal = self
            .auto_scroll
            .as_ref()
            .and_then(|(scroll, enabled)| scroll.pending_reveal(*enabled));
        let on_scroll = scroll_listener(
            self.id.clone(),
            &handle,
            enabled_reveal,
            self.wheel_line_height,
            window,
            cx,
        );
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


/// Windows rows inside an existing page scrollbar. The spacers keep a single
/// scroll surface for the controls, queue and footer, even on very large queues.
#[derive(Clone, Default)]
pub(crate) struct PageRows {
    content_top: Rc<Cell<Option<Pixels>>>,
}

pub(crate) const PAGE_ROWS_THRESHOLD: usize = 24;

pub(crate) struct PageRowWindow {
    offsets: Vec<Pixels>,
    pub(crate) range: std::ops::Range<usize>,
}

impl PageRowWindow {
    pub(crate) fn before(&self) -> Pixels {
        self.offsets[self.range.start]
    }

    pub(crate) fn after(&self) -> Pixels {
        self.offsets[self.offsets.len() - 1] - self.offsets[self.range.end]
    }
}

impl PageRows {
    pub(crate) fn visible(
        &self,
        scroll: &AutoScroll,
        heights: impl Iterator<Item = Pixels>,
    ) -> PageRowWindow {
        let handle = scroll.handle();
        let top = -handle.offset().y - self.content_top.get().unwrap_or(px(0.));
        let height = handle.bounds().size.height;
        // Overscan one screen on either side to cover smooth scrolling,
        // frame-to-frame layout changes and initial layout before measurement.
        let overscan = height.max(px(520.));
        page_row_window(heights, top - overscan, top + height + overscan)
    }

    pub(crate) fn prepaint(
        &self,
        scroll: &AutoScroll,
        rows: PageRowWindow,
        reveal: Option<usize>,
    ) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + use<> {
        let scroll = scroll.clone();
        let state = self.clone();
        let old_scroll = scroll.handle().offset().y;
        let old_height = scroll.handle().bounds().size.height;
        move |children, window, _| {
            let Some(spacer) = children.first() else { return };
            let handle = scroll.handle();
            let viewport = handle.bounds();
            let content_top = spacer.top() - viewport.top() - handle.offset().y;
            let previous = state.content_top.replace(Some(content_top));
            if previous.is_none_or(|old| (old - content_top).as_f32().abs() > 0.5)
                || old_scroll != handle.offset().y || old_height != viewport.size.height
            {
                window.request_animation_frame();
            }
            if let Some(index) = reveal {
                let row = if rows.range.contains(&index) {
                    children.get(index - rows.range.start + 1).copied()
                } else {
                    rows.offsets.get(index).zip(rows.offsets.get(index + 1))
                        .map(|(top, bottom)| Bounds::new(
                            gpui_kit::point(spacer.left(), spacer.top() + *top),
                            gpui_kit::size(spacer.size.width, *bottom - *top),
                        ))
                };
                if let Some(row) = row {
                    scroll.reveal(viewport, row, window);
                }
            }
        }
    }
}

fn page_row_window(
    heights: impl Iterator<Item = Pixels>,
    min: Pixels,
    max: Pixels,
) -> PageRowWindow {
    let offsets = std::iter::once(px(0.))
        .chain(heights.scan(px(0.), |offset, height| {
            *offset += height.max(px(0.));
            Some(*offset)
        }))
        .collect::<Vec<_>>();
    let count = offsets.len() - 1;
    let start = offsets[1..].partition_point(|bottom| *bottom < min);
    let end = offsets[..count].partition_point(|top| *top <= max).max(start);
    PageRowWindow { offsets, range: start..end }
}

/// Reveal a nested row once its bounds include the scroll offset for this frame.
pub fn reveal_child(
    scroll: &AutoScroll,
    index: usize,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + use<> {
    let scroll = scroll.clone();
    move |children, window, _| {
        if let Some(row) = children.get(index) {
            scroll.reveal(scroll.handle().bounds(), *row, window);
        }
    }
}

fn reveal_delta(viewport: Bounds<Pixels>, row: Bounds<Pixels>) -> Pixels {
    if row.top() < viewport.top() || row.size.height > viewport.size.height {
        viewport.top() - row.top()
    } else {
        (viewport.bottom() - row.bottom()).min(px(0.))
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
    use std::time::Duration;

    use super::{AutoScroll, SmoothScrollElement as _, advance_scroll, reveal_child, reveal_delta};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Bounds, Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
        Window, div, point, px, size,
    };

    #[gpui_kit::test]
    fn animates_a_nested_row_once_and_respects_reduced_motion(cx: &mut TestAppContext) {
        struct ScrollView {
            scroll: AutoScroll,
            reveal: bool,
        }

        impl Render for ScrollView {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let mut rows = div().flex().flex_col();
                if std::mem::take(&mut self.reveal) {
                    rows = rows.on_children_prepainted(reveal_child(&self.scroll, 1));
                }
                div()
                    .w(px(200.))
                    .h(px(200.))
                    .smooth_y_scrollbar()
                    .with_auto_scroll(&self.scroll, true)
                    .child(
                        rows.child(div().h(px(400.)).flex_shrink_0())
                            .child(div().h(px(60.)).flex_shrink_0()),
                    )
            }
        }

        cx.update(gpui_kit::init);
        let executor = cx.executor();
        let scroll = AutoScroll::default();
        let handle = scroll.handle().clone();
        let (view, cx) = cx.add_window_view(|_, _| ScrollView {
            scroll,
            reveal: false,
        });
        handle.set_offset(point(px(0.), px(-50.)));
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.reveal = true;
                cx.notify();
            });
            window.render_frame(cx);
            window.simulate_next_frame(cx);
            window.render_frame(cx);
            assert!((px(-260.)..px(-50.)).contains(&handle.offset().y));
        });
        for _ in 0..15 {
            executor.advance_clock(Duration::from_millis(32));
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.render_frame(cx);
            });
        }
        cx.update(|window, cx| {
            assert_eq!(handle.offset().y, px(-260.));

            handle.set_offset(point(px(0.), px(-100.)));
            window.refresh();
            window.render_frame(cx);
            window.simulate_next_frame(cx);
            assert_eq!(handle.offset().y, px(-100.));

            view.update(cx, |view, cx| {
                view.reveal = true;
                cx.notify();
            });
            window.render_frame(cx);
            window.simulate_next_frame(cx);
            window.render_frame(cx);
            assert!((px(-260.)..px(-100.)).contains(&handle.offset().y));

            handle.set_offset(point(px(0.), px(-70.)));
            window.simulate_next_frame(cx);
            window.render_frame(cx);
            assert_eq!(handle.offset().y, px(-70.));

            cx.set_reduce_motion(true);
            view.update(cx, |view, cx| {
                view.reveal = true;
                cx.notify();
            });
            window.render_frame(cx);
            window.simulate_next_frame(cx);
            window.render_frame(cx);
            assert_eq!(handle.offset().y, px(-260.));
        });
    }

    #[test]
    fn reveal_moves_only_as_far_as_needed() {
        let bounds = |top, height| Bounds::new(point(px(0.), px(top)), size(px(100.), px(height)));
        let viewport = bounds(100., 200.);
        assert_eq!(reveal_delta(viewport, bounds(130., 100.)), px(0.));
        assert_eq!(reveal_delta(viewport, bounds(60., 100.)), px(40.));
        assert_eq!(reveal_delta(viewport, bounds(250., 100.)), px(-50.));
        assert_eq!(reveal_delta(viewport, bounds(130., 250.)), px(-30.));
    }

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

#[cfg(test)]
mod page_row_tests {
    use super::*;

    #[test]
    fn keeps_spacers_correct_with_variable_height_and_large_queues() {
        let rows = page_row_window((0..1_000).map(|row| px(if row % 2 == 0 { 96. } else { 124. })),
            px(50_000.), px(51_000.));
        assert!(rows.range.start > 400);
        assert!(rows.range.len() <= 11);
        assert_eq!(rows.before() + rows.after()
            + rows.offsets[rows.range.end] - rows.offsets[rows.range.start], px(110_000.));
        let after = page_row_window([px(80.), px(64.)].into_iter(), px(300.), px(500.));
        assert!(after.range.is_empty());
        assert_eq!(after.before(), px(144.));
        assert_eq!(after.after(), px(0.));
    }
}

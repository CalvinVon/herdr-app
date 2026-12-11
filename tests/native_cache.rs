use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Render, StyleRefinement, Styled as _, TestAppContext, VisualTestContext, Window,
    canvas, div, fill, px, rgb,
};
use std::{cell::Cell, ops::Deref, rc::Rc};

struct Leaf {
    renders: Rc<Cell<usize>>,
    painted_width: Rc<Cell<Pixels>>,
    selector: &'static str,
}

impl Render for Leaf {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        let painted_width = self.painted_width.clone();
        let selector = self.selector;
        div().size_full().debug_selector(move || selector.to_owned()).child(
            canvas(|_, _, _| {}, move |bounds, _, window, _| {
                painted_width.set(bounds.size.width);
                window.paint_quad(fill(bounds, rgb(0x123456)));
            }).size_full(),
        ).child(div().absolute().top(px(0.)).child("retained cached text"))
    }
}

struct Parent {
    animated: Entity<Leaf>,
    steady: Entity<Leaf>,
    steady_width: Pixels,
    show_steady: bool,
}

impl Render for Parent {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut content = div().flex().child(self.animated.clone()
            .cached(StyleRefinement::default().size(px(20.))));
        if self.show_steady {
            content = content.child(self.steady.clone()
                .cached(StyleRefinement::default().w(self.steady_width).h(px(20.))));
        }
        content
    }
}

struct Root(Entity<Parent>, usize);

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.1 += 1;
        // Shift text, hitbox and paint offsets before the cached parent every frame.
        div().relative().size_full()
            .children((0..self.1 % 3).map(|_| div().absolute().left(px(200.)).top(px(200.))
                .w(px(50.)).h(px(20.)).bg(rgb(0xabcdef))
                .on_mouse_move(|_, _, _| {}).child("prefix layout")))
            .child(self.0.clone().cached(StyleRefinement::default().size_full()))
    }
}

#[gpui::test]
fn cached_sibling_survives_descendant_repaints_and_parent_changes(cx: &mut TestAppContext) {
    let animated_renders = Rc::new(Cell::new(0));
    let steady_renders = Rc::new(Cell::new(0));
    let steady_width = Rc::new(Cell::new(px(0.)));
    let window = cx.add_window(|_, cx| Root(cx.new(|cx| Parent {
        animated: cx.new(|_| Leaf {
            renders: animated_renders.clone(),
            painted_width: Rc::new(Cell::new(px(0.))),
            selector: "animated-cache-leaf",
        }),
        steady: cx.new(|_| Leaf {
            renders: steady_renders.clone(),
            painted_width: steady_width.clone(),
            selector: "steady-cache-leaf",
        }),
        steady_width: px(80.),
        show_steady: true,
    }), 0));
    let parent = window.root(cx).unwrap().read_with(cx, |root, _| root.0.clone());
    let animated = parent.read_with(cx, |parent, _| parent.animated.clone());
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let draw = |context: &mut VisualTestContext| {
        context.update(|window, cx| window.draw(cx).clear(cx));
        assert!(context.debug_bounds("animated-cache-leaf").is_some());
        context.debug_bounds("steady-cache-leaf")
    };
    let notify_animated = |context: &mut VisualTestContext| {
        context.update(|_, cx| animated.update(cx, |_, cx| cx.notify()));
    };
    assert!(draw(&mut context).is_some());
    let initial = (animated_renders.get(), steady_renders.get());
    for step in 1..=3 {
        notify_animated(&mut context);
        assert!(draw(&mut context).is_some(), "cached paint must still appear in the frame");
        assert_eq!(animated_renders.get(), initial.0 + step);
        assert_eq!(steady_renders.get(), initial.1, "clean sibling must not render");
    }

    // Whole-parent replay must rebase nested text, hitbox and scene ranges.
    assert!(draw(&mut context).is_some());
    notify_animated(&mut context);
    assert!(draw(&mut context).is_some());
    assert_eq!(steady_renders.get(), initial.1);
    notify_animated(&mut context);
    assert!(draw(&mut context).is_some());
    assert_eq!(steady_renders.get(), initial.1);

    context.update(|_, cx| parent.update(cx, |parent, cx| {
        parent.steady_width = px(120.);
        cx.notify();
    }));
    assert_eq!(draw(&mut context).unwrap().size.width, px(120.));
    assert_eq!(steady_width.get(), px(120.), "parent layout changes must reach cached children");
    assert_eq!(steady_renders.get(), initial.1 + 1);

    context.update(|_, cx| parent.update(cx, |_, cx| cx.notify()));
    assert!(draw(&mut context).is_some());
    assert_eq!(steady_renders.get(), initial.1 + 2,
        "direct parent notify invalidates unchanged child bounds too");

    context.update(|window, _| window.refresh());
    assert!(draw(&mut context).is_some());
    assert_eq!(steady_renders.get(), initial.1 + 3);

    context.update(|_, cx| parent.update(cx, |parent, cx| {
        parent.show_steady = false;
        cx.notify();
    }));
    assert!(draw(&mut context).is_none(), "unmounted cached paint must disappear");
    notify_animated(&mut context);
    assert!(draw(&mut context).is_none());
    assert_eq!(steady_renders.get(), initial.1 + 3);
}

#[gpui::test]
fn cached_script_children_reuse_native_siblings(cx: &mut TestAppContext) {
    herdr_shell::cache_test_support::cached_script_children_reuse_native_siblings(cx);
}

#[gpui::test]
fn cached_script_children_require_explicit_dimensions(cx: &mut TestAppContext) {
    herdr_shell::cache_test_support::cached_script_children_require_explicit_dimensions(cx);
}

#[gpui::test]
fn uncached_intermediary_opacity_invalidates_cached_descendants(cx: &mut TestAppContext) {
    struct Intermediary {
        child: Entity<Leaf>,
        opacity: f32,
    }
    impl Render for Intermediary {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().opacity(self.opacity).child(
                self.child.clone().cached(StyleRefinement::default().size(px(20.))),
            )
        }
    }
    struct CachedAncestor(Entity<Intermediary>);
    impl Render for CachedAncestor {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0.clone()
        }
    }
    struct TestRoot(Entity<CachedAncestor>);
    impl Render for TestRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0.clone().cached(StyleRefinement::default().size_full())
        }
    }
    let renders = Rc::new(Cell::new(0));
    let window = cx.add_window(|_, cx| TestRoot(cx.new(|cx| CachedAncestor(
        cx.new(|cx| Intermediary {
            child: cx.new(|_| Leaf {
                renders: renders.clone(),
                painted_width: Rc::new(Cell::new(px(0.))),
                selector: "opacity-cache-leaf",
            }),
            opacity: 1.,
        }),
    ))));
    let ancestor = window.root(cx).unwrap().read_with(cx, |root, _| root.0.clone());
    let intermediary = ancestor.read_with(cx, |ancestor, _| ancestor.0.clone());
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let draw = |context: &mut VisualTestContext| {
        context.update(|window, cx| {
            window.draw(cx).clear(cx);
            let quads = window.painted_quads();
            assert_eq!(quads.len(), 1);
            quads[0].background.as_solid().unwrap().a
        })
    };
    assert_eq!(draw(&mut context), 1.);
    let initial_renders = renders.get();
    for (step, opacity) in [0.5, 0.25, 0.75].into_iter().enumerate() {
        context.update(|_, cx| intermediary.update(cx, |view, cx| {
            view.opacity = opacity;
            cx.notify();
        }));
        assert_eq!(draw(&mut context), opacity, "cached paint must inherit the changed wrapper opacity");
        assert_eq!(renders.get(), initial_renders + step + 1);
    }
}

#[gpui::test]
fn retained_sweep_preserves_transition_and_mount_handshake(cx: &mut TestAppContext) {
    herdr_shell::cache_test_support::retained_sweep_preserves_transition_and_mount_handshake(cx);
}

#[gpui::test]
fn native_search_script_markdown_reports_async_matches_and_scrolls(cx: &mut TestAppContext) {
    herdr_shell::cache_test_support::native_search_script_markdown_reports_async_matches_and_scrolls(cx);
}

#[gpui::test]
fn native_search_script_editor_reveals_unicode_and_preserves_selection(cx: &mut TestAppContext) {
    herdr_shell::cache_test_support::native_search_script_editor_reveals_unicode_and_preserves_selection(cx);
}

#[gpui::test]
fn native_source_line_reveal_positions_and_refreshed_flash(cx: &mut TestAppContext) {
    herdr_shell::cache_test_support::native_source_line_reveal_positions_and_refreshed_flash(cx);
}

#[gpui::test]
fn retained_markdown_raw_html_reparses_and_preserves_literal_content(cx: &mut TestAppContext) {
    herdr_shell::cache_test_support::retained_markdown_raw_html_reparses_and_preserves_literal_content(cx);
}

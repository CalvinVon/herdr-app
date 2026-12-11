//! Native cache regression entry points for embedding hosts' test targets.

use crate::{ScriptView, ShellRuntime};
use gpui::{Modifiers, ParentElement as _, TestAppContext, VisualTestContext, point, px};
use std::ops::Deref;

struct Empty;

impl gpui::Render for Empty {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        gpui::div()
    }
}

fn draw(context: &mut VisualTestContext, view: &gpui::Entity<ScriptView>) {
    let view = view.clone();
    context.draw(
        gpui::Point::default(),
        gpui::size(gpui::px(400.), gpui::px(300.)),
        move |_, _| gpui::IntoElement::into_any_element(view),
    );
}

/// Assert JS cached mounts reuse native siblings during child repaint.
pub fn cached_script_children_reuse_native_siblings(cx: &mut TestAppContext) {
    use gpui::Styled as _;

    struct CachedRoot(gpui::Entity<ScriptView>);
    impl gpui::Render for CachedRoot {
        fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
            self.0.clone().cached(gpui::StyleRefinement::default().size_full())
        }
    }

    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let view_type = runtime.load_source("cached-children.js", r#"
import { div, View } from "gpui-kit";
class Child extends View {
  init(props) { this.label = props.label; }
  render() { return div().size_full().child(this.label); }
}
export default class Parent extends View {
  init(_props, cx) {
    this.animated = cx.new(Child, { label: "animated" });
    this.steady = cx.new(Child, { label: "steady" });
  }
  render() {
    return div().size_full()
      .child(this.animated.cached().w(80).h(20))
      .child(this.steady.cached().w(80).h(20));
  }
}
"#).expect("load");
    let runtime_for_view = runtime.clone();
    let window = cx.add_window(move |window, cx| CachedRoot(
        runtime_for_view.instantiate_view_with_policy(
            &view_type, crate::policy::default(), window, cx,
        ).expect("instantiate")
    ));
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let parent = window.root(&mut context).unwrap()
        .read_with(&context, |root, _| root.0.clone());
    let animated = context.update(|_, cx| {
        let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find_map(|node| match node.component() {
                Some(crate::spec::Component::ChildView(child)) => {
                    assert!(child.cached);
                    Some(child.view().clone())
                }
                _ => None,
            }).expect("cached child")
    });
    let initial = runtime.metrics().read();
    assert_eq!(initial.script_renders(), 3);
    for step in 1..=3 {
        // Native loop wakes notify the entity without invalidating its script snapshot.
        context.update(|_, cx| animated.update(cx, |_, cx| cx.notify()));
        context.update(|window, cx| window.draw(cx).clear(cx));
        let metrics = runtime.metrics().read();
        assert_eq!(metrics.script_renders(), initial.script_renders());
        assert_eq!(metrics.materializations(), initial.materializations() + step * 2,
            "only the ancestor and animated child should materialize");
    }
    let before_parent = runtime.metrics().read();
    context.update(|_, cx| parent.update(cx, |view, cx| view.refresh(cx)));
    context.update(|window, cx| window.draw(cx).clear(cx));
    let after_parent = runtime.metrics().read();
    assert_eq!(after_parent.script_renders(), before_parent.script_renders() + 1);
    assert_eq!(after_parent.materializations(), before_parent.materializations() + 3,
        "direct parent refresh must rematerialize cached children");
}

/// Assert cached JS mounts reject absent or automatic dimensions.
pub fn cached_script_children_require_explicit_dimensions(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    for style in ["", ".w(80).h_auto()"] {
        let source = format!(r#"
import {{ div, View }} from "gpui-kit";
class Child extends View {{ render() {{ return div(); }} }}
export default class Parent extends View {{
  init(_props, cx) {{ this.child = cx.new(Child); }}
  render() {{ return this.child.cached(){style}; }}
}}
"#);
        let view_type = runtime.load_source("cached-dimensions.js", &source).expect("load");
        let window = cx.add_window(|_, _| Empty);
        let mut context = VisualTestContext::from_window(*window.deref(), cx);
        let parent = context.update(|window, cx| runtime.instantiate_view_with_policy(
            &view_type, crate::policy::default(), window, cx,
        )).unwrap();
        draw(&mut context, &parent);
        let error = context.update(|window, cx| {
            let snapshot = parent.read(cx).snapshot().expect("parent snapshot").clone();
            match crate::materialize::try_materialize_subtree(
                &runtime, snapshot.arena(), snapshot.root(), window, cx,
            ) {
                Ok(_) => panic!("cached mount without dimensions must be rejected"),
                Err(error) => error.to_string(),
            }
        });
        assert!(error.contains("explicit non-auto width and height"), "{error}");
    }
}

/// Assert deferred size callbacks initialize a sweep before pending phase changes.
pub fn retained_sweep_preserves_transition_and_mount_handshake(cx: &mut TestAppContext) {
    use gpui::Styled as _;
    use std::time::Duration;

    struct CachedRoot(gpui::Entity<ScriptView>);
    impl gpui::Render for CachedRoot {
        fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
            self.0.clone().cached(gpui::StyleRefinement::default().size_full())
        }
    }
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let view_type = runtime.load_source("retained-sweep-handshake.js", r##"
import { div, View } from "gpui-kit";
class Sweep extends View {
  init(props) {
    this.phase = props.phase;
    this.mounted = false;
    this.callbacks = 0;
    globalThis.sweepFixture = this;
  }
  update(props) {
    this.pendingPhase = props.phase;
    if (this.mounted) this.phase = props.phase;
  }
  render() {
    return div().id("sweep-root").size_full().relative()
      .on_size_change((_size, cx) => {
        this.callbacks += 1;
        if (this.mounted) return;
        this.mounted = true;
        if (this.pendingPhase !== undefined && this.phase !== this.pendingPhase) {
          this.phase = this.pendingPhase;
          cx.notify();
        }
      })
      .child(div().id("travel").absolute().top(0).left(this.phase === 1 ? 100 : 0)
        .w(10).h(10).bg("#ff0000")
        .transition("left", { duration: 1600, easing: "linear" }));
  }
}
export default class Parent extends View {
  init(_props, cx) {
    this.sweep = cx.new(Sweep, { phase: 0 });
    this.sweep.set_props({ phase: 1 });
  }
  render() { return this.sweep.cached().w(200).h(20); }
}
"##).expect("load");
    let runtime_for_view = runtime.clone();
    let window = cx.add_window(move |window, cx| CachedRoot(
        runtime_for_view.instantiate_view_with_policy(
            &view_type, crate::policy::default(), window, cx,
        ).expect("instantiate")
    ));
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let parent = window.root(&mut context).unwrap().read_with(&context, |root, _| root.0.clone());
    let draw = |context: &mut VisualTestContext| context.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
        let quads = window.painted_quads();
        assert_eq!(quads.len(), 1);
        quads[0].bounds.origin.x.0 / window.scale_factor()
    });
    assert_eq!(draw(&mut context), 0., "first paint must use the creation phase");
    assert!(runtime.with_js(|ctx| ctx.eval::<bool, _>("sweepFixture.mounted && sweepFixture.callbacks === 1 && sweepFixture.phase === 1")).unwrap(),
        "the deferred native size callback must apply the pending phase after first paint");
    assert_eq!(draw(&mut context), 0., "starting the pending transition must not snap");
    context.executor().advance_clock(Duration::from_millis(400));
    let quarter = draw(&mut context);
    assert!((quarter - 25.).abs() < 1., "expected quarter travel, got {quarter}");
    context.update(|_, cx| parent.update(cx, |view, cx| view.refresh(cx)));
    assert!((draw(&mut context) - quarter).abs() < 1., "parent hover/data refresh must retain the sweep position");
    context.executor().advance_clock(Duration::from_millis(400));
    let middle = draw(&mut context);
    assert!((middle - 50.).abs() < 1., "expected middle travel, got {middle}");
    // A targeted notification changes the target without recreating the entity.
    runtime.with_js(|ctx| ctx.eval::<(), _>("sweepFixture.phase = 2")).unwrap();
    let child = context.update(|_, cx| {
        let snapshot = parent.read(cx).snapshot().unwrap();
        (0..snapshot.len() as u32).filter_map(|id| snapshot.arena().node(id))
            .find_map(|node| match node.component() {
                Some(crate::spec::Component::ChildView(child)) => Some(child.view().clone()),
                _ => None,
            }).unwrap()
    });
    context.update(|_, cx| child.update(cx, |view, cx| view.refresh(cx)));
    assert!((draw(&mut context) - middle).abs() < 1., "reversal must start continuously");
    context.executor().advance_clock(Duration::from_millis(400));
    let returning = draw(&mut context);
    assert!(returning < middle && returning > 0., "sweep must travel back without snapping: {returning}");
    context.executor().advance_clock(Duration::from_millis(400));
    assert!(draw(&mut context).abs() < 1., "reversal must reach its original endpoint");
    assert!(runtime.with_js(|ctx| ctx.eval::<bool, _>("sweepFixture.callbacks === 1")).unwrap(),
        "stable geometry must not duplicate or lose the initial mounted handshake");
}

struct SearchRoot(gpui::Entity<ScriptView>);

impl gpui::Render for SearchRoot {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        gpui::div().child(self.0.clone())
    }
}

fn draw_search(context: &mut VisualTestContext) {
    context.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
}

/// Assert retained Markdown search reports parsing and reveals actual native matches.
pub fn native_search_script_markdown_reports_async_matches_and_scrolls(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "gpui-kit";
import { Button, TextView, TextViewState } from "gpui-base";
export default class Find extends View {
  init() {
    globalThis.nativeSearchFixture = this;
    const text = Array.from({length: 180}, (_, i) => i === 80 || i === 150
      ? "😀 **Écho** [中文](https://example.com/hiddenOnly)"
      : "paragraph " + i + " filler text to require background parsing").join("\n\n");
    this.doc = TextViewState.markdown(text);
    this.ready = 0;
    this.pending = 0;
    this.doc.on("search", (result, cx) => {
      this.result = result;
      if (result.pending) this.pending++; else this.ready++;
      cx.notify();
    });
    this.result = this.doc.search("écho", 0);
  }
  move(delta, cx) { this.result = this.doc.search("écho", this.result.index + delta); cx.notify(); }
  render() {
    return div().flex().flex_col().w(240).h(300)
      .child(Button.new("next").h(20).flex_shrink(0).on_click((_, cx) => this.move(1, cx)).child("next"))
      .child(Button.new("previous").h(20).flex_shrink(0).on_click((_, cx) => this.move(-1, cx)).child("previous"))
      .child(Button.new("replace").h(20).flex_shrink(0).on_click(() => this.doc.set_text("replacement ".repeat(700) + "\n\n**ÉCHO**")).child("replace"))
      .child(Button.new("close").h(20).flex_shrink(0).on_click((_, cx) => { this.result = this.doc.search(""); cx.notify(); }).child("close"))
      .child(div().flex().flex_col().p(12).w(240).h(180).flex_shrink(0)
        .child(TextView.new(this.doc).size_full().scrollable(true).selectable()))
      .child("hits=" + this.result.count + ";index=" + this.result.index + ";pending=" + this.result.pending
        + ";ready=" + this.ready + ";waiting=" + this.pending);
  }
}
"#;
    let view_type = runtime.load_source("native-find-markdown", source).expect("load");
    let runtime_for_view = runtime.clone();
    let window = cx.add_window(move |window, cx| SearchRoot(
        runtime_for_view.instantiate_view_with_policy(
            &view_type, crate::policy::default(), window, cx,
        ).expect("instantiate"),
    ));
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    assert!(runtime.with_js(|ctx| ctx.eval::<bool, _>(
        "nativeSearchFixture.result.count === 0 && nativeSearchFixture.result.index === -1 && nativeSearchFixture.result.pending",
    )).unwrap());
    let state = runtime.entities().first_text_view().expect("retained markdown");
    context.run_until_parked();
    for _ in 0..3 { draw_search(&mut context); }
    assert!(runtime.with_js(|ctx| ctx.eval::<bool, _>(
        "nativeSearchFixture.result.count === 2 && nativeSearchFixture.result.index === 0 && !nativeSearchFixture.result.pending",
    )).unwrap());
    context.update(|_, cx| {
        let top = state.read(cx).list_state().logical_scroll_top();
        assert!((70..=80).contains(&top.item_ix), "initial search before mount did not reveal its first match: {top:?}");
    });
    context.simulate_click(point(px(20.), px(10.)), Modifiers::default());
    assert!(runtime.with_js(|ctx| ctx.eval::<bool, _>("nativeSearchFixture.result.index === 1")).unwrap(),
        "the next button must dispatch before checking native scrolling");
    for _ in 0..3 { draw_search(&mut context); }
    context.update(|_, cx| {
        let top = state.read(cx).list_state().logical_scroll_top();
        assert!((140..=150).contains(&top.item_ix), "native TextView did not reveal the next match: {top:?}");
    });
    context.simulate_click(point(px(20.), px(30.)), Modifiers::default());
    assert!(runtime.with_js(|ctx| ctx.eval::<bool, _>("nativeSearchFixture.result.index === 0")).unwrap(),
        "the previous button must dispatch before checking native scrolling");
    for _ in 0..3 { draw_search(&mut context); }
    context.update(|_, cx| assert!((70..=80).contains(&state.read(cx).list_state().logical_scroll_top().item_ix)));
    context.simulate_click(point(px(10.), px(50.)), Modifiers::default());
    context.run_until_parked();
    for _ in 0..3 { draw_search(&mut context); }
    assert!(runtime.with_js(|ctx| ctx.eval::<bool, _>(
        "nativeSearchFixture.result.count === 1 && nativeSearchFixture.result.index === 0 && !nativeSearchFixture.result.pending && nativeSearchFixture.pending === 2",
    )).unwrap());
    context.simulate_click(point(px(10.), px(70.)), Modifiers::default());
    draw_search(&mut context);
    assert!(runtime.with_js(|ctx| ctx.eval::<bool, _>(
        "nativeSearchFixture.result.count === 0 && nativeSearchFixture.result.index === -1 && !nativeSearchFixture.result.pending",
    )).unwrap());
}

/// Assert search before the first editor layout reveals without replacing selection.
pub fn native_search_script_editor_reveals_unicode_and_preserves_selection(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "gpui-kit";
import { Button, Editor, EditorState } from "gpui-base";
export default class Find extends View {
  init() {
    globalThis.nativeSearchFixture = this;
    this.code = EditorState.new({ readonly: true, value: Array.from({length: 180}, (_, i) =>
      i === 80 || i === 120 || i === 150 ? "😀 Écho 中文" : "line " + i).join("\n") });
    this.result = this.code.search("écho", 2);
    try { this.code.search("écho", 0.5); this.invalid = false; } catch (_) { this.invalid = true; }
  }
  render() {
    return div().flex().flex_col().w(300).h(280)
      .child(Button.new("next").h(20).flex_shrink(0).on_click((_, cx) => { this.result = this.code.search("écho", this.result.index + 1); cx.notify(); }).child("next"))
      .child(Button.new("close").h(20).flex_shrink(0).on_click((_, cx) => { this.result = this.code.search(""); cx.notify(); }).child("close"))
      .child(Editor.new(this.code).h(200).flex_shrink(0))
      .child("hits=" + this.result.count + ";index=" + this.result.index + ";invalid=" + this.invalid);
  }
}
"#;
    let view_type = runtime.load_source("native-find-editor", source).expect("load");
    let runtime_for_view = runtime.clone();
    let window = cx.add_window(move |window, cx| SearchRoot(
        runtime_for_view.instantiate_view_with_policy(
            &view_type, crate::policy::default(), window, cx,
        ).expect("instantiate"),
    ));
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    for _ in 0..4 { draw_search(&mut context); }
    let editor = runtime.entities().first_editor().expect("editor");
    context.update(|_, cx| assert!(editor.read(cx).visible_row_range().unwrap().contains(&150),
        "search before the first editor mount must reveal its requested occurrence"));
    context.update(|_, cx| editor.update(cx, |state, cx| state.set_selected_range(0..4, cx)));
    context.simulate_click(point(px(20.), px(10.)), Modifiers::default());
    assert!(runtime.with_js(|ctx| ctx.eval::<bool, _>("nativeSearchFixture.result.index === 0")).unwrap(),
        "the next button must dispatch before checking native scrolling");
    for _ in 0..4 { draw_search(&mut context); }
    context.update(|_, cx| {
        let state = editor.read(cx);
        assert!(state.visible_row_range().unwrap().contains(&80));
        assert_eq!(state.selected_value().as_ref(), "line");
    });
    assert!(runtime.with_js(|ctx| ctx.eval::<bool, _>(
        "nativeSearchFixture.result.count === 3 && nativeSearchFixture.result.index === 0 && nativeSearchFixture.invalid",
    )).unwrap());
    context.simulate_click(point(px(10.), px(30.)), Modifiers::default());
    for _ in 0..3 { draw_search(&mut context); }
    context.update(|_, cx| {
        let state = editor.read(cx);
        assert!(!state.search_session().is_active());
        assert!(state.search_session().matcher.is_empty());
        assert_eq!(state.selected_value().as_ref(), "line");
    });
}

/// Exercise the real JS bridge, native viewport and painted flash before and after mount.
pub fn native_source_line_reveal_positions_and_refreshed_flash(cx: &mut TestAppContext) {
    use gpui::Focusable as _;
    use gpui_base::input::InputEditorStyle;
    use std::time::Duration;

    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "gpui-kit";
import { Editor, EditorState } from "gpui-base";
export default class Source extends View {
  init() {
    globalThis.sourceLineFixture = this;
    this.text = Array.from({length: 180}, (_, row) => row === 80 ? "" :
      row === 100 || row === 120 ? "same" : row === 150 ? "中😀é".repeat(60) : "line " + row).join("\n") + "\n";
    this.code = EditorState.new({readonly: true, value: this.text});
    this.result = this.code.search("same", 1);
    for (const coordinate of [NaN, Infinity, -Infinity, 0, -1, 0.5, 1.5]) {
      for (const args of [[coordinate, 1], [1, coordinate]]) {
        for (const invoke of [() => this.code.reveal_line(...args),
          () => __editor_reveal_line(this.code.__handle, ...args)]) {
          let rejected = false;
          try { invoke(); } catch (_) { rejected = true; }
          if (!rejected) throw new Error("accepted invalid location: " + coordinate);
        }
      }
    }
    if (this.code.reveal_line(81) !== undefined) throw new Error("reveal_line must return void");
  }
  render() { return div().w(300).h(200).child(Editor.new(this.code).size_full()); }
}
"#;
    let view_type = runtime.load_source("native-source-line-reveal", source).expect("load");
    let runtime_for_view = runtime.clone();
    let window = cx.add_window(move |window, cx| SearchRoot(
        runtime_for_view.instantiate_view_with_policy(
            &view_type, crate::policy::default(), window, cx,
        ).expect("instantiate"),
    ));
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let editor = runtime.entities().first_editor().expect("retained editor");
    let selection: gpui::Hsla = gpui::rgb(0x12c0e7).into();
    let flash_color = selection.opacity(0.45);
    let other_focus = context.update(|window, cx| {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        editor.update(cx, |state, cx| {
            state.set_editor_style(InputEditorStyle { selection, ..Default::default() });
            state.set_selected_range(0..4, cx);
        });
        focus
    });
    let call = |context: &mut VisualTestContext, source: &str| {
        context.update(|window, cx| {
            let (_scope, _) = crate::scope::enter(window, cx, crate::scope::ScopePhase::Event, None);
            runtime.with_js(|ctx| ctx.eval::<(), _>(source)).expect("source location event");
        });
    };
    let flashes = |context: &mut VisualTestContext| context.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
        window.painted_quads().into_iter()
            .filter(|quad| quad.background.as_solid() == Some(flash_color))
            .collect::<Vec<_>>()
    });
    for _ in 0..4 { draw_search(&mut context); }
    context.update(|window, cx| {
        let state = editor.read(cx);
        assert!(state.visible_row_range().unwrap().contains(&80), "pre-mount reveal missed the empty row");
        assert_eq!(state.search_session().query, "same");
        assert_eq!(state.search_session().matcher.current_match_index(), 1);
        assert_eq!(state.selected_range(), 0..4);
        assert!(other_focus.is_focused(window));
        assert!(!state.focus_handle(cx).is_focused(window));
    });
    let painted = flashes(&mut context);
    assert_eq!(painted.len(), 1, "empty row needs a real painted flash");
    assert!(painted[0].bounds.size.width.0 >= 200., "flash must span the row, not a glyph");
    assert!(painted[0].bounds.size.height.0 > 0.);

    for (line, row) in [(101, 100), (121, 120), (151, 150), (99999, 180)] {
        call(&mut context, &format!("sourceLineFixture.code.reveal_line({line}, 1)"));
        for _ in 0..4 { draw_search(&mut context); }
        context.update(|window, cx| {
            let state = editor.read(cx);
            assert!(state.visible_row_range().unwrap().contains(&row), "wrong source row for line {line}");
            assert_eq!(state.selected_range(), 0..4);
            assert_eq!(state.search_session().query, "same");
            assert_eq!(state.search_session().matcher.current_match_index(), 1);
            assert!(other_focus.is_focused(window));
        });
        assert_eq!(flashes(&mut context).len(), 1, "line {line} did not flash");
    }
    call(&mut context, "sourceLineFixture.code.reveal_line(151, 99999)");
    for _ in 0..4 { draw_search(&mut context); }
    context.update(|_, cx| {
        let state = editor.read(cx);
        assert!(state.visible_row_range().unwrap().contains(&150));
        assert!(state.scroll_offset().x < px(-100.), "Unicode end column was not revealed horizontally");
    });
    assert_eq!(flashes(&mut context).len(), 1);
    call(&mut context, "if (sourceLineFixture.code.value() !== sourceLineFixture.text) throw new Error('revealing changed content')");

    call(&mut context, "sourceLineFixture.code.reveal_line(Number.MAX_VALUE, Number.MAX_VALUE)");
    for _ in 0..4 { draw_search(&mut context); }
    context.update(|_, cx| assert!(editor.read(cx).visible_row_range().unwrap().contains(&180)));
    assert_eq!(flashes(&mut context).len(), 1, "final empty row must flash after clamping");

    call(&mut context, "sourceLineFixture.code.set_value(''); sourceLineFixture.code.reveal_line(99, 99)");
    for _ in 0..4 { draw_search(&mut context); }
    context.update(|_, cx| assert!(editor.read(cx).visible_row_range().unwrap().contains(&0)));
    assert_eq!(flashes(&mut context).len(), 1, "empty document must still have a flashable row");
    context.run_until_parked();
    context.executor().advance_clock(Duration::from_millis(800));
    context.run_until_parked();
    call(&mut context, "sourceLineFixture.code.reveal_line(1)");
    context.run_until_parked();
    context.executor().advance_clock(Duration::from_millis(500));
    context.run_until_parked();
    assert_eq!(flashes(&mut context).len(), 1, "old cleanup erased the new request");
    call(&mut context, "sourceLineFixture.code.reveal_line(1)");
    context.run_until_parked();
    context.executor().advance_clock(Duration::from_millis(1199));
    context.run_until_parked();
    assert_eq!(flashes(&mut context).len(), 1, "repeated location did not refresh the flash");
    context.executor().advance_clock(Duration::from_millis(1));
    context.run_until_parked();
    assert!(flashes(&mut context).is_empty(), "flash did not clear after 1200 ms");
}

/// Exercise retained Markdown's raw-HTML builder through synchronous and background parsing.
pub fn retained_markdown_raw_html_reparses_and_preserves_literal_content(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let view_type = runtime.load_source("retained-markdown-raw-html", r#"
import { View } from "gpui-kit";
import { TextView, TextViewState } from "gpui-base";
export default class Document extends View {
  init() {
    globalThis.rawHtmlFixture = this;
    this.markup = "before <b>bold</b> after\n\n<div>\n*literal* &amp;\n</div>";
    this.doc = TextViewState.markdown(this.markup);
    this.raw = false;
    this.result = this.doc.search("<b>");
    this.doc.on("search", (result) => { this.result = result; });
  }
  render() { return TextView.new(this.doc).raw_html(this.raw).scrollable(true).size_full(); }
}
"#).expect("load");
    let runtime_for_view = runtime.clone();
    let window = cx.add_window(move |window, cx| SearchRoot(
        runtime_for_view.instantiate_view_with_policy(
            &view_type, crate::policy::default(), window, cx,
        ).expect("instantiate"),
    ));
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let view = window.root(&mut context).unwrap().read_with(&context, |root, _| root.0.clone());
    let state = runtime.entities().first_text_view().expect("retained Markdown");
    let settle = |context: &mut VisualTestContext| {
        for _ in 0..3 {
            draw_search(context);
            context.run_until_parked();
        }
    };
    let call = |context: &mut VisualTestContext, source: &str| {
        context.update(|window, cx| {
            let (_scope, _) = crate::scope::enter(window, cx, crate::scope::ScopePhase::Event, None);
            runtime.with_js(|ctx| ctx.eval::<(), _>(source)).expect("raw HTML event");
            view.update(cx, |view, cx| view.refresh(cx));
        });
        settle(context);
    };
    let assert_html = |context: &mut VisualTestContext, enabled: bool| {
        context.update(|_, cx| {
            let text = state.read(cx).rendered_text();
            assert_eq!(text.as_str().contains("<b>bold</b>"), !enabled);
            assert_eq!(text.as_str().contains("<div>\n*literal* &amp;\n</div>"), !enabled);
            assert!(text.as_str().contains("bold"));
            state.update(cx, |state, cx| {
                state.select_all(cx);
                assert_eq!(state.selected_text(), text.as_str(), "copy must follow the actual rendered document");
            });
        });
        assert!(runtime.with_js(|ctx| ctx.eval::<bool, _>(format!(
            "rawHtmlFixture.result.count === {} && !rawHtmlFixture.result.pending", usize::from(!enabled),
        ))).unwrap(), "search must be refreshed after raw-HTML configuration changes");
    };

    settle(&mut context);
    assert_html(&mut context, false);
    // Rebuilding the same option must not reparse and clear the user's selection.
    call(&mut context, "rawHtmlFixture.raw = false");
    context.update(|_, cx| assert!(!state.read(cx).selected_text().is_empty()));
    assert_html(&mut context, false);
    call(&mut context, "rawHtmlFixture.raw = true");
    assert_html(&mut context, true);
    call(&mut context, r#"
        rawHtmlFixture.doc.set_text("replacement ".repeat(500) + "\n\n" + rawHtmlFixture.markup);
        if (!rawHtmlFixture.doc.search("<b>").pending) throw new Error("replacement must use background parsing");
        rawHtmlFixture.raw = false;
    "#);
    assert_html(&mut context, false);
    call(&mut context, "rawHtmlFixture.raw = true");
    assert_html(&mut context, true);
}

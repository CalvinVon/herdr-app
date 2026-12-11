#[test]
fn file_links_keep_floating_workspace_width() {
    in_own_process("file_preview_layout");
}

#[gpui::test]
fn file_preview_layout(cx: &mut gpui::TestAppContext) {
    use crate::{links, terminal::TerminalEvent};
    use serde_json::{json, Value};
    if !running_alone("file_preview_layout") { return; }
    let (view, cx) = open_window(cx, "files-markdown", r#"
import { View, div } from "gpui-kit";
export default class extends View { render() { return div().size_full(); } }
"#, json!({"id":"root","type":"row","children":[
        {"id":"workspace","type":"block","content":{"tab":"active"}},
        {"id":"panel","type":"column","hidden":true,"size":{"px":250},"children":[
            {"id":"panel-body","type":"stack","active":"files","children":[
                {"id":"files","type":"block","content":{"mod":"files-markdown"}}
            ]}
        ]}
    ]}));
    cx.simulate_resize(size(px(1000.), px(700.)));
    cx.update(|window, cx| view.update(cx, |this, cx| {
        let startup = this.overlays.iter().map(|o| o.id.clone()).collect::<Vec<_>>();
        for id in startup { this.close_overlay(&id, window, cx); }
        this.model.add_space("s", "", "/tmp", crate::model::Tab::new("tab", "", "p", "t1"));
        this.sync(window, cx);
    }));
    cx.run_until_parked();
    let file = crate::mods::app_dir().join("report.md");
    std::fs::write(&file, "# Report\nsource line\n").unwrap();
    let width = |cx: &mut gpui::VisualTestContext| view.read_with(cx, |this, _| this.bounds.borrow()["workspace"].size.width);
    let full_width = width(cx);
    for mode in [json!("floating"), json!("inline"), Value::Null] {
        for positioned in [false, true] {
            cx.update(|window, cx| view.update(cx, |this, cx| {
                this.run("layout.hide", json!({"id":"panel"}), window, cx);
                crate::mods::set_shared("project-tabs.panel-mode".into(), mode.clone());
                let terminal = this.terms["p"].view.clone();
                let raw = if positioned { format!("{}:2:3", file.display()) } else { file.to_string_lossy().into_owned() };
                let click = links::resolve(&raw, None, false).click(&Default::default()).unwrap();
                terminal.update(cx, |_, cx| cx.emit(TerminalEvent::Link(click)));
            }));
            cx.run_until_parked();
            let hidden = view.read_with(cx, |this, _| this.chrome.walk().iter().find(|n| n.id == "panel").unwrap().hidden);
            assert_eq!(hidden, mode == "floating", "only inline links may reveal the docked panel");
            if mode == "floating" { assert_eq!(width(cx), full_width, "floating file links must not resize the workspace"); }
            else { assert!(width(cx) < full_width, "inline links still reserve panel space"); }
            let expected = if positioned { json!({"path":file,"line":2,"column":3}) } else { json!(file) };
            assert_eq!(crate::mods::shared("files-markdown.open"), Some(expected));
        }
    }
}

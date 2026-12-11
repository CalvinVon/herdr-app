#[test]
fn agent_creation_preserves_caller_target_and_user_focus() {
    in_own_process("agent_creation_focus");
}

#[gpui::test]
fn agent_creation_focus(cx: &mut gpui::TestAppContext) {
    use crate::layout::Axis;
    use crate::model::Tab;
    use serde_json::json;
    if !running_alone("agent_creation_focus") {
        return;
    }
    let (view, cx) = open_window(cx, "unused", r#"
import { View, div } from "gpui-kit";
export default class Probe extends View { render() { return div(); } }
"#, json!({"id":"main", "type":"block", "content":{"tab":"active"}}));
    cx.update(|window, cx| view.update(cx, |this, cx| {
        this.documents.entry(String::new()).or_default().available = true;
        this.model.add_space("s1", "conversation", "/tmp/one", Tab::new("a", "origin", "pa", "t1"));
        this.model.add_tab("s1", Tab::new("b", "other tab", "pb", "t2"));
        this.model.add_space("s2", "user", "/tmp/two", Tab::new("c", "user tab", "pc", "t3"));
        this.live.insert("child".into(), json!({"parent":"middle"}));
        this.live.insert("middle".into(), json!({"parent":"t1"}));
        this.live.insert("cycle".into(), json!({"parent":"cycle"}));
        this.model.tab_mut("a").unwrap().zoomed = Some("pa".into());
        this.sync(window, cx);

        // The person can view another tab in the same space, or another space.
        for user_tab in ["b", "c"] {
            this.model.select_tab(user_tab);
            this.sync(window, cx);
            let result = this.control(json!({"do":"pane.split", "caller":"t1",
                "args":{"direction":"right", "mod":"unused"}}), window, cx);
            let pane = result["pane"].as_str().unwrap();
            assert_eq!(this.model.tab_of(pane).unwrap().id, "a");
            assert_eq!(this.model.active_tab().unwrap().id, user_tab);
            let origin = this.model.tab("a").unwrap();
            assert_eq!(origin.focused.as_deref(), Some("pa"));
            assert_eq!(origin.zoomed.as_deref(), Some("pa"));
            assert!(origin.before.is_empty());
            let user_pane = if user_tab == "b" { "pb" } else { "pc" };
            assert!(this.pane_focus(user_pane, cx).unwrap().is_focused(window));
        }
        let result = this.control(json!({"do":"pane.split:right", "caller":"child",
            "args":{"mod":"unused"}}), window, cx);
        assert_eq!(this.model.tab_of(result["pane"].as_str().unwrap()).unwrap().id, "a");
        assert_eq!(this.model.active_tab().unwrap().id, "c");

        // The nearest placed parent wins over a more distant ancestor.
        this.live.insert("t2".into(), json!({"parent":"t1"}));
        this.live.insert("near-child".into(), json!({"parent":"t2"}));
        let result = this.control(json!({"do":"pane.split", "caller":"near-child",
            "args":{"direction":"down", "mod":"unused"}}), window, cx);
        assert_eq!(this.model.tab_of(result["pane"].as_str().unwrap()).unwrap().id, "b");

        // Explicit pane/space targets win even with a different or invalid caller.
        let result = this.control(json!({"do":"pane.split", "caller":"t1",
            "args":{"direction":"right", "mod":"unused", "pane":"pb", "focus":false}}), window, cx);
        assert_eq!(this.model.tab_of(result["pane"].as_str().unwrap()).unwrap().id, "b");
        let result = this.control(json!({"do":"tab.new", "caller":"child",
            "args":{"mod":"unused"}}), window, cx);
        assert_eq!(this.model.space_of(result["tab"].as_str().unwrap()).unwrap().id, "s1");
        assert_eq!(this.model.space("s1").unwrap().active.as_deref(), Some("b"));
        let result = this.control(json!({"do":"tab.new", "caller":"missing",
            "args":{"space":"s2", "mod":"unused", "focus":false}}), window, cx);
        assert_eq!(this.model.space_of(result["tab"].as_str().unwrap()).unwrap().id, "s2");
        assert_eq!(this.model.active_tab().unwrap().id, "c");
        assert!(this.pane_focus("pc", cx).unwrap().is_focused(window));

        let tabs = this.model.tabs().count();
        let panes = this.model.tabs().map(|t| t.root.panes().len()).sum::<usize>();
        this.live.insert("unplaced".into(), json!({"name":"worker"}));
        for caller in [serde_json::Value::Null, json!("missing"), json!("cycle"), json!(42)] {
            for (command, args) in [
                ("tab.new", json!({"mod":"unused"})),
                ("pane.split", json!({"direction":"right", "mod":"unused"})),
                ("terminal.open", json!({"place":"right"})),
                ("terminal.keep", json!({"terminal":"unplaced", "place":"right"})),
            ] {
                let result = this.control(json!({"do":command, "caller":caller, "args":args}), window, cx);
                assert!(result["error"].as_str().unwrap().contains("caller has no pane"), "{result}");
            }
        }
        for (command, args) in [
            ("pane.split", json!({"pane":"missing", "direction":"right", "mod":"unused"})),
            ("terminal.open", json!({"pane":"missing", "place":"right"})),
            ("terminal.keep", json!({"pane":"missing", "terminal":"unplaced", "place":"right"})),
        ] {
            let result = this.control(json!({"do":command, "caller":"t1", "args":args}), window, cx);
            assert_eq!(result["error"], "no pane \"missing\"", "{result}");
        }
        assert_eq!(this.model.tabs().count(), tabs);
        assert_eq!(this.model.tabs().map(|t| t.root.panes().len()).sum::<usize>(), panes);
        assert!(this.pending_terminals.is_empty());
        assert_eq!(this.model.active_tab().unwrap().id, "c");

        let result = this.control(json!({"do":"terminal.keep", "args":{"terminal":"t1"}}), window, cx);
        assert_eq!(result["pane"], "pa");
        assert_eq!(this.model.active_tab().unwrap().id, "c");
        assert_eq!(this.model.tab("a").unwrap().zoomed.as_deref(), Some("pa"));
        assert!(this.pane_focus("pc", cx).unwrap().is_focused(window));
        let result = this.control(json!({"do":"terminal.keep", "args":{"terminal":"t1", "focus":true}}), window, cx);
        assert_eq!(result["pane"], "pa");
        assert_eq!(this.model.active_tab().unwrap().id, "a");

        // UI defaults still focus new panes and tabs; explicit CLI focus may switch.
        let result = this.run_as("pane.split", json!({"direction":"down", "mod":"unused"}), true, None, window, cx);
        assert_eq!(this.model.focused_pane().as_deref(), result["pane"].as_str());
        assert_eq!(this.model.tab("a").unwrap().zoomed, None);
        let result = this.run_as("tab.new", json!({"mod":"unused"}), true, None, window, cx);
        assert_eq!(this.model.active_tab().unwrap().id, result["tab"].as_str().unwrap());
        let result = this.control(json!({"do":"pane.split", "caller":"t1",
            "args":{"direction":"right", "mod":"unused", "pane":"pc", "focus":true}}), window, cx);
        assert_eq!(this.model.active_tab().unwrap().id, "c");
        assert_eq!(this.model.focused_pane().as_deref(), result["pane"].as_str());

        // Only placement/focus intent travels with keep. The user's later choices win.
        for (place, focus) in [("right", false), ("tab", false), ("down", true), ("tab", true)] {
            let address = format!("worker-{place}-{focus}");
            this.live.insert(address.clone(), json!({"name":"worker"}));
            this.model.focus_pane("pa");
            this.model.tab_mut("a").unwrap().zoomed = Some("pa".into());
            this.sync(window, cx);
            let result = this.control(json!({"do":"terminal.keep", "caller":"t1",
                "args":{"terminal":address, "place":place, "focus":focus}}), window, cx);
            assert_eq!(result["pending"], true, "{result}");
            let pending = this.pending_terminals.remove(&address).unwrap();
            if let super::TerminalChange::Keep { space, target, .. } = &pending.change {
                assert_eq!(space, "s1");
                assert_eq!(target, "pa");
            } else { panic!("expected keep"); }
            this.model.focus_pane("pb");
            this.model.tab_mut("b").unwrap().zoomed = Some("pb".into());
            this.model.focus_pane("pc");
            this.sync(window, cx);
            this.apply_terminal_change(address.clone(), pending.change, Ok(()), window, cx);
            let pane = this.model.pane_of(&address).unwrap();
            assert_eq!(this.model.space_of(&pane).unwrap().id, "s1");
            if place != "tab" { assert_eq!(this.model.tab_of(&pane).unwrap().id, "a"); }
            if focus {
                assert_eq!(this.model.focused_pane().as_deref(), Some(pane.as_str()));
            } else {
                assert_eq!(this.model.active_tab().unwrap().id, "c");
                assert_eq!(this.model.space("s1").unwrap().active.as_deref(), Some("b"));
                assert_eq!(this.model.tab("a").unwrap().focused.as_deref(), Some("pa"));
                assert_eq!(this.model.tab("a").unwrap().zoomed.as_deref(), Some("pa"));
                assert_eq!(this.model.tab("b").unwrap().focused.as_deref(), Some("pb"));
                assert_eq!(this.model.tab("b").unwrap().zoomed.as_deref(), Some("pb"));
                assert!(this.pane_focus("pc", cx).unwrap().is_focused(window));
            }
        }

        // A vanished destination is canceled, not redirected to a sibling or new tab.
        for place in ["right", "tab"] {
            let address = format!("canceled-{place}");
            this.live.insert(address.clone(), json!({"name":"canceled"}));
            this.model.split("pa", Axis::Row, "doomed", "doomed-terminal", false);
            this.model.focus_pane("pc");
            this.sync(window, cx);
            let result = this.control(json!({"do":"terminal.keep", "caller":"missing",
                "args":{"terminal":address, "pane":"doomed", "place":place}}), window, cx);
            assert_eq!(result["pending"], true, "{result}");
            let pending = this.pending_terminals.remove(&address).unwrap();
            this.model.remove_pane("doomed");
            let tabs = this.model.tabs().count();
            this.documents.get_mut("").unwrap().available = false;
            this.apply_terminal_change(address.clone(), pending.change, Ok(()), window, cx);
            assert!(this.model.pane_of(&address).is_none());
            assert_eq!(this.model.tabs().count(), tabs);
            assert_eq!(this.model.active_tab().unwrap().id, "c");
            assert!(matches!(&this.pending_terminals[&address].change, super::TerminalChange::Park));
            this.documents.get_mut("").unwrap().available = true;
        }
    }));
}

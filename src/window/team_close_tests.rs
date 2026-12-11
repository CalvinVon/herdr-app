#[test]
fn team_close_keeps_descendants_and_includes_kept_remote_members() {
    use super::team_close::{descendants, team_roots, supports_kill_parameter};
    use serde_json::json;
    let live = [
        ("remote/t1", json!({})),
        ("remote/t2", json!({"parent":"remote/t1", "keep":true,"labels":{"herdr.space":"elsewhere"}})),
        ("remote/t3", json!({"parent":"remote/t2", "outlive":true})),
        ("remote/t4", json!({})),
        ("t2", json!({"parent":"t1"})),
    ].into_iter().map(|(a, r)| (a.to_owned(), r)).collect();
    let roots = vec!["remote/t1".into(), "remote/t2".into(), "remote/t4".into()];
    let children = descendants(&live, &["remote/t1".into()]);
    assert!(children.contains(&"remote/t2".to_owned()));
    assert!(children.contains(&"remote/t3".to_owned()));
    assert!(!children.contains(&"t2".to_owned()));
    assert_eq!(team_roots(&live, &roots), vec!["remote/t1", "remote/t4"], "each complete subtree is closed once");
    assert_eq!(team_roots(&live, &["remote/t1".into()]), vec!["remote/t1"]);
    assert!(descendants(&live, &["remote/t3".into()]).is_empty());
    let old = json!({"methods":[{"name":"terminal.kill","params":[{"name":"terminal"}]}]});
    let current = json!({"methods":[{"name":"terminal.kill","params":[{"name":"keep_children"},{"name":"all_children"}]}]});
    for parameter in ["keep_children", "all_children"] {
        assert!(!supports_kill_parameter(&old, parameter));
        assert!(supports_kill_parameter(&current, parameter));
    }
}

#[test]
fn team_close_protects_leaders_and_preserves_panes_on_failure() {
    in_own_process("team_close_protection");
}

#[gpui::test]
fn team_close_protection(cx: &mut gpui::TestAppContext) {
    use crate::model::Tab;
    use serde_json::json;
    if !running_alone("team_close_protection") { return; }
    let (view, cx) = open_window(cx, "team-close", include_str!("../../defaults/mods/team-close/main.js"), json!({"id":"main","type":"block","content":{"tab":"active"}}));
    cx.update(|window, cx| view.update(cx, |this, cx| {
        // The isolated app can open startup notes; they are outside this close test.
        let startup = this.overlays.iter().map(|o| o.id.clone()).collect::<Vec<_>>();
        for id in startup { this.close_overlay(&id, window, cx); }
        this.documents.entry(String::new()).or_default().available = true;
        this.documents.entry("remote".into()).or_default().available = true;
        this.model.add_space("s", "", "", Tab::new("leader-tab", "Leader", "leader-pane", "remote/t1"));
        this.model.space_mut("s").unwrap().machine = Some("remote".into());
        this.model.add_tab("s", Tab::new("member-tab", "Member", "member-pane", "remote/t2"));
        this.model.select_tab("member-tab");
        this.live.insert("remote/t1".into(), json!({"title":"Team lead"}));
        this.live.insert("remote/t2".into(), json!({"parent":"remote/t1"}));
        this.live.insert("remote/t3".into(), json!({"parent":"remote/t2"}));
        this.sync(window, cx);
        for (name, args) in [
            ("terminal.kill", json!({"terminal":"remote/t1"})),
            ("pane.close", json!({"pane":"leader-pane"})),
            ("tab.close", json!({"id":"leader-tab"})),
        ] {
            let result = this.run_as(name, args.clone(), false, None, window, cx);
            assert!(result["error"].as_str().unwrap().contains("confirmed: true"));
            assert!(this.overlays.is_empty());
            let result = this.run_as(name, args, true, None, window, cx);
            assert_eq!(result["confirmation_required"], true);
            assert_eq!(this.overlays.len(), 1);
            assert_eq!(this.model.active_tab().unwrap().id, "member-tab");
            let id = this.overlays[0].id.clone();
            this.close_overlay(&id, window, cx);
        }
        // A member with a live parent closes directly, even when it has its own children.
        assert!(!this.confirm_team_close(&["remote/t2".into()], &json!({}), false, None, window, cx));
        assert!(this.overlays.is_empty());
        this.model.split("leader-pane", crate::layout::Axis::Row, "independent-pane", "remote/t4", false);
        this.model.split("leader-pane", crate::layout::Axis::Column, "kept-pane", "remote/t3", false);
        this.live.insert("remote/t4".into(), json!({}));
        let result = this.run_as("tab.close", json!({"id":"leader-tab"}), true, None, window, cx);
        assert_eq!(result["confirmation_required"], true);
        let overlay = &this.overlays[0];
        assert_eq!(overlay.size.width, 480.0);
        assert_eq!(overlay.size.height, 300.0);
        let props = &this.copies[&overlay.slot].inst.props;
        assert_eq!(props["terminal"], "remote/t1");
        assert_eq!(props["title"], "Team lead");
        assert_eq!(props["command"], json!({"name":"tab.close","args":{"id":"leader-tab"}}));
        let id = overlay.id.clone();
        this.close_overlay(&id, window, cx);
        this.model.remove_pane("independent-pane");
        this.model.remove_pane("kept-pane");
        // The final pane/tab still uses the team dialog, before the space path.
        this.model.remove_tab("member-tab");
        let result = this.run_as("pane.close", json!({"pane":"leader-pane"}), true, None, window, cx);
        assert_eq!(result["confirmation_required"], true);
        let id = this.overlays[0].id.clone();
        this.close_overlay(&id, window, cx);
        this.run_as("terminal.kill", json!({"terminal":"remote/t1","confirmed":true,"keep_children":true}), false, None, window, cx);
        assert_eq!(this.model.pane_of("remote/t1").as_deref(), Some("leader-pane"));
    }));
    cx.run_until_parked();
    cx.update(|window, cx| view.update(cx, |this, cx| {
        // Offline discovery failed: parent and every model pane survive.
        assert_eq!(this.model.pane_of("remote/t1").as_deref(), Some("leader-pane"));
        assert!(this.closing_terminals.is_empty());
        assert!(this.overlays.iter().any(|o| o.kind == super::OverlayKind::Toast));
        let overlays = this.overlays.iter().map(|o| o.id.clone()).collect::<Vec<_>>();
        for id in overlays { this.close_overlay(&id, window, cx); }
        // An ordinary member with no descendants goes directly to kill, with no dialog.
        this.model.add_tab("s", Tab::new("leaf-tab", "", "leaf-pane", "remote/t3"));
        let result = this.run_as("tab.close", json!({"id":"leaf-tab"}), true, None, window, cx);
        assert_ne!(result["confirmation_required"], true);
        assert!(this.overlays.is_empty());
        assert_eq!(this.model.pane_of("remote/t3").as_deref(), Some("leaf-pane"));
        let active = this.model.active.clone();
        for (person, space, tab, pane, address) in [
            (false, "leaf-cli", "leaf-cli-tab", "leaf-cli-pane", "remote/t10"),
            (true, "leaf-ui", "leaf-ui-tab", "leaf-ui-pane", "remote/t11"),
        ] {
            this.model.add_space(space, "", "", Tab::new(tab, "", pane, address));
            this.model.space_mut(space).unwrap().machine = Some("remote".into());
            this.live.insert(address.into(), json!({"parent":"remote/t1"}));
            let result = this.run_as("tab.close", json!({"id":tab}), person, None, window, cx);
            assert!(result.get("error").is_none(), "{result}");
            assert_ne!(result["confirmation_required"], true);
            assert!(this.overlays.is_empty());
            assert!(this.closing_terminals.contains_key(address), "last-tab member must reach kill");
        }
        this.model.active = active;
    }));
    cx.run_until_parked();
    cx.update(|window, cx| view.update(cx, |this, cx| {
        assert_eq!(this.model.pane_of("remote/t3").as_deref(), Some("leaf-pane"));
        assert!(this.closing_terminals.is_empty());
        this.model.add_tab("s", Tab::new("user-tab", "", "user-pane", "remote/t4"));
        this.model.select_tab("user-tab");
        // An acknowledged kill with a live (or incomplete) reply must stop the batch.
        for record in [json!({"state":"live"}), json!({})] {
            this.closing_terminals.insert("remote/t1".into(), false);
            assert!(!this.apply_terminal_close("remote/t1", Ok(record), window, cx));
            assert_eq!(this.model.pane_of("remote/t1").as_deref(), Some("leader-pane"));
            assert!(!this.closing_terminals.contains_key("remote/t1"));
        }
        let rpc_error = |kind: &str| anyhow::Error::new(crate::hc::RpcError(json!({"message":kind,"data":{"kind":kind}})));
        assert!(!this.apply_terminal_close("remote/t3", Err(rpc_error("unavailable")), window, cx));
        assert_eq!(this.model.pane_of("remote/t3").as_deref(), Some("leaf-pane"));
        // A --rm child already absent is complete, so the parent's close can proceed.
        assert!(this.apply_terminal_close("remote/t3", Err(rpc_error("not_found")), window, cx));
        assert!(this.model.pane_of("remote/t3").is_none());
        assert_eq!(this.model.pane_of("remote/t1").as_deref(), Some("leader-pane"));
        assert!(this.apply_terminal_close("remote/t1", Ok(json!({"state":"finished"})), window, cx));
        assert!(this.model.pane_of("remote/t1").is_none());
        assert_eq!(this.model.active_tab().unwrap().id, "user-tab");
    }));
}

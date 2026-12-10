use super::*;

pub(super) fn descendants(live: &HashMap<String, Value>, roots: &[String]) -> Vec<String> {
    let mut tree = roots.to_vec();
    let mut i = 0;
    while i < tree.len() {
        for (address, record) in live {
            if record["parent"].as_str() == Some(tree[i].as_str()) && !tree.contains(address) {
                tree.push(address.clone());
            }
        }
        i += 1;
    }
    tree.into_iter().filter(|a| !roots.contains(a)).collect()
}

pub(super) fn kill_targets(live: &HashMap<String, Value>, roots: &[String], keep_children: bool, whole_team: bool) -> Vec<String> {
    let mut targets: Vec<String> = if (keep_children || whole_team) && roots.len() > 1 {
        let nested: HashSet<String> = roots.iter().flat_map(|root| descendants(live, std::slice::from_ref(root))).collect();
        roots.iter().filter(|root| !nested.contains(*root)).cloned().collect()
    } else { roots.to_vec() };
    if !keep_children && !whole_team {
        let mut i = 0;
        while i < targets.len() {
            for (address, record) in live {
                let kept = record.pointer("/labels/herdr.space").and_then(Value::as_str).is_some_and(|s| !s.is_empty());
                if record["parent"].as_str() == Some(targets[i].as_str()) && !kept && !targets.contains(address) {
                    targets.push(address.clone());
                }
            }
            i += 1;
        }
        targets.sort_by_key(|address| {
            let mut current = address.as_str();
            let mut depth = 0;
            while let Some(parent) = live.get(current).and_then(|r| r["parent"].as_str()) {
                depth += 1;
                if depth > live.len() { break; }
                current = parent;
            }
            std::cmp::Reverse(depth)
        });
    }
    targets
}

pub(super) fn supports_kill_parameter(schema: &Value, parameter: &str) -> bool {
    schema["methods"].as_array().into_iter().flatten().any(|method| method["name"] == "terminal.kill"
        && method["params"].as_array().into_iter().flatten().any(|param| param["name"] == parameter))
}

impl AppWindow {
    /// All pane/tab/terminal close entrypoints ask before changing the model.
    pub(super) fn confirm_team_close(&mut self, addresses: &[String], args: &Value, person: bool,
        tab: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> bool
    {
        if args.get("confirmed").and_then(Value::as_bool) == Some(true) { return false; }
        let Some((leader, children)) = addresses.iter().find_map(|address| {
            if self.live.get(address).and_then(|r| r["parent"].as_str()).is_some_and(|parent| self.live.contains_key(parent)) {
                return None;
            }
            let children = descendants(&self.live, std::slice::from_ref(address));
            (!children.is_empty()).then_some((address, children))
        }) else { return false; };
        if !person {
            self.fail("Closing a team leader requires confirmation: pass confirmed: true and keep_children: true to end only the leader, or keep_children: false to end the whole team.");
            return true;
        }
        let title = self.live.get(leader).and_then(|r| r["title"].as_str().filter(|s| !s.is_empty())
            .or_else(|| r["name"].as_str().filter(|s| !s.is_empty()))).unwrap_or(leader);
        let members = if tab.is_some() {
            addresses.iter().flat_map(|a| descendants(&self.live, std::slice::from_ref(a))).collect::<HashSet<_>>().len()
        } else { children.len() };
        let mut props = json!({"terminal":leader,"title":title,"members":members});
        if let Some(tab) = tab {
            props["command"] = json!({"name":"tab.close","args":{"id":tab}});
            props["tab"] = json!(true);
        }
        self.open_overlay(mods::new_overlay_id(), json!({"mod":"team-close","kind":"dialog",
            "width":480,"height":300,"props":props}), window, cx);
        self.answer(Ok(json!({"confirmation_required":true})));
        true
    }

    pub(super) fn close_terminals(&mut self, addresses: Vec<String>, keep_children: bool, whole_team: bool,
        mod_panes: Vec<String>, window: &mut Window, cx: &mut Context<Self>)
    {
        let all_children = whole_team && !keep_children;
        let targets = kill_targets(&self.live, &addresses, keep_children, whole_team);
        let families: Vec<Vec<String>> = targets.into_iter().map(|address| {
            let mut family = vec![address];
            if all_children { family.extend(descendants(&self.live, &family)); }
            family
        }).collect();
        if families.iter().flatten().any(|a| self.closing_terminals.contains_key(a)) {
            self.fail("A terminal close is already in progress.");
            return;
        }
        if families.is_empty() {
            for pane in mod_panes { self.model.remove_pane(&pane); }
            return;
        }
        self.closing_terminals.extend(families.iter().flatten().cloned().map(|a| (a, false)));
        let core = self.core.clone();
        let generation = self.core_generation;
        cx.spawn_in(window, async move |this, cx| {
            // Old cores ignore unknown parameters: discover before sending any kill.
            let parameter = if keep_children { Some("keep_children") } else if all_children { Some("all_children") } else { None };
            if let Some(parameter) = parameter {
                let check_core = core.clone();
                let ready = cx.background_executor().spawn(async move {
                    let schema = check_core.call("rpc.discover", json!({}))?;
                    anyhow::ensure!(supports_kill_parameter(&schema, parameter),
                        "This core does not support terminal.kill {parameter}. Update herdr-core before closing this team.");
                    anyhow::Ok(())
                }).await;
                if let Err(error) = ready {
                    let _ = this.update_in(cx, |this, window, cx| {
                        if generation != this.core_generation { return; }
                        for address in families.iter().flatten() { this.closing_terminals.remove(address); }
                        this.command_error("terminal.kill", &format!("{error:#}"), window, cx);
                    });
                    return;
                }
            }
            let mut succeeded = true;
            for family in &families {
                let address = &family[0];
                let kill_core = core.clone();
                let addr = address.clone();
                let result = cx.background_executor().spawn(async move {
                    let mut params = json!({"terminal":addr});
                    if keep_children { params["keep_children"] = json!(true); }
                    if all_children { params["all_children"] = json!(true); }
                    // Every remote Core hop checks the requested kill capability.
                    kill_core.call("terminal.kill", params)
                }).await;
                let finished = this.update_in(cx, |this, window, cx| {
                    if generation != this.core_generation { return false; }
                    let finished = this.apply_terminal_close(address, result, window, cx);
                    if finished {
                        this.closing_terminals.extend(family.iter().cloned().map(|a| (a, true)));
                    }
                    finished
                }).unwrap_or(false);
                if !finished { succeeded = false; break; }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if generation != this.core_generation { return; }
                for address in families.iter().flatten() {
                    if this.closing_terminals.get(address) == Some(&false) { this.closing_terminals.remove(address); }
                }
                if succeeded {
                    for pane in mod_panes { this.model.remove_pane(&pane); }
                    this.sync(window, cx);
                    this.flush_documents(false, window, cx);
                }
            });
        }).detach();
    }

    pub(super) fn apply_terminal_close(&mut self, address: &str, result: anyhow::Result<Value>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let error = match result {
            // The captured exact address may have disappeared after its --rm process exited.
            Err(error) if crate::hc::error_kind(&error) == Some("not_found") => None,
            Ok(record) if record["state"] == "finished" => None,
            Ok(_) => Some("Terminal exit has not been observed; it may still be running. Its pane was kept.".to_owned()),
            Err(error) => Some(format!("{error:#}")),
        };
        if let Some(error) = error {
            self.closing_terminals.remove(address);
            self.command_error("terminal.kill", &format!("{address}: {error}"), window, cx);
            return false;
        }
        self.closing_terminals.insert(address.to_owned(), true);
        if let Some(pane) = self.model.pane_of(address) { self.model.remove_pane(&pane); }
        self.sync(window, cx);
        self.flush_documents(false, window, cx);
        true
    }
}

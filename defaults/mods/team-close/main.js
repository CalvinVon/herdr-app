import { View, div } from "gpui-kit";
import { h_flex, v_flex } from "gpui-base";
import { props, run, closeOverlay, theme } from "herdr";

export default class TeamClose extends View {
  init(_props, cx) {
    this.selected = 0;
    this.handle = cx.focus_handle();
    this.handle.focus();
  }

  choose(index) {
    const p = props();
    closeOverlay(p.overlay);
    if (index === 0) return;
    const command = p.command ?? { name: "terminal.kill", args: { terminal: p.terminal } };
    run(command.name, { ...command.args, confirmed: true, keep_children: index === 1 });
  }

  render() {
    const t = theme(), p = props() ?? {};
    const tab = p.command?.name === "tab.close";
    const labels = ["取消", tab ? "保留成员关闭" : "仅关闭 TL", tab ? "全部关闭" : "关闭整个 Team"];
    return v_flex().id("team-close").track_focus(this.handle).size_full().p(20).gap(14).bg(t.popover).text_color(t.foreground).text_size(13)
      .on_key_down((event, cx) => {
        if (event.key === "escape") this.choose(0);
        else if (event.key === "enter") this.choose(this.selected);
        else if (event.key === "left" || (event.key === "tab" && event.modifiers.shift)) this.selected = (this.selected + 2) % 3;
        else if (event.key === "right" || event.key === "tab") this.selected = (this.selected + 1) % 3;
        else return;
        cx.stop_propagation();
        cx.notify();
      })
      .child(h_flex().items_center().gap(12)
        .child(div().flex_1().text_size(16).font_semibold().child(tab ? "关闭标签页及 Team？" : "关闭 Team Leader？"))
        .child(div().text_size(11).text_color(t.dim).child("Esc 取消")))
      .child(div().text_color(t.muted).truncate().tooltip(p.title || p.terminal || "").child(p.title || p.terminal || ""))
      .child(v_flex().flex_1().min_h(0).gap(10)
        .child(div().text_color(t.blocked).child(`此 TL${p.members ? ` 有 ${p.members} 个下属会话` : " 管理下属会话"}。全部关闭将结束整个 Team。`))
        .child(div().text_color(t.muted).child(tab ? "保留成员关闭：结束此标签页的 TL 和独立会话，下属成员继续运行。" : "仅关闭 TL：结束此会话，下属成员继续运行。"))
        .child(div().text_color(t.muted).child("全部关闭：结束 TL 及全部下属成员，包括其他标签页中的成员。")))
      .child(h_flex().justify_end().gap(8).children(labels.map((label, index) =>
        h_flex().id(`team-close-${index}`).h(34).px(12).items_center().justify_center().rounded(6).border_1()
          .border_color(this.selected === index ? t.accent : index === 2 ? t.blocked : t.border)
          .bg(index === 1 ? t.solid : t.raised).text_color(index === 1 ? t.solid_foreground : index === 2 ? t.blocked : t.foreground)
          .role("button").accessibility_label(label).cursor_pointer().hover(s => s.opacity(0.85))
          .on_click((_event, cx) => { cx.stop_propagation(); this.choose(index); }).child(label))));
  }
}
